//! The action pipeline: pick -> capture -> provider -> card. Ported from `main.ts` (pick handler, followUp, showFailure).
use crate::speech::{PendingAnswer, PendingSelection};
use crate::store::Store;
use crate::sys::capture::{Capture, SelectionSource};
use crate::Ev;
use orbit_core::actions::with_rewrite_tone;
use orbit_core::actions::{is_tool, ActionKind, BUILTIN};
use orbit_core::companion::router;
use orbit_core::context::WindowContext;
use orbit_core::destination::{destination, Destination};
use orbit_core::history::HistoryEntry;
use orbit_core::privacy::{Prepared, Route, Source};
use orbit_core::prompts::{build_request, strip_result_tags, CompletionRequest};
use orbit_core::settings::{action_route, default_model, ProviderId, Settings, PROVIDERS};
use orbit_providers::anthropic::Anthropic;
use orbit_providers::gemini::Gemini;
use orbit_providers::ollama::{self, Ollama};
use orbit_providers::openai::OpenAi;
use orbit_providers::{complete, CancellationToken, ErrorKind, Provider, ProviderError};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use tokio::sync::watch;

pub struct Shared {
    pub proxy: EventLoopProxy<Ev>,
    pub store: Store,
    pub capture: Capture,
    current: Mutex<Option<CancellationToken>>,
    chat: Mutex<Option<CancellationToken>>,
    /// Fork: the companion's own short chat, apart from the chat window's.
    companion_chat: Mutex<Option<CancellationToken>>,
    last: Mutex<Option<LastRun>>,
    pull: Mutex<Pull>,
    /// The card asking before text first goes to a host (#125): Send answers true, any other close false.
    confirm: Mutex<Confirmations>,
}

struct Confirmation {
    host: String,
    sender: tokio::sync::oneshot::Sender<bool>,
}

#[derive(Default)]
struct Confirmations {
    id: u64,
    pending: Option<Confirmation>,
}

impl Confirmations {
    fn ask(&mut self, host: &str) -> (u64, tokio::sync::oneshot::Receiver<bool>) {
        self.invalidate(None);
        self.id += 1;
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.pending = Some(Confirmation {
            host: host.into(),
            sender,
        });
        (self.id, receiver)
    }

    fn take(&mut self, id: u64) -> Option<Confirmation> {
        if self.id != id {
            return None;
        }
        self.pending.take()
    }

    fn invalidate(&mut self, host: Option<&str>) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| host.is_none_or(|h| h == p.host))
        {
            let _ = self.pending.take().unwrap().sender.send(false);
            return true;
        }
        false
    }
}

/// The Ollama model download started from Settings. It goes on when Settings is closed.
#[derive(Default)]
struct Pull {
    running: Option<(String, u8, CancellationToken)>,
    error: Option<String>,
    /// Size of the last missing model, so Settings does not ask the registry again and again.
    size: Option<(String, Option<u64>)>,
    /// An action just failed for a missing model: Settings opens on the AI provider page.
    show: bool,
}

#[derive(Clone)]
struct ResultRoute {
    endpoint: orbit_core::chat_route::EndpointKey,
    model: String,
}
impl ResultRoute {
    fn resolved(cfg: &Settings, route: &Route) -> Option<Self> {
        Some(Self {
            endpoint: orbit_core::chat_route::EndpointKey::from_settings(cfg, route.provider)
                .ok()?,
            model: route.model.clone(),
        })
    }
    fn needs_transfer(&self, next: &Self) -> bool {
        self.endpoint != next.endpoint || self.model != next.model
    }

    fn provider_model(&self) -> String {
        format!("{} · {}", label_of(self.endpoint.provider()), self.model)
    }

    fn label(&self) -> String {
        format!("{} · {}", self.provider_model(), self.endpoint.host())
    }
}

#[derive(Clone)]
struct LastRun {
    owner: Option<u64>,
    route: ResultRoute,
    id: String,
    input: String,
    base: CompletionRequest,
    source: Source,
    // Keep the settings purge guard, but never cache a window for card refinement.
    context: Option<WindowContext>,
    result: String,
}

impl LastRun {
    fn refine(&self, route: Route, question: &str) -> Result<Prepared, String> {
        Prepared::follow_up(route, &self.base, self.source, None, &self.result, question)
    }
}

/// Each worker owns its prepared data, separate from the editable UI draft.
struct Pending {
    initially_approved: bool,
    transfer_from: Option<ResultRoute>,
    invocation: Option<u64>,
    data: Option<Prepared>,
    cancel: CancellationToken,
}

impl Pending {
    fn new(data: Prepared, cancel: CancellationToken) -> Self {
        Self {
            initially_approved: false,
            transfer_from: None,
            invocation: None,
            data: Some(data),
            cancel,
        }
    }

    fn active(&mut self) -> Option<&Prepared> {
        if self.cancel.is_cancelled() {
            self.data = None;
        }
        self.data.as_ref()
    }
}

impl Shared {
    pub(crate) fn clear_excluded_context(&self, cfg: &Settings) {
        if let Some(last) = self.last.lock().unwrap().as_mut() {
            if last
                .context
                .as_ref()
                .is_some_and(|c| !cfg.permits_context(c))
            {
                last.context = None;
            }
        }
    }

    pub fn new(proxy: EventLoopProxy<Ev>, store: Store, capture: Capture) -> Shared {
        Shared {
            proxy,
            store,
            capture,
            current: Mutex::new(None),
            chat: Mutex::new(None),
            companion_chat: Mutex::new(None),
            last: Mutex::new(None),
            pull: Mutex::default(),
            confirm: Mutex::default(),
        }
    }

    pub fn send_popup(&self, p: Popup) {
        self.send(Ev::ShowPopup(p, None));
    }

    pub(crate) fn send(&self, ev: Ev) {
        let _ = self.proxy.send_event(ev);
    }

    /// Starts a new request: the previous one is cancelled.
    pub(crate) fn begin(&self) -> CancellationToken {
        self.confirm.lock().unwrap().invalidate(None);
        let t = CancellationToken::new();
        if let Some(old) = self.current.lock().unwrap().replace(t.clone()) {
            old.cancel();
        }
        t
    }

    /// The user's answer on the card that asks before text first goes to a host.
    pub fn answer_destination(&self, id: u64, send: bool) {
        let mut state = self.confirm.lock().unwrap();
        if let Some(pending) = state.take(id) {
            // Serialize the approval write with revocation. The worker never writes it later.
            if pending.sender.send(send).is_ok() && send {
                self.store.approve_destination(&pending.host);
            }
        }
    }

    pub fn answer_review(&self, review: ReviewHandle, decision: Decision) {
        // Serialize explicit first-host approvals with revocation, just like the action card.
        let _guard = self.confirm.lock().unwrap();
        review.respond(decision, &self.store);
    }

    pub fn confirming(&self, id: u64) -> bool {
        let state = self.confirm.lock().unwrap();
        state.id == id && state.pending.is_some()
    }

    pub fn revoke_destination(&self, host: Option<&str>) -> std::io::Result<bool> {
        let mut state = self.confirm.lock().unwrap();
        self.store.revoke_destination(host)?;
        Ok(state.invalidate(host))
    }
}

/// #125: the first time text would go to a host, the card names it and waits for Send. Closing the card any other way cancels.
async fn destination_ok(
    shared: &Shared,
    job: Option<&Invocation>,
    action: &str,
    provider: &str,
    to: &Destination,
) -> bool {
    let (id, rx) = {
        let mut state = shared.confirm.lock().unwrap();
        if job.is_some_and(|j| j.cancel.is_cancelled()) {
            return false;
        }
        if shared.store.destination_approved(&to.host) {
            return true;
        }
        state.ask(&to.host)
    };
    if job.is_none() {
        if let Some(old) = shared.current.lock().unwrap().take() {
            old.cancel();
        }
    }
    send_scoped(
        shared,
        job.map(|j| j.id),
        Ev::ShowPopup(
            Popup::Confirm {
                id,
                action: action.into(),
                provider: provider.into(),
                to: to.text(),
            },
            job.map(|j| j.cancel.clone()),
        ),
    );
    let send = if let Some(j) = job {
        tokio::select! { _=j.cancel.cancelled()=>{shared.answer_destination(id,false);false}, res=rx=>res.unwrap_or(false)}
    } else {
        rx.await.unwrap_or(false)
    };
    println!("destination asked send={send}");
    send
}

fn needs_review(route: &Route, manual: bool) -> bool {
    manual || route.requires_preview()
}

fn needs_review_prepared(data: &Prepared, manual: bool) -> bool {
    manual || data.route().requires_preview() || data.requires_transfer_review()
}

/// Explicit allowlist for the local WebView. Keep headers, credentials, URL paths
/// and provider prompts out of IPC. Only retained attachments have turn indices.
fn review_payload(data: &Prepared) -> Value {
    use orbit_core::chat::AttachmentKind;
    use orbit_core::privacy::{FileKind, Flow};
    let p = data.preview();
    let route = p.route;
    let turns = data.request().messages.as_deref().unwrap_or_default();
    let files: Vec<_> = p.optional.files.iter().zip(
        turns.iter().flat_map(|m| m.attachments.iter().flatten())
    ).map(|(file,a)| {
        let kind = match file.kind {
            FileKind::Accessibility => "Accessibility text",
            FileKind::WindowImage => "Window image",
            FileKind::ScreenImage => "Screen image",
            FileKind::File => "File",
        };
        json!({"kind":kind,"turn":file.turn+1,"name":file.name,"mime":file.mime,"bytes":file.bytes,
            "text":(a.kind==AttachmentKind::Text).then_some(&a.data),
            "image":(a.kind==AttachmentKind::Image).then_some(&a.data)})
    }).collect();
    let history: Vec<_> = p
        .optional
        .history
        .iter()
        .map(|m| json!({"role":m.role,"content":m.content}))
        .collect();
    let flow = match p.flow {
        Flow::Chat => "Chat",
        Flow::Companion | Flow::VoiceCompanion => "Companion",
        Flow::Action(_) => "Action",
        Flow::FollowUp(_) => "Follow up",
    };
    let mut v = json!({"kind":"review","id":p.id,"flow":flow,"action":p.action,
        "provider":label_of(route.provider),"model":route.model,"host":route.destination.host,
        "port":route.port,"local":route.destination.local,
        "input":p.required.input,"selection":p.required.selection,"original":p.required.original_input,
        "previous":p.optional.previous_result,"app":p.optional.app,"title":p.optional.title,
        "history":history,"files":files});
    if let Some(t) = data.transfer() {
        v["transfer"] = json!({
            "fromProvider": label_of(t.from_provider),
            "fromHost": t.from_host,
            "fromPort": t.from_port,
            "fromLocal": t.from_local,
            "localToRemote": t.local_to_remote,
            "includePrior": t.include_prior,
        });
    }
    v
}

type Decision = Option<Vec<String>>;

async fn wait_review(
    data: &Prepared,
    cancel: &CancellationToken,
    open: impl FnOnce(Value, tokio::sync::oneshot::Sender<Decision>),
) -> Decision {
    if cancel.is_cancelled() {
        return None;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    open(review_payload(data), tx);
    tokio::select! {
        _ = cancel.cancelled() => None,
        decision = rx => decision.ok().flatten().filter(|_| !cancel.is_cancelled())
    }
}

pub struct ReviewHandle {
    pub id: u64,
    pub flow: orbit_core::privacy::Flow,
    pub host: String,
    remember: bool,
    pub answer: tokio::sync::oneshot::Sender<Decision>,
}

impl ReviewHandle {
    fn respond(self, decision: Decision, store: &Store) {
        let remember = self.remember && decision.is_some();
        if self.answer.send(decision).is_ok() && remember {
            store.approve_destination(&self.host);
        }
    }

    pub fn decide(&self, args: &Value) -> Option<Decision> {
        let args = args.as_array()?;
        if args.first()?.as_u64()? != self.id || self.answer.is_closed() {
            return None;
        }
        match args.as_slice() {
            [_, Value::Bool(false)] => Some(None),
            [_, Value::Bool(true), Value::Array(ids)] => {
                let keys = ids
                    .iter()
                    .map(|v| v.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?;
                Some(Some(keys))
            }
            _ => None,
        }
    }
}

fn review_changed(data: &Prepared, cfg: &Settings, next: &Settings) -> bool {
    use orbit_core::privacy::Flow;
    let p = data.preview();
    let latest = if let Some((provider, model)) = data.explicit_route() {
        Route::resolve_for(next, provider, model)
    } else {
        let action = matches!(p.flow, Flow::Action(_) | Flow::FollowUp(_)).then_some(p.action);
        Route::resolve(next, action)
    };
    latest.provider != p.route.provider
        || latest.model != p.route.model
        || latest.destination != p.route.destination
        || latest.port != p.route.port
        || (latest.provider == ProviderId::Custom && next.custom_url != cfg.custom_url)
        || next.share_context != cfg.share_context
        || next.companion_see_window != cfg.companion_see_window
        || next.excluded_apps != cfg.excluded_apps
        || next.request_preview != cfg.request_preview
}

fn provider_key_name(provider: ProviderId) -> Option<&'static str> {
    match provider {
        ProviderId::Gemini => Some("gemini"),
        ProviderId::Openai => Some("openai"),
        ProviderId::Anthropic => Some("anthropic"),
        ProviderId::Custom => Some("custom"),
        ProviderId::Ollama => None,
    }
}

fn provider_needs_key(provider: ProviderId) -> bool {
    matches!(
        provider,
        ProviderId::Gemini | ProviderId::Openai | ProviderId::Anthropic
    )
}

impl Pending {
    // Only the filtered snapshot survives a new review. Never re-read the clipboard,
    // capture another window or rebuild from the WebView's unfiltered draft.
    async fn authorize(
        &mut self,
        shared: &Shared,
        cfg: &mut Settings,
        reviewing: bool,
        program: Option<&str>,
    ) -> Result<Option<Box<dyn Provider>>, ProviderError> {
        let invocation = self.invocation;
        self.authorize_checked(
            cfg,
            reviewing,
            program,
            |event| send_scoped(shared, invocation, event),
            || shared.store.load_settings(),
            |cfg, route| build_provider(&shared.store, cfg, route.provider, &route.model),
            |provider| provider_key_name(provider).is_none_or(|k| shared.store.key(k).is_some()),
            |host| shared.store.destination_approved(host),
        )
        .await
    }

    #[cfg(test)]
    async fn authorize_with(
        &mut self,
        cfg: &mut Settings,
        reviewing: bool,
        program: Option<&str>,
        emit: impl FnMut(Ev),
        load: impl FnMut() -> Settings,
        build: impl FnMut(&Settings, &Route) -> Result<Box<dyn Provider>, ProviderError>,
    ) -> Result<Option<Box<dyn Provider>>, ProviderError> {
        self.authorize_checked(
            cfg,
            reviewing,
            program,
            emit,
            load,
            build,
            |_| true,
            |_| true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn authorize_checked(
        &mut self,
        cfg: &mut Settings,
        mut reviewing: bool,
        program: Option<&str>,
        mut emit: impl FnMut(Ev),
        mut load: impl FnMut() -> Settings,
        mut build: impl FnMut(&Settings, &Route) -> Result<Box<dyn Provider>, ProviderError>,
        mut has_key: impl FnMut(ProviderId) -> bool,
        mut host_approved: impl FnMut(&str) -> bool,
    ) -> Result<Option<Box<dyn Provider>>, ProviderError> {
        use orbit_core::chat_route::EndpointKey;
        use orbit_core::privacy::Flow;
        let ctrl = self.cancel.clone();
        let ring = self.invocation.is_some();
        let transfer = self.transfer_from.clone();
        reviewing |= transfer.is_some();
        loop {
            let Some(data) = self.active() else {
                return Ok(None);
            };
            let initial_approved = host_approved(&data.route().destination.host);
            self.initially_approved = initial_approved;
            let Some(data) = self.active() else {
                return Ok(None);
            };
            // Chat uses its cancellable review card so Stop and Esc restore the draft.
            // A manual preview, transfer or revalidation only authorizes one send.
            let remember = !reviewing
                && matches!(data.flow(), Flow::Chat | Flow::Companion)
                && data.route().needs_destination_approval()
                && !initial_approved;
            if reviewing || remember {
                let decision = wait_review(data, &ctrl, |mut payload, answer| {
                    if let Some(from) = &transfer {
                        let ep = &from.endpoint;
                        payload["transfer"] = json!({
                            "fromProvider":label_of(ep.provider()),"fromModel":from.model,
                            "fromHost":ep.host(),"fromPort":ep.port(),"fromLocal":ep.is_local(),
                            "localToRemote":ep.is_local() && !data.route().destination.local,
                            "includePrior":true
                        });
                    }
                    if remember {
                        payload["rememberDestination"] = json!(true);
                    }
                    let handle = ReviewHandle {
                        id: data.id(),
                        flow: data.flow(),
                        host: data.route().destination.host.clone(),
                        remember,
                        answer,
                    };
                    emit(Ev::ShowPopup(
                        Popup::Review { payload, handle },
                        Some(ctrl.clone()),
                    ));
                })
                .await;
                emit(Ev::ReviewClosed(data.id()));
                let Some(omit) = decision else {
                    return Ok(None);
                };
                if !omit.is_empty() {
                    self.data = data.restricted(cfg, &omit, program);
                }
            }
            let Some(data) = self.active() else {
                return Ok(None);
            };
            let route = data.route();
            if let Some(turns) = data.request().messages.as_deref() {
                if let Some(reason) =
                    orbit_core::privacy::unsupported_chat_content(route.provider, turns)
                {
                    return Err(ProviderError::new(ErrorKind::Provider, reason));
                }
            }
            let next = load();
            if ctrl.is_cancelled() {
                return Ok(None);
            }
            // Unavailable explicit selections must fail cleanly without falling back to global defaults.
            if let Some((provider, _)) = data.explicit_route() {
                if EndpointKey::from_settings(&next, provider).is_err() {
                    return Err(ProviderError::new(
                        ErrorKind::NoKey,
                        "Set the server address and pick a model in Settings, AI provider.",
                    ));
                }
            }
            if provider_needs_key(route.provider) && !has_key(route.provider) {
                return Err(ProviderError::new(
                    ErrorKind::NoKey,
                    "Add an API key in Settings, AI provider.",
                ));
            }
            let approval_revoked = initial_approved && !host_approved(&route.destination.host);
            let changed = review_changed(data, cfg, &next);
            if ring
                && (changed
                    || approval_revoked
                    || (!reviewing && route.needs_destination_approval() && !initial_approved))
            {
                return Err(route_changed());
            }
            if !changed && !approval_revoked {
                return build(cfg, route).map(Some);
            }
            if changed
                && matches!(
                    data.flow(),
                    Flow::Chat | Flow::Companion | Flow::VoiceCompanion
                )
                && chat_route_id(data, cfg) != chat_route_id(data, &next)
            {
                return Err(ProviderError::new(ErrorKind::Provider, CHANGED));
            }
            self.data = data.restricted(&next, &[], program);
            *cfg = next;
            reviewing = true;
        }
    }
}

/// What the card shows. Mirrors Orbit's `PopupState`.
pub enum Popup {
    Review {
        payload: Value,
        handle: ReviewHandle,
    },
    Loading {
        action: String,
        provider: String,
        /// Host and whether the text leaves this computer (#125).
        to: String,
    },
    /// Asks before text first goes to a host (#125).
    Confirm {
        id: u64,
        action: String,
        provider: String,
        to: String,
    },
    Result {
        action: String,
        text: String,
        route: String,
        before: Option<String>,
        replace: Option<Arc<SelectionSource>>,
    },
    Error {
        action: String,
        message: String,
        provider: String,
        fix: bool,
    },
    Notice {
        action: String,
        message: String,
    },
}

impl Popup {
    pub fn kind(&self) -> &'static str {
        match self {
            Popup::Review { .. } => "review",
            Popup::Loading { .. } => "loading",
            Popup::Confirm { .. } => "confirm",
            Popup::Result { .. } => "result",
            Popup::Error { .. } => "error",
            Popup::Notice { .. } => "notice",
        }
    }

    pub fn take_json(&mut self) -> Value {
        match self {
            Popup::Review { payload, .. } => payload.take(),
            Popup::Loading {
                action,
                provider,
                to,
            } => {
                json!({"kind": "loading", "action": action, "provider": provider, "to": to})
            }
            Popup::Confirm {
                id,
                action,
                provider,
                to,
            } => {
                json!({"kind": "confirm", "confirmationId":id, "action": action, "provider": provider, "to": to})
            }
            Popup::Result {
                action,
                text,
                route,
                before,
                replace,
            } => {
                let original = before.as_ref().filter(|_| replace.is_some());
                json!({"kind": "result", "action": action, "text": text, "route": route, "before": original, "canReplace": original.is_some()})
            }
            Popup::Error {
                action,
                message,
                provider,
                fix,
            } => {
                let mut v = json!({"kind": "error", "action": action, "message": message, "provider": provider});
                if *fix {
                    v["fix"] = json!("settings");
                }
                v
            }
            Popup::Notice { action, message } => {
                json!({"kind": "notice", "action": action, "message": message})
            }
        }
    }
}

fn label_of(p: ProviderId) -> String {
    let id = serde_json::to_value(p)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    PROVIDERS
        .iter()
        .find(|i| i.id == id)
        .map(|i| i.label.to_string())
        .unwrap_or(id)
}

fn build_provider(
    store: &Store,
    cfg: &Settings,
    provider: ProviderId,
    model: &str,
) -> Result<Box<dyn Provider>, ProviderError> {
    provider_for(cfg, provider, model, |name| store.key(name))
}

fn provider_for(
    cfg: &Settings,
    provider: ProviderId,
    model: &str,
    key: impl FnOnce(&str) -> Option<String>,
) -> Result<Box<dyn Provider>, ProviderError> {
    let model = if model.is_empty() {
        default_model(provider).to_string()
    } else {
        model.to_string()
    };
    Ok(match provider {
        ProviderId::Gemini => Box::new(Gemini::new(key("gemini"), &model)),
        ProviderId::Openai => Box::new(OpenAi::new(key("openai"), &model)),
        ProviderId::Anthropic => Box::new(Anthropic::new(key("anthropic"), &model)),
        ProviderId::Ollama => {
            let mut o = Ollama::new(&model); // local, no key
            o.keep_alive = cfg.ollama_keep_alive.clone();
            Box::new(o)
        }
        ProviderId::Custom => {
            let base = &cfg.custom_url;
            if base.is_empty() || model.is_empty() {
                // NoKey makes the error card offer its Settings button.
                return Err(ProviderError::new(
                    ErrorKind::NoKey,
                    "Set the server address and pick a model in Settings, AI provider.",
                ));
            }
            Box::new(OpenAi::compatible(base, key("custom"), &model))
        }
    })
}
/// True when the failure is solved in Settings, so the message comes with its Open settings button.
fn fixed_in_settings(shared: &Shared, e: &ProviderError) -> bool {
    if e.kind == ErrorKind::NoModel {
        shared.pull.lock().unwrap().show = true;
    }
    matches!(
        e.kind,
        ErrorKind::NoKey | ErrorKind::Auth | ErrorKind::NoModel
    )
}

/// Every Ollama model the settings lead to: the global one and the ones of single actions.
fn ollama_models(cfg: &Settings) -> Vec<String> {
    let mut routes = vec![(cfg.provider, cfg.model.clone())];
    let custom = cfg.custom_actions.iter().map(|c| c.id.as_str());
    for id in BUILTIN.iter().map(|b| b.0).chain(custom) {
        routes.push(action_route(cfg, id));
    }
    let mut out: Vec<String> = vec![];
    for (p, m) in routes {
        let m = if m.is_empty() {
            default_model(p).to_string()
        } else {
            m
        };
        if p == ProviderId::Ollama && !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

/// What the AI provider page says about the local model: `ok`, `off` (Ollama does not answer), `missing` or `pulling`.
pub async fn ollama_status(shared: &Shared) -> Value {
    let (show, error) = {
        let mut p = shared.pull.lock().unwrap();
        if let Some((model, percent, _)) = &p.running {
            return json!({"state": "pulling", "model": model, "percent": percent});
        }
        (std::mem::take(&mut p.show), p.error.take())
    };
    let mut v = json!({"state": "ok", "show": show, "error": error});
    let wanted = ollama_models(&shared.store.load_settings());
    if wanted.is_empty() {
        return v;
    }
    let _ = ollama::ensure_running(ollama::DEFAULT_URL).await; // the page should not tell the user to start it
    let Some(have) = ollama::installed(ollama::DEFAULT_URL).await else {
        v["state"] = json!("off");
        return v;
    };
    if let Some(model) = wanted.into_iter().find(|m| !ollama::is_installed(&have, m)) {
        v["state"] = json!("missing");
        v["size"] = json!(model_size(shared, &model).await);
        v["model"] = json!(model);
    }
    v
}

async fn model_size(shared: &Shared, model: &str) -> Option<u64> {
    let known = shared.pull.lock().unwrap().size.clone();
    if let Some((_, size)) = known.filter(|(m, _)| m == model) {
        return size;
    }
    let size = ollama::download_size(model).await;
    shared.pull.lock().unwrap().size = Some((model.into(), size));
    size
}

/// Downloads a model after the user pressed Download. One at a time.
pub async fn ollama_pull(shared: std::sync::Arc<Shared>, model: String) {
    let cancel = CancellationToken::new();
    {
        let mut p = shared.pull.lock().unwrap();
        if p.running.is_some() {
            return;
        }
        p.error = None;
        p.running = Some((model.clone(), 0, cancel.clone()));
    }
    let size = model_size(&shared, &model).await;
    let s = shared.clone();
    let r = ollama::pull(ollama::DEFAULT_URL, &model, size, &cancel, move |n| {
        if let Some(run) = s.pull.lock().unwrap().running.as_mut() {
            run.1 = n;
        }
    })
    .await;
    println!("model download ok={}", r.is_ok());
    let mut p = shared.pull.lock().unwrap();
    p.running = None;
    p.error = r
        .err()
        .filter(|e| e.kind != ErrorKind::Cancelled)
        .map(|e| e.message);
}

pub fn ollama_pull_cancel(shared: &Shared) {
    if let Some((_, _, c)) = &shared.pull.lock().unwrap().running {
        c.cancel();
    }
}

pub(crate) fn show_failure(shared: &Shared, e: &ProviderError, id: &str, provider: &str) {
    failure(shared, None, e, id, provider);
}
fn failure(shared: &Shared, invocation: Option<u64>, e: &ProviderError, id: &str, provider: &str) {
    if e.kind == ErrorKind::Cancelled {
        send_scoped(shared, invocation, Ev::ClosePopup);
        return;
    }
    println!("error kind={:?}", e.kind); // never the text
    let fix = fixed_in_settings(shared, e);
    send_scoped(
        shared,
        invocation,
        Ev::ShowPopup(
            Popup::Error {
                action: id.into(),
                message: e.message.clone(),
                provider: provider.into(),
                fix,
            },
            None,
        ),
    );
}

/// The text the selection reader found, or empty when it found none or stopped.
pub(crate) type CaptureRx = watch::Receiver<Option<(String, Option<Origin>)>>;
async fn captured(cap: Option<CaptureRx>) -> Option<(String, Option<Origin>)> {
    let mut rx = cap?;
    loop {
        if let Some(t) = rx.borrow().clone() {
            return Some(t);
        }
        rx.changed().await.ok()?;
    }
}

fn route_changed() -> ProviderError {
    ProviderError::new(
        ErrorKind::Provider,
        "Destination or privacy settings changed. Start a new request.",
    )
}

fn transform_source(id: &str, source: Source, verified: bool) -> bool {
    verified
        && source == Source::Selection
        && matches!(id, "fix" | "translate" | "rewrite" | "simplify")
}

#[test]
fn ring_replacement_requires_verified_transform() {
    for id in ["fix", "rewrite", "simplify", "translate"] {
        assert!(transform_source(id, Source::Selection, true));
        assert!(!transform_source(id, Source::Selection, false));
        for s in [Source::Manual, Source::ScreenText, Source::Voice] {
            assert!(!transform_source(id, s, true));
        }
    }
    for id in [
        "@ask",
        "@write",
        "explain",
        "examples",
        "synonyms",
        "custom",
        "summarize",
    ] {
        assert!(!transform_source(id, Source::Selection, true));
    }
}

#[derive(Clone)]
pub struct Origin {
    pub field: Arc<SelectionSource>,
    context: Option<WindowContext>,
}
impl Origin {
    pub fn capture(cfg: &Settings, field: SelectionSource) -> Self {
        let field = Arc::new(field);
        let context = crate::context_now(cfg, field.hwnd());
        Self { field, context }
    }
}

fn send_scoped(shared: &Shared, id: Option<u64>, ev: Ev) {
    shared.send(match id {
        Some(id) => Ev::Scoped(id, Box::new(ev)),
        None => ev,
    });
}

#[derive(Clone)]
pub(crate) struct Invocation {
    pub id: u64,
    pub cancel: CancellationToken,
}
impl Invocation {
    pub fn accepts(&self, id: u64) -> bool {
        self.id == id && !self.cancel.is_cancelled()
    }
}

/// Owned by the worker after a pick. Its final event retires Esc even on early returns.
pub struct RingRun {
    pub shared: Arc<Shared>,
    pub(crate) job: Invocation,
}
impl std::ops::Deref for RingRun {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        &self.shared
    }
}
impl Drop for RingRun {
    fn drop(&mut self) {
        self.shared.send(Ev::RingFinished(self.job.id));
    }
}
impl RingRun {
    pub(crate) fn send(&self, ev: Ev) {
        send_scoped(self, Some(self.job.id), ev);
    }
    pub(crate) fn send_popup(&self, p: Popup) {
        self.send(Ev::ShowPopup(p, None));
    }
    fn fail(&self, e: &ProviderError, id: &str, provider: &str) {
        failure(self, Some(self.job.id), e, id, provider);
    }
    fn valid_dispatch(
        &self,
        data: &Prepared,
        cfg: &Settings,
        reviewing: bool,
        approved: bool,
    ) -> bool {
        let route = data.route();
        !review_changed(data, cfg, &self.store.load_settings())
            && ((!approved && (reviewing || !route.needs_destination_approval()))
                || self.store.destination_approved(&route.destination.host))
            && !self.job.cancel.is_cancelled()
    }
    fn remember(&self, result: LastRun) -> bool {
        let mut last = self.last.lock().unwrap();
        if self.job.cancel.is_cancelled() {
            return false;
        }
        *last = Some(result);
        true
    }
}

async fn compose_text(
    id: &str,
    reference: Option<String>,
    screen: bool,
    ctrl: &CancellationToken,
    emit: impl FnOnce(Ev),
) -> Option<String> {
    if ctrl.is_cancelled() {
        return None;
    }
    let composer = orbit_core::smart_ring::Composer {
        write: id == "@write",
        screen,
        reference,
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    emit(Ev::Compose(tx, composer));
    let text = tokio::select! {_=ctrl.cancelled()=>return None,t=rx=>t.ok()?};
    (!ctrl.is_cancelled() && !text.trim().is_empty()).then_some(text)
}

pub(crate) async fn run_pick(
    shared: RingRun,
    id: String,
    cap: Option<CaptureRx>,
    from_screen: bool,
    manual: bool,
) {
    let ctrl = shared.job.cancel.clone();
    tokio::time::sleep(Duration::from_millis(80)).await; // let the menu window go away
    if ctrl.is_cancelled() {
        return;
    }
    if is_tool(&id) {
        let proxy = shared.shared.clone();
        send_scoped(&proxy, Some(shared.job.id), Ev::ScreenTool(id, shared));
        return;
    }
    // A website, program or shortcut the user set up runs at once and needs no selection.
    let capture = tokio::select! {_=ctrl.cancelled()=>return,c=captured(cap)=>c};
    if ctrl.is_cancelled() {
        return;
    }
    let (captured_text, origin) = match capture {
        Some((text, origin)) => (Some(text), origin),
        None => (None, None),
    };
    let custom = shared.store.load_settings().custom_actions;
    if let Some(c) = custom.iter().find(|c| c.id == id && !c.kind.is_prompt()) {
        if ctrl.is_cancelled()
            || (c.kind == ActionKind::Keys
                && origin
                    .as_ref()
                    .is_none_or(|o| !o.field.current() || ctrl.is_cancelled()))
        {
            return;
        }
        let (ok, message) = match c.kind {
            ActionKind::Website => (
                crate::sys::shell::open_url(&c.prompt),
                "Could not open the website.",
            ),
            ActionKind::Keys => (
                crate::sys::input::press_combo(&c.prompt).is_ok(),
                "Could not press the keys.",
            ),
            _ => (
                crate::sys::shell::run_app(&c.prompt),
                "Could not start the program.",
            ),
        };
        println!("action=custom kind={:?} ok={ok}", c.kind); // never the address or path
        if !ok {
            let (action, message, provider) = (id, message.into(), String::new());
            shared.send(Ev::ShowPopup(
                Popup::Error {
                    action,
                    message,
                    provider,
                    fix: false,
                },
                None,
            ));
        }
        return;
    }
    let (text, source) = if matches!(id.as_str(), "@ask" | "@write") {
        let reference = captured_text.filter(|t| {
            !t.trim().is_empty()
                && (from_screen
                    || origin
                        .as_ref()
                        .is_some_and(|o| o.field.matches_text(t) && o.field.current()))
        });
        let Some(text) =
            compose_text(&id, reference, from_screen, &ctrl, |ev| shared.send(ev)).await
        else {
            return;
        };
        (text, Source::Manual)
    } else {
        let Some(mut text) = captured_text else {
            shared.send_popup(Popup::Notice {
                action: id,
                message: "Cannot verify this selection. Select text in an accessible field.".into(),
            });
            return;
        };
        if !from_screen
            && origin
                .as_ref()
                .is_none_or(|o| !o.field.matches_text(&text) || !o.field.current())
        {
            shared.send_popup(Popup::Notice {
                action: id,
                message: "Selection unavailable or changed. Select text again.".into(),
            });
            return;
        }
        let source = if text.is_empty() {
            let (tx, rx) = tokio::sync::oneshot::channel();
            shared.send(Ev::AskText(tx, None));
            text = tokio::select! {_=ctrl.cancelled()=>return,t=rx=>t.unwrap_or_default()};
            if text.is_empty() {
                return;
            }
            Source::Manual
        } else if from_screen {
            Source::ScreenText
        } else {
            Source::Selection
        };
        (text, source)
    };
    if ctrl.is_cancelled() {
        return;
    }
    println!(
        "action={id} source={source:?} chars={}",
        text.chars().count()
    ); // never log content

    let mut cfg = shared.store.load_settings();
    let route = Route::resolve(&cfg, Some(&id));
    let Some(result_route) = ResultRoute::resolved(&cfg, &route) else {
        return shared.fail(&route_changed(), &id, &label_of(route.provider));
    };
    let pid = route.provider;
    let label = label_of(pid);
    let to = &route.destination;
    let reviewing = needs_review(&route, manual);
    if !reviewing
        && route.needs_destination_approval()
        && !destination_ok(&shared, Some(&shared.job), &id, &label, to).await
    {
        return;
    }

    if ctrl.is_cancelled() {
        return;
    }
    let overrides = with_rewrite_tone(&cfg.builtin_overrides, cfg.rewrite_tone);
    let base = match build_request(&id, &text, &cfg.language, &cfg.custom_actions, &overrides) {
        Ok(b) => b,
        Err(m) => return shared.fail(&ProviderError::new(ErrorKind::Provider, &m), &id, &label),
    };
    let context = origin
        .as_ref()
        .filter(|_| source == Source::Selection)
        .and_then(|o| o.context.clone())
        .filter(|c| cfg.permits_context(c));
    let mut pending = Pending::new(
        Prepared::action(route, &base, source, context),
        ctrl.clone(),
    );
    pending.invocation = Some(shared.job.id);
    let provider = match pending.authorize(&shared, &mut cfg, reviewing, None).await {
        Ok(Some(p)) => p,
        Ok(None) => return,
        Err(e) => return shared.fail(&e, &id, &label),
    };
    let approved = pending.initially_approved;
    let Some(ready) = pending.active() else {
        return;
    };
    if source == Source::Selection && origin.as_ref().is_none_or(|o| !o.field.current()) {
        shared.send_popup(Popup::Notice {
            action: id,
            message: "The original selection changed. Nothing was sent.".into(),
        });
        return;
    }
    if !shared.valid_dispatch(ready, &cfg, reviewing, approved) {
        return shared.fail(&route_changed(), &id, &label);
    }
    let label = result_route.label();
    shared.send(Ev::ShowPopup(
        Popup::Loading {
            action: id.clone(),
            provider: result_route.provider_model(),
            to: ready.route().destination.text(),
        },
        Some(ctrl.clone()),
    ));
    let s2 = &shared;
    let c2 = ctrl.clone();
    let mut on_partial = move |so_far: &str| {
        if !c2.is_cancelled() {
            s2.send(Ev::Partial(so_far.to_string()));
        }
    };
    if ctrl.is_cancelled() {
        return;
    }
    let result = complete(
        provider.as_ref(),
        ready.request(),
        &ctrl,
        Some(&mut on_partial),
    )
    .await;
    println!(
        "request done ok={} cancelled={}",
        result.is_ok(),
        ctrl.is_cancelled()
    );
    if ctrl.is_cancelled() {
        return;
    }
    match result {
        Ok(result) => {
            let replace = origin
                .map(|o| o.field)
                .filter(|f| transform_source(&id, source, f.editable()) && f.current());
            if !shared.remember(LastRun {
                owner: Some(shared.job.id),
                route: result_route,
                id: id.clone(),
                input: text.clone(),
                base,
                source,
                context: None,
                result: result.clone(),
            }) {
                return;
            }
            if cfg.history && !ctrl.is_cancelled() {
                shared.store.history_add(HistoryEntry {
                    at: now_ms(),
                    action: id.clone(),
                    provider: provider.id().into(),
                    input: text.clone(),
                    output: result.clone(),
                });
            }
            shared.send(Ev::ShowPopup(
                Popup::Result {
                    action: id,
                    text: result,
                    route: label,
                    before: replace.as_ref().map(|_| text),
                    replace,
                },
                None,
            ));
        }
        Err(e) => shared.fail(&e, &id, &label),
    }
}

pub(crate) async fn run_follow_up(
    shared: RingRun,
    owner: Option<u64>,
    field: Option<Arc<SelectionSource>>,
    question: String,
    manual: bool,
) {
    let ctrl = shared.job.cancel.clone();
    if ctrl.is_cancelled() {
        return;
    }
    let prev = shared.last.lock().unwrap().clone();
    let Some(prev) = prev.filter(|r| r.owner == owner) else {
        shared.send_popup(Popup::Notice {
            action: "Follow up".into(),
            message: "The result changed. Start a new request.".into(),
        });
        return;
    };
    println!(
        "action={} followup chars={}",
        prev.id,
        question.chars().count()
    ); // never the text
    let mut cfg = shared.store.load_settings();
    let route = Route::resolve(&cfg, Some(&prev.id));
    let Some(result_route) = ResultRoute::resolved(&cfg, &route) else {
        return shared.fail(&route_changed(), &prev.id, &label_of(route.provider));
    };
    let transfer = prev.route.needs_transfer(&result_route);
    // Voice instructions can contain private material outside the reviewed selection.
    if transfer && prev.source == Source::Voice {
        shared.send_popup(Popup::Notice {
            action: prev.id,
            message: "The voice destination changed. Start a new request.".into(),
        });
        return;
    }
    let pid = route.provider;
    let label = label_of(pid);
    let to = &route.destination;
    let reviewing = transfer || needs_review(&route, manual);
    if !reviewing
        && route.needs_destination_approval()
        && !destination_ok(&shared, Some(&shared.job), &prev.id, &label, to).await
    {
        return;
    }
    if ctrl.is_cancelled() {
        return;
    }
    let req = match prev.refine(route, &question) {
        Ok(r) => r,
        Err(m) => {
            return shared.fail(
                &ProviderError::new(ErrorKind::Provider, &m),
                &prev.id,
                &label,
            )
        }
    };
    let mut pending = Pending::new(req, ctrl.clone());
    pending.invocation = Some(shared.job.id);
    pending.transfer_from = transfer.then(|| prev.route.clone());
    let provider = match pending.authorize(&shared, &mut cfg, reviewing, None).await {
        Ok(Some(p)) => p,
        Ok(None) => return,
        Err(e) => return shared.fail(&e, &prev.id, &label),
    };
    let approved = pending.initially_approved;
    let Some(ready) = pending.active() else {
        return;
    };
    if !shared.valid_dispatch(ready, &cfg, reviewing, approved) {
        return shared.fail(&route_changed(), &prev.id, &label);
    }
    let label = result_route.label();
    shared.send(Ev::ShowPopup(
        Popup::Loading {
            action: prev.id.clone(),
            provider: result_route.provider_model(),
            to: ready.route().destination.text(),
        },
        Some(ctrl.clone()),
    ));
    let mut partial = |text: &str| {
        if !ctrl.is_cancelled() {
            shared.send(Ev::Partial(strip_result_tags(text)));
        }
    };
    let result = complete(
        provider.as_ref(),
        ready.request(),
        &ctrl,
        Some(&mut partial),
    )
    .await
    .map(|t| strip_result_tags(&t));
    if ctrl.is_cancelled() {
        return;
    }
    match result {
        Ok(result) => {
            if cfg.history {
                shared.store.history_add(HistoryEntry {
                    at: now_ms(),
                    action: prev.id.clone(),
                    provider: provider.id().into(),
                    input: prev.input.clone(),
                    output: result.clone(),
                });
            }
            if !shared.remember(LastRun {
                owner: Some(shared.job.id),
                route: result_route,
                result: result.clone(),
                ..prev.clone()
            }) {
                return;
            }
            shared.send(Ev::ShowPopup(
                Popup::Result {
                    before: field.as_ref().map(|_| prev.input.clone()),
                    route: label,
                    text: result,
                    replace: field.filter(|f| {
                        transform_source(&prev.id, prev.source, f.editable())
                            && f.matches_text(&prev.input)
                            && f.current()
                    }),
                    action: prev.id,
                },
                None,
            ));
        }
        Err(e) => shared.fail(&e, &prev.id, &label),
    }
}

/// One tiny request with the saved key; reports success or the provider error message.
pub async fn test_connection(shared: &Shared, provider: ProviderId, model: &str) -> Value {
    let cfg = shared.store.load_settings();
    let p = match build_provider(&shared.store, &cfg, provider, model) {
        Ok(p) => p,
        Err(e) => return json!({"ok": false, "error": e.message}),
    };
    let req = CompletionRequest {
        action_id: "test".into(),
        text: "ping".into(),
        target_language: "English".into(),
        system: "Reply with the single word OK.".into(),
        prompt: "ping".into(),
        ..Default::default()
    };
    let ctrl = CancellationToken::new();
    match tokio::time::timeout(Duration::from_secs(15), p.complete(&req, &ctrl, None)).await {
        Ok(Ok(_)) => json!({"ok": true}),
        Ok(Err(e)) => json!({"ok": false, "error": e.message}),
        Err(_) => {
            ctrl.cancel();
            json!({"ok": false, "error": "The request timed out."})
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Shared {
    fn chat_slot(&self, to: ChatTo) -> &Mutex<Option<CancellationToken>> {
        match to {
            ChatTo::Window => &self.chat,
            ChatTo::Companion | ChatTo::Voice => &self.companion_chat,
        }
    }

    /// Starts a new chat turn: the previous one (in the same place) is cancelled.
    pub fn begin_chat(&self, to: ChatTo) -> CancellationToken {
        let t = CancellationToken::new();
        if let Some(old) = self.chat_slot(to).lock().unwrap().replace(t.clone()) {
            old.cancel();
        }
        t
    }

    pub fn stop_chat(&self) {
        self.stop_chat_in(ChatTo::Window);
    }

    pub fn stop_chat_in(&self, to: ChatTo) {
        if let Some(t) = self.chat_slot(to).lock().unwrap().as_ref() {
            t.cancel();
        }
    }
}

/// The provider and model named in the chat window header.
pub fn chat_info(cfg: &Settings) -> Value {
    let resolved = Route::resolve(cfg, None);
    chat_info_from_route(cfg, &resolved, false, true, None, None)
}

/// Effective Chat header information for the current in-memory conversation selection.
pub fn chat_info_for(cfg: &Settings, state: &orbit_core::chat_route::ConversationState) -> Value {
    chat_info_for_selection(cfg, state.selection())
}

pub fn chat_info_for_selection(
    cfg: &Settings,
    selection: &orbit_core::chat_route::ChatSelection,
) -> Value {
    let mut state = orbit_core::chat_route::ConversationState::new();
    let resolved_res = match selection {
        orbit_core::chat_route::ChatSelection::FollowSettings => state.resolve(cfg),
        orbit_core::chat_route::ChatSelection::Explicit { provider, model } => state
            .select(cfg, *provider, model)
            .and_then(|_| state.resolve(cfg)),
    };
    match resolved_res {
        Ok(route) => {
            let privacy_route = route.to_privacy_route(cfg);
            chat_info_from_route(cfg, &privacy_route, route.is_override, true, None, None)
        }
        Err(err) => {
            let (provider, model, is_override) = match selection {
                orbit_core::chat_route::ChatSelection::FollowSettings => {
                    (cfg.provider, cfg.model.clone(), false)
                }
                orbit_core::chat_route::ChatSelection::Explicit { provider, model } => {
                    (*provider, model.clone(), true)
                }
            };
            let resolved = Route::resolve_for(cfg, provider, &model);
            let reason = match err {
                orbit_core::chat_route::RouteError::MissingEndpoint
                | orbit_core::chat_route::RouteError::InvalidEndpoint => {
                    "Set a valid server address in Settings, AI provider."
                }
                orbit_core::chat_route::RouteError::MissingModel
                | orbit_core::chat_route::RouteError::InvalidModel => {
                    "Pick or enter a valid model name."
                }
                orbit_core::chat_route::RouteError::MissingOrigin => {
                    "Start a new chat to continue."
                }
            };
            chat_info_from_route(
                cfg,
                &resolved,
                is_override,
                false,
                Some(reason),
                Some("settings"),
            )
        }
    }
}

fn chat_route_id(data: &Prepared, cfg: &Settings) -> Value {
    match data.explicit_route() {
        Some((provider, model)) => chat_info_for_selection(
            cfg,
            &orbit_core::chat_route::ChatSelection::Explicit {
                provider,
                model: model.to_owned(),
            },
        )["route"]
            .clone(),
        None => chat_info(cfg)["route"].clone(),
    }
}

fn chat_info_from_route(
    cfg: &Settings,
    resolved: &Route,
    is_override: bool,
    available: bool,
    reason: Option<&str>,
    fix: Option<&str>,
) -> Value {
    let model = &resolved.model;
    let host = &resolved.destination.host;
    // Distinguish paths on the same host without exposing the private URL path in the header or IPC.
    use sha2::{Digest, Sha256};
    let endpoint = if resolved.provider == ProviderId::Custom {
        &cfg.custom_url
    } else {
        host
    };
    let route = format!(
        "{:?}-{:x}",
        resolved.provider,
        Sha256::digest(endpoint.as_bytes())
    );
    let mut v = json!({
        "provider": label_of(resolved.provider),
        "model": model,
        "host": host,
        "port": resolved.port,
        "local": resolved.destination.local,
        "route": route,
        "isOverride": is_override,
        "available": available,
    });
    if let Some(r) = reason {
        v["reason"] = json!(r);
    }
    if let Some(f) = fix {
        v["fix"] = json!(f);
    }
    v
}

pub const CHANGED: &str = "The destination changed. Check the chat header and send again.";
pub const NEW_CHAT: &str = "Start a new chat or switch back to the previous destination.";

/// Native ownership of in-memory history stays independent of the page's label.
pub fn accept_chat(
    origin: &mut Option<String>,
    count: usize,
    shown: &Value,
    current: &Value,
) -> Result<(), &'static str> {
    if shown != current {
        return Err(CHANGED);
    }
    let route = current["route"].as_str().ok_or(CHANGED)?;
    if count > 1 && origin.as_deref() != Some(route) {
        return Err(NEW_CHAT);
    }
    *origin = Some(route.into());
    Ok(())
}

pub fn chat_context_for(
    cached: Option<&WindowContext>,
    captured_route: Option<&str>,
    info: &Value,
    cfg: &Settings,
) -> Option<WindowContext> {
    let route = info["route"].as_str()?;
    cached
        .filter(|ctx| captured_route == Some(route) && cfg.permits_context(ctx))
        .cloned()
}

/// Where a chat turn's reply goes: the chat window, or the companion's panel (fork).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatTo {
    Voice,
    Window,
    Companion,
}

impl ChatTo {
    /// The page event for a turn's step (`delta`, `done`, `stopped`, `error`).
    fn channel(self, step: &str) -> &'static str {
        match (self, step) {
            (ChatTo::Voice, "delta") => "vc-delta",
            (ChatTo::Voice, "done") => "vc-done",
            (ChatTo::Voice, _) => "vc-stopped",
            (ChatTo::Window, "delta") => "chat-delta",
            (ChatTo::Window, "done") => "chat-done",
            (ChatTo::Window, "stopped") => "chat-stopped",
            (ChatTo::Window, _) => "chat-error",
            (ChatTo::Companion, "delta") => "companion-delta",
            (ChatTo::Companion, "done") => "companion-done",
            (ChatTo::Companion, "stopped") => "companion-stopped",
            (ChatTo::Companion, _) => "companion-error",
        }
    }
}

pub(crate) struct ChatDraft {
    pub messages: Vec<orbit_core::chat::ChatMessage>,
    pub context: Option<WindowContext>,
    /// Native Companion target only. Explicit Chat attachments have no automatic target.
    pub window_program: Option<String>,
    pub window_permission: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
    pub selection: orbit_core::chat_route::ChatSelection,
    pub transfer: Option<orbit_core::privacy::TransferInfo>,
}

impl ChatDraft {
    fn prepare(&mut self, cfg: &Settings, to: ChatTo) -> Result<Prepared, &'static str> {
        if to == ChatTo::Voice {
            self.context = None;
            self.window_program = None;
            return Ok(Prepared::voice_chat(
                cfg,
                std::mem::take(&mut self.messages),
            ));
        }
        if to == ChatTo::Companion {
            let allowed = self
                .window_program
                .as_ref()
                .is_some_and(|app| !cfg.excludes(app));
            if !allowed {
                self.context = None;
            }
            if !allowed || !cfg.companion_see_window {
                for message in &mut self.messages {
                    message.attachments = None;
                }
            }
        }
        let explicit = match (&self.selection, to) {
            (
                orbit_core::chat_route::ChatSelection::Explicit { provider, model },
                ChatTo::Window,
            ) => Some((*provider, model.clone())),
            _ => None,
        };
        if to == ChatTo::Window {
            if let Some(transfer) = self.transfer.take() {
                return Prepared::chat_transfer(
                    cfg,
                    explicit,
                    &self.messages,
                    self.context.take(),
                    transfer,
                );
            }
        }
        let prepared = Prepared::chat_with_route(
            cfg,
            explicit,
            &self.messages,
            self.context.take(),
            to == ChatTo::Companion,
        );
        if let Some(turns) = prepared.request().messages.as_deref() {
            if let Some(reason) =
                orbit_core::privacy::unsupported_chat_content(prepared.route().provider, turns)
            {
                return Err(reason);
            }
        }
        Ok(prepared)
    }
}

/// One chat turn: the whole conversation goes out and the reply streams back.
#[allow(clippy::too_many_arguments)]
pub async fn run_chat(
    shared: std::sync::Arc<Shared>,
    id: u64,
    mut draft: ChatDraft,
    expected: Value,
    to: ChatTo,
    ctrl: CancellationToken,
    manual: bool,
    tools: Option<orbit_core::mcp_chat::Plan>,
) {
    if ctrl.is_cancelled() {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})));
    }
    let mut cfg = shared.store.load_settings();
    let current_info = if to == ChatTo::Window {
        chat_info_for_selection(&cfg, &draft.selection)
    } else {
        chat_info(&cfg)
    };
    if current_info != expected {
        if to == ChatTo::Window {
            shared.send(Ev::Chat("chat-info", current_info));
        }
        return shared.send(Ev::Chat(
            to.channel("error"),
            json!({"id":id,"message":CHANGED}),
        ));
    }
    if current_info["available"] == json!(false) {
        let message = current_info["reason"]
            .as_str()
            .unwrap_or("That model or provider is not available.");
        return chat_failure(
            &shared,
            id,
            &ProviderError::new(ErrorKind::NoKey, message),
            to,
        );
    }
    let prepared = match draft.prepare(&cfg, to) {
        Ok(p) => p,
        Err(reason) => {
            return chat_failure(
                &shared,
                id,
                &ProviderError::new(ErrorKind::Provider, reason),
                to,
            );
        }
    };
    let mut pending = Pending::new(prepared, ctrl.clone());
    let Some(ready) = pending.active() else {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})));
    };
    let reviewing = needs_review_prepared(ready, manual);
    let provider = match pending
        .authorize(
            &shared,
            &mut cfg,
            reviewing,
            draft.window_program.as_deref(),
        )
        .await
    {
        Ok(Some(p)) => p,
        Ok(None) => return shared.send(Ev::Chat(to.channel("stopped"), json!({"id":id}))),
        Err(e) => return chat_failure(&shared, id, &e, to),
    };
    let Some(ready) = pending.active() else {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id":id})));
    };
    let req = ready.request();
    // The panel chip can be dismissed while a review is queued or credentials load.
    if to == ChatTo::Companion
        && !ready.preview().optional.files.is_empty()
        && draft
            .window_permission
            .as_deref()
            .is_none_or(crate::companion_win::window_revoked)
    {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id":id})));
    }
    // Use the already approved request, including any omissions. No second destination or round trip.
    let routed = routed_panel_request(req, to, manual);
    let routing = routed.is_some();
    let req = routed.as_ref().unwrap_or(req);
    let (s2, c2) = (shared.clone(), ctrl.clone());
    let mut on_partial = move |so_far: &str| {
        if to != ChatTo::Voice
            && !c2.is_cancelled()
            && (!routing || router::visible_partial(so_far))
        {
            s2.send(Ev::Chat(
                to.channel("delta"),
                json!({"id": id, "text": so_far}),
            ));
        }
    };
    if ctrl.is_cancelled() {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})));
    }
    let result = if let Some(plan) = tools.filter(|_| to == ChatTo::Window) {
        let host = &ready.route().destination.host;
        let approved = shared.store.destination_approved(host);
        let key = || provider_key_name(ready.route().provider).and_then(|k| shared.store.key(k));
        let original_key = key();
        crate::chat_tools::run(
            plan,
            id,
            provider.as_ref(),
            req,
            &ctrl,
            || {
                let next = shared.store.load_settings();
                !review_changed(ready, &cfg, &next)
                    && cfg.mcp == next.mcp
                    && key() == original_key
                    && (!approved || shared.store.destination_approved(host))
            },
            |p| shared.send(Ev::ChatTool(p)),
        )
        .await
    } else {
        complete(provider.as_ref(), req, &ctrl, Some(&mut on_partial)).await
    };
    match result {
        Ok(text) if routing => {
            let window = !ready.preview().optional.files.is_empty();
            if ctrl.is_cancelled() || review_changed(ready, &cfg, &shared.store.load_settings())
                || (window && draft.window_permission.as_deref().is_none_or(crate::companion_win::window_revoked))
            {
                return shared.send(Ev::Chat("companion-stopped", json!({"id":id})));
            }
            shared.send(companion_response(id, req, text, window));
        }
        Ok(text) if to == ChatTo::Window => {
            shared.send(chat_completed(id, text, &draft.messages, ready));
        }
        Ok(text) => shared.send(Ev::Chat(
            to.channel("done"),
            json!({"id": id, "text": text,"windowIncluded":to==ChatTo::Companion && !ready.preview().optional.files.is_empty()}),
        )),
        Err(e) if e.kind == ErrorKind::Cancelled => {
            shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})))
        }
        Err(e) => chat_failure(&shared, id, &e, to),
    }
}

fn routed_panel_request(
    req: &CompletionRequest,
    to: ChatTo,
    manual: bool,
) -> Option<CompletionRequest> {
    if to != ChatTo::Companion || manual {
        return None;
    }
    let mut routed = req.clone();
    routed.system.push_str(router::INSTRUCTIONS);
    Some(routed)
}

fn companion_response(id: u64, req: &CompletionRequest, text: String, window: bool) -> Ev {
    use orbit_core::agent::{companion_intent, CompanionIntent};
    use orbit_core::chat::Role;
    let Some(last) = req
        .messages
        .as_ref()
        .and_then(|m| m.last())
        .filter(|m| m.role == Role::User)
    else {
        return Ev::Chat("companion-stopped", json!({"id":id}));
    };
    let guide = companion_intent(&last.content) == CompanionIntent::Guide;
    let (answer, guidance) = match router::parse(&text, &last.content, window, guide) {
        router::Response::Answer => (text, guide),
        router::Response::Guidance(answer) => (answer, true),
        router::Response::Propose(action) => return Ev::CompanionProposal(id, action),
        router::Response::Invalid => {
            return Ev::Chat(
                "companion-error",
                json!({
                    "id":id, "message":"I couldn't verify that suggestion. Please rephrase your request."
                }),
            )
        }
    };
    Ev::Chat(
        "companion-done",
        json!({"id":id,"text":answer,"windowIncluded":window,"guidance":guidance}),
    )
}

/// Only return the approved question and attachment names to the event loop.
/// The page can retain a sanitized filename note without replaying file contents.
fn chat_completed(
    id: u64,
    text: String,
    draft: &[orbit_core::chat::ChatMessage],
    ready: &Prepared,
) -> Ev {
    let Some(question) = ready.request().messages.as_ref().and_then(|m| m.last()) else {
        return Ev::Chat("chat-stopped", json!({"id":id}));
    };
    let original_files = draft
        .last()
        .and_then(|m| m.attachments.as_ref())
        .map_or(0, Vec::len);
    let omitted = question.attachments.as_ref().map_or(0, Vec::len) < original_files;
    let approved = orbit_core::chat::ChatMessage {
        role: question.role,
        content: question.content.clone(),
        attachments: question.attachments.as_ref().map(|files| {
            files
                .iter()
                .map(|f| orbit_core::chat::Attachment {
                    kind: f.kind,
                    name: f.name.clone(),
                    mime: f.mime.clone(),
                    data: String::new(),
                })
                .collect()
        }),
    };
    Ev::ChatCompleted(id, text, approved, omitted)
}

fn chat_failure(shared: &Shared, id: u64, e: &ProviderError, to: ChatTo) {
    println!("chat error kind={:?}", e.kind); // never the text
    let mut v = json!({"id": id, "message": e.message});
    if fixed_in_settings(shared, e) {
        v["fix"] = json!("settings");
    }
    shared.send(Ev::Chat(to.channel("error"), v));
}

fn speech_provider_for(
    store: &Store,
    cfg: &Settings,
    pid: ProviderId,
    model: &str,
    key: impl FnOnce(&str) -> Option<String>,
) -> Result<Box<dyn Provider>, ProviderError> {
    let provider = provider_for(cfg, pid, model, key)?;
    // The custom key is loaded after capture. Do not pair a newly edited
    // credential with the previous endpoint, even on the same host.
    if pid == ProviderId::Custom && cfg.custom_url != store.load_settings().custom_url {
        return Err(ProviderError::new(ErrorKind::Cancelled, "Cancelled."));
    }
    Ok(provider)
}

fn manual_speech_text(text: String, pending: &PendingSelection, store: &Store) -> String {
    if !text.is_empty() && pending.valid(store) {
        text
    } else {
        String::new()
    }
}

#[test]
fn ov02_manual_speech_rejects_text_after_destination_change() {
    use orbit_core::settings::TtsProvider;
    let initial = Settings::default();
    let offline = Settings {
        tts_provider: TtsProvider::System,
        ..initial.clone()
    };
    let tmp = crate::store::recoverable::Temp::new();
    let submit = |current: &Settings, translate| {
        tmp.0.save_settings(current).unwrap();
        let pending = crate::speech::SpeechState::default()
            .watch_selection(orbit_core::settings::SpeechRoute::read(&initial, translate));
        manual_speech_text("synthetic".into(), &pending, &tmp.0)
    };
    assert_eq!(submit(&initial, false), "synthetic");
    assert!(submit(&offline, false).is_empty());
    let local = Settings {
        provider: ProviderId::Ollama,
        ..initial.clone()
    };
    assert_eq!(submit(&local, false), "synthetic");
    assert!(submit(&local, true).is_empty());
    std::fs::write(tmp.0.dir.join("settings.json"), b"{").unwrap();
    let pending = crate::speech::SpeechState::default()
        .watch_selection(orbit_core::settings::SpeechRoute::read(&initial, false));
    assert!(manual_speech_text("synthetic".into(), &pending, &tmp.0).is_empty());
}

// None cancels the entire request. Only a genuine empty selection may open a paste box.
fn capture_for_speech(
    store: &Store,
    pending: &PendingSelection,
    capture: impl FnOnce() -> String,
) -> Option<String> {
    if !pending.valid(store) {
        return None;
    }
    let text = capture();
    pending.valid(store).then_some(text)
}

async fn speech_selection(shared: Arc<Shared>, pending: Arc<PendingSelection>) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        capture_for_speech(&shared.store, &pending, || {
            shared.capture.capture_selection()
        })
    })
    .await
    .ok()
    .flatten()
}

#[test]
fn speech_selection_does_not_resume_after_switching_back() {
    use orbit_core::settings::{SpeechRoute, TtsProvider};
    let tmp = crate::store::recoverable::Temp::new();
    let mut speech = crate::speech::SpeechState::default();
    let initial = Settings::default();
    let voice = speech.watch_selection(SpeechRoute::voice(&initial));
    let read = speech.watch_selection(SpeechRoute::read(&initial, false));
    let translate = speech.watch_selection(SpeechRoute::read(&initial, true));
    let mut next = initial.clone();
    next.rate = 1.25;
    speech.settings_saved(&next);
    assert_eq!(
        capture_for_speech(&tmp.0, &read, String::new),
        Some(String::new())
    );
    assert!(!voice.cancelled() && !translate.cancelled());
    next.provider = ProviderId::Ollama;
    speech.settings_saved(&next);
    speech.settings_saved(&initial);
    for pending in [voice, translate] {
        assert!(capture_for_speech(&tmp.0, &pending, || panic!("stale capture")).is_none());
    }
    assert!(capture_for_speech(&tmp.0, &read, || {
        next.tts_provider = TtsProvider::System;
        speech.settings_saved(&next);
        speech.settings_saved(&initial);
        "synthetic".into()
    })
    .is_none());
    let retry = speech.watch_selection(SpeechRoute::read(&initial, false));
    assert_eq!(
        capture_for_speech(&tmp.0, &retry, || "synthetic".into()).as_deref(),
        Some("synthetic")
    );
}

#[test]
fn voice_selection_rejects_provider_change_before_and_during_capture() {
    let tmp = crate::store::recoverable::Temp::new();
    let initial = Settings {
        provider: ProviderId::Openai,
        ..Settings::default()
    };
    let local = Settings {
        provider: ProviderId::Ollama,
        ..initial.clone()
    };
    tmp.0.save_settings(&local).unwrap();
    let mut reads = 0;
    let pending = crate::speech::SpeechState::default()
        .watch_selection(orbit_core::settings::SpeechRoute::voice(&initial));
    let result = capture_for_speech(&tmp.0, &pending, || {
        reads += 1;
        "synthetic".into()
    });
    assert_eq!(reads, 0);
    assert!(result.is_none());
    tmp.0.save_settings(&initial).unwrap();
    assert!(capture_for_speech(&tmp.0, &pending, || {
        tmp.0.save_settings(&local).unwrap();
        "synthetic".into()
    })
    .is_none());
}

#[test]
fn shortcut_selection_rejects_provider_change_during_capture() {
    let tmp = crate::store::recoverable::Temp::new();
    let initial = Settings::default();
    for translate in [false, true] {
        tmp.0.save_settings(&initial).unwrap();
        let mut next = initial.clone();
        if translate {
            next.provider = ProviderId::Ollama;
        } else {
            next.tts_provider = orbit_core::settings::TtsProvider::System;
        }
        let pending = crate::speech::SpeechState::default()
            .watch_selection(orbit_core::settings::SpeechRoute::read(&initial, translate));
        let result = capture_for_speech(&tmp.0, &pending, || {
            tmp.0.save_settings(&next).unwrap();
            "synthetic".into()
        });
        assert!(result.is_none(), "translate={translate}");
    }
}

/// Reads the selection for a read-aloud shortcut (a paste box if there is none), then hands the text to the main thread.
pub async fn run_speak_capture(
    shared: Arc<Shared>,
    translate: bool,
    cfg: Settings,
    pending: Arc<PendingSelection>,
) {
    let t = Instant::now();
    // Ctrl, Alt, Shift and Win must be up before the selection is read; most people let go well before the limit.
    while t.elapsed() < Duration::from_millis(150)
        && [0x10, 0x11, 0x12, 0x5B, 0x5C]
            .into_iter()
            .any(crate::sys::keys::is_down)
    {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let Some(mut text) = speech_selection(shared.clone(), pending.clone()).await else {
        return shared.send(Ev::CaptureDone);
    };
    let source = if text.is_empty() {
        "manual"
    } else {
        "selection"
    };
    println!("speech selection_ms={}", t.elapsed().as_millis());
    if text.is_empty() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        shared.send(Ev::AskText(tx, Some(pending.clone())));
        text = manual_speech_text(rx.await.unwrap_or_default(), &pending, &shared.store);
    }
    if !text.is_empty() {
        println!(
            "action={} source={source} chars={}",
            if translate {
                "translate-speak"
            } else {
                "speak"
            },
            text.chars().count()
        ); // never the text
        shared.send(Ev::SpeakText(text, translate, Box::new(cfg)));
    }
    shared.send(Ev::CaptureDone);
}

/// Helper shared by `translate_for_speech` and unit tests so destination consent
/// can be verified without a platform event loop.
async fn run_translate_for_speech(
    store: &Store,
    confirm: &Mutex<Confirmations>,
    ctl: &CancellationToken,
    text: &str,
    cfg: &Settings,
    on_confirm: impl FnOnce(u64, String, String, String),
    on_approved: impl FnOnce() -> Option<watch::Sender<(String, bool)>>,
) -> Option<(
    Option<watch::Sender<(String, bool)>>,
    Result<String, String>,
)> {
    let (pid, model) = action_route(cfg, "translate");
    let label = label_of(pid);
    let to = destination(pid, &cfg.custom_url);
    let pending = {
        let mut state = confirm.lock().unwrap();
        if store.destination_approved(&to.host) {
            None
        } else {
            Some(state.ask(&to.host))
        }
    };
    let approved = match pending {
        None => true,
        Some((id, rx)) => {
            on_confirm(id, "translate".into(), label.clone(), to.text());
            tokio::select! {
                _ = ctl.cancelled() => false,
                ok = rx => ok.unwrap_or(false),
            }
        }
    };
    if !approved || ctl.is_cancelled() {
        return Some((None, Err("Cancelled.".into())));
    }
    let live = on_approved();
    let result = match speech_provider_for(store, cfg, pid, &model, |name| store.key(name)) {
        Err(e) => Err(e.message),
        Ok(provider) => match build_request(
            "translate",
            text,
            &cfg.language,
            &cfg.custom_actions,
            &Default::default(),
        ) {
            Err(m) => Err(m),
            Ok(req) => {
                let mut forward = |s: &str| {
                    if let Some(tx) = &live {
                        tx.send_replace((s.to_string(), false));
                    }
                };
                let on_partial: Option<&mut (dyn FnMut(&str) + Send)> =
                    live.is_some().then_some(&mut forward as _);
                complete(provider.as_ref(), &req, ctl, on_partial).await
            }
            .map_err(|e| {
                if e.kind == ErrorKind::Cancelled {
                    "Cancelled.".to_string()
                } else {
                    e.message
                }
            }),
        },
    };
    if ctl.is_cancelled() {
        return None;
    }
    Some((live, result))
}

/// The translation for "translate and read aloud", through the Translate action's own provider and model.
/// Authorizes the Translate destination separately from the selected playback voice before any network call.
pub async fn translate_for_speech(
    shared: std::sync::Arc<Shared>,
    job: u64,
    ctl: CancellationToken,
    text: String,
    cfg: Settings,
) {
    let outcome = run_translate_for_speech(
        &shared.store,
        &shared.confirm,
        &ctl,
        &text,
        &cfg,
        |id, action, provider, to| {
            if let Some(old) = shared.current.lock().unwrap().take() {
                old.cancel();
            }
            shared.send_popup(Popup::Confirm {
                id,
                action,
                provider,
                to,
            });
        },
        || {
            (cfg.tts_provider == orbit_core::settings::TtsProvider::Gemini).then(|| {
                crate::speech::spawn_live_gemini(
                    shared.clone(),
                    job,
                    orbit_core::settings::effective_tts_voice(&cfg),
                    cfg.rate,
                    ctl.clone(),
                )
            })
        },
    )
    .await;
    let Some((live, result)) = outcome else {
        return;
    };
    match (live, result) {
        (Some(tx), Ok(text)) => {
            tx.send_replace((text, true));
        }
        (_, result) => shared.send(Ev::SpeechText(
            job,
            result,
            crate::speech::Playback::from(&cfg),
        )),
    }
}

/// A spoken request. The transcript is the instruction; when it talks about "this" or the selection, the selected text is read
/// now (the keys are up) and goes along as the data to work on. Otherwise nothing is read. Nothing of either is logged.
pub async fn run_voice(
    shared: Arc<Shared>,
    instruction: String,
    cfg: Settings,
    pending: Option<Arc<PendingSelection>>,
    answer: Option<PendingAnswer>,
) {
    let mut selection = String::new();
    if let Some(guard) = pending {
        let Some(t) = speech_selection(shared.clone(), guard).await else {
            return;
        };
        selection = t
            .chars()
            .take(orbit_core::voice::MAX_SELECTION_CHARS)
            .collect();
    }
    println!(
        "action=voice chars={} selection={}",
        instruction.chars().count(),
        selection.chars().count()
    ); // never the text
    let label = label_of(cfg.provider);
    let provider =
        match speech_provider_for(&shared.store, &cfg, cfg.provider, &cfg.model, |name| {
            shared.store.key(name)
        }) {
            Ok(p) => p,
            Err(e) => return show_failure(&shared, &e, "voice", &label),
        };
    let to = destination(cfg.provider, &cfg.custom_url);
    if !destination_ok(&shared, None, "voice", &label, &to).await {
        return;
    }
    let ctrl = shared.begin();
    shared.send(Ev::ShowPopup(
        Popup::Loading {
            action: "voice".into(),
            provider: label.clone(),
            to: to.text(),
        },
        Some(ctrl.clone()),
    ));
    let base = match orbit_core::prompts::build_instruction(&instruction, &cfg.language, &selection)
    {
        Ok(b) => b,
        Err(m) => {
            return show_failure(
                &shared,
                &ProviderError::new(ErrorKind::Provider, &m),
                "voice",
                &label,
            )
        }
    };
    let (s2, c2) = (shared.clone(), ctrl.clone());
    let mut on_partial = move |so_far: &str| {
        if !c2.is_cancelled() {
            s2.send(Ev::Partial(so_far.to_string()));
        }
    };
    let result = complete(provider.as_ref(), &base, &ctrl, Some(&mut on_partial)).await;
    if ctrl.is_cancelled() {
        return;
    }
    match result {
        Ok(result) => {
            let Some(route) = ResultRoute::resolved(&cfg, &Route::resolve(&cfg, None)) else {
                return;
            };
            let voice_route = route.label();
            *shared.last.lock().unwrap() = Some(LastRun {
                owner: None,
                route,
                id: "voice".into(),
                input: selection.clone(),
                base,
                source: Source::Voice,
                context: None,
                result: result.clone(),
            });
            shared.send(Ev::ShowPopup(
                Popup::Result {
                    action: "voice".into(),
                    route: voice_route,
                    before: None,
                    text: result.clone(),
                    replace: None,
                },
                None,
            ));
            if let Some(answer) = answer {
                shared.send(Ev::SpeakAnswer(
                    orbit_core::speech_text::first_speakable(
                        &result,
                        orbit_core::speech_text::VOICE_ANSWER_MAX,
                    ),
                    answer,
                )); // after the card, so Esc stops the voice first
            }
            if cfg.history && shared.store.load_settings().history {
                shared.store.history_add(HistoryEntry {
                    at: now_ms(),
                    action: "voice".into(),
                    provider: provider.id().into(),
                    input: selection,
                    output: result,
                }); // never what was said
            }
        }
        Err(e) => show_failure(&shared, &e, "voice", &label),
    }
}

#[cfg(test)]
fn chat_request(
    cfg: &Settings,
    messages: &[orbit_core::chat::ChatMessage],
    context: Option<WindowContext>,
    to: ChatTo,
) -> Prepared {
    Prepared::chat(cfg, messages, context, to == ChatTo::Companion)
}

#[cfg(test)]
mod privacy8 {
    use super::*;

    #[test]
    fn ring_followup_transfer_requires_model_or_endpoint_change() {
        let cfg = Settings::default();
        let route = |pid, model| {
            ResultRoute::resolved(&cfg, &Route::resolve_for(&cfg, pid, model)).unwrap()
        };
        let a = route(ProviderId::Ollama, "a");
        assert!(a.needs_transfer(&route(ProviderId::Ollama, "b")));
        let b = route(ProviderId::Openai, "b");
        assert!(a.needs_transfer(&b));
        assert!(b.needs_transfer(&route(ProviderId::Gemini, "b")));
        let path = |s: &str| {
            let mut cfg = custom(1234);
            cfg.custom_url = format!("https://example.invalid/{s}");
            ResultRoute::resolved(&cfg, &Route::resolve(&cfg, None)).unwrap()
        };
        assert!(!path("private-path").label().contains("private-path"));
        assert!(path("one").needs_transfer(&path("two")));
        assert!(!path("one").needs_transfer(&path("one")));
    }

    #[test]
    fn refine_keeps_original_and_only_latest_result_without_window_context() {
        let mut cfg = custom(9011);
        cfg.share_context = true;
        let route = Route::resolve(&cfg, Some("fix"));
        let mut last = LastRun {
            owner: Some(1),
            id: "fix".into(),
            input: "ORIGINAL".into(),
            route: ResultRoute::resolved(&cfg, &route).unwrap(),
            source: Source::Selection,
            base: build_request("fix", "ORIGINAL", "en", &[], &Default::default()).unwrap(),
            context: None,
            result: "DRAFT_ONE".into(),
        };
        let first = last
            .refine(Route::resolve(&cfg, Some("fix")), "FIRST_REQUEST")
            .unwrap();
        assert!(first.request().prompt.contains("DRAFT_ONE"));
        last.result = "DRAFT_TWO".into();
        let second = last.refine(route, "SECOND_REQUEST").unwrap();
        assert!(second.context().is_none());
        let prompt = &second.request().prompt;
        for expected in ["ORIGINAL", "DRAFT_TWO", "SECOND_REQUEST"] {
            assert!(prompt.contains(expected));
        }
        assert!(!prompt.contains("FIRST_REQUEST") && !prompt.contains("DRAFT_ONE"));
    }

    #[test]
    fn card_without_current_field_never_exposes_before_or_replace() {
        let mut popup = Popup::Result {
            action: "fix".into(),
            text: "answer".into(),
            route: "Local · model".into(),
            before: Some("private input".into()),
            replace: None,
        };
        let payload = popup.take_json();
        assert_eq!(payload["canReplace"], false);
        assert_eq!(payload["text"], "answer");
        assert!(!payload.to_string().contains("private input"));
    }

    #[test]
    fn panel_router_is_scoped_to_send_and_only_proposes_the_approved_user_text() {
        let question = "Could you arrange these windows side by side?";
        let req = CompletionRequest {
            messages: orbit_core::chat::parse_chat(&json!([
                {"role":"user","content":"Previous request"},
                {"role":"assistant","content":"open Paint"},
                {"role":"user","content":question}
            ])),
            ..Default::default()
        };
        for to in [ChatTo::Window, ChatTo::Voice] {
            assert!(routed_panel_request(&req, to, false).is_none());
        }
        assert!(routed_panel_request(&req, ChatTo::Companion, true).is_none());
        let routed = routed_panel_request(&req, ChatTo::Companion, false).unwrap();
        assert_eq!(routed.messages, req.messages);
        assert!(routed.system.contains(router::INSTRUCTIONS));
        assert!(req.system.is_empty());
        let raw = r#"ORBIT_TOOL {"tool":"computer_control"}"#;
        assert!(matches!(companion_response(7, &routed, raw.into(), false),
            Ev::CompanionProposal(7, router::Action::Plan(task)) if task == question));
        let invalid = r#"ORBIT_TOOL {"tool":"open_app","name":"Paint"}"#;
        assert!(matches!(
            companion_response(7, &routed, invalid.into(), false),
            Ev::Chat("companion-error", _)
        ));
        let clarify = r#"ORBIT_TOOL {"tool":"clarify","question":"Which windows?"}"#;
        assert!(
            matches!(companion_response(7, &routed, clarify.into(), false),
            Ev::Chat("companion-done", p) if p["guidance"] == true && p["text"] == "Which windows?")
        );
    }

    // Concurrent HTTP fixtures intermittently lose loopback responses on Windows.
    // Serialize only these fixtures, outside their request timeouts.
    static LOOPBACK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    // Prefer IPv6 as in orbit-providers' Windows loopback fixtures.
    async fn loopback() -> tokio::net::TcpListener {
        let addresses: &[std::net::SocketAddr] = &[
            ([0, 0, 0, 0, 0, 0, 0, 1], 0).into(),
            ([127, 0, 0, 1], 0).into(),
        ];
        tokio::net::TcpListener::bind(addresses).await.unwrap()
    }

    #[tokio::test]
    async fn ring_followup_transfer_reviews_exact_input_and_never_reuses_consent() {
        use orbit_core::privacy::PreviewMode;
        let _lock = LOOPBACK.lock().await;
        let socket = loopback().await;
        let base = build_request("fix", "RING_SELECTION", "en", &[], &Default::default()).unwrap();
        for case in [
            "deny",
            "cancel",
            "endpoint",
            "model",
            "revoked",
            "model_only",
            "approved_remote",
            "local_remote",
            "wire",
            "omit",
            "same",
        ] {
            let mut cfg = fixture_config(&socket);
            if !matches!(case, "wire" | "omit" | "same") {
                cfg.custom_url = "https://second.invalid/private-path".into();
            }
            cfg.request_preview = if case == "approved_remote" {
                PreviewMode::Standard
            } else {
                PreviewMode::Accept
            };
            let mut next = cfg.clone();
            if case == "endpoint" {
                next.custom_url.push_str("/changed");
            }
            if case == "model" {
                next.model = "different".into();
            }
            let mut old = cfg.clone();
            if case == "local_remote" {
                old.provider = ProviderId::Ollama;
            } else if case == "model_only" {
                old.model = "previous-model".into();
            } else if case != "same" {
                old.custom_url = "https://first.invalid/private-source".into();
            }
            let prior = ResultRoute::resolved(&old, &Route::resolve(&old, Some("fix"))).unwrap();
            let route = Route::resolve(&cfg, Some("fix"));
            let new = ResultRoute::resolved(&cfg, &route).unwrap();
            let data = Prepared::follow_up(
                route,
                &base,
                Source::Selection,
                None,
                "RING_PREVIOUS",
                "RING_QUESTION",
            )
            .unwrap();
            let token = CancellationToken::new();
            let mut pending = Pending::new(data, token.clone());
            pending.invocation = Some(9);
            pending.transfer_from = prior.needs_transfer(&new).then_some(prior);
            let mut reviews = 0;
            let mut builds = 0;
            let mut checks = 0;
            let outcome = pending
                .authorize_checked(
                    &mut cfg,
                    false,
                    None,
                    |ev| {
                        if let Ev::ShowPopup(Popup::Review { payload, handle }, _) = ev {
                            reviews += 1;
                            assert_eq!(reviews, 1);
                            assert_eq!(payload["selection"], "RING_SELECTION");
                            assert_eq!(payload["previous"], "RING_PREVIOUS");
                            assert_eq!(payload["input"], "RING_QUESTION");
                            assert_eq!(
                                payload["transfer"]["localToRemote"],
                                case == "local_remote"
                            );
                            assert!(!payload.to_string().contains("private-"));
                            assert!(!handle.remember);
                            if case == "cancel" {
                                token.cancel();
                                return;
                            }
                            let omit = if case == "omit" {
                                vec!["previous"]
                            } else {
                                vec![]
                            };
                            let args = if matches!(
                                case,
                                "deny" | "approved_remote" | "local_remote" | "model_only"
                            ) {
                                json!([handle.id, false])
                            } else {
                                json!([handle.id, true, omit])
                            };
                            let answer = handle.decide(&args).unwrap();
                            handle.answer.send(answer).unwrap();
                        }
                    },
                    || next.clone(),
                    |cfg, r| {
                        builds += 1;
                        assert!(matches!(case, "wire" | "omit" | "same"));
                        provider_for(cfg, r.provider, &r.model, |_| None)
                    },
                    |_| true,
                    |_| {
                        checks += 1;
                        case != "revoked" || checks == 1
                    },
                )
                .await;
            assert_eq!(reviews, usize::from(case != "same"), "{case}");
            if matches!(case, "wire" | "omit" | "same") {
                let provider = outcome.unwrap().unwrap();
                let request = pending.active().unwrap().request();
                let mut partials = Vec::new();
                let mut preview = |text: &str| partials.push(text.to_owned());
                let (reply, body) = tokio::time::timeout(Duration::from_secs(5), async {
                    tokio::join!(
                        complete(provider.as_ref(), request, &token, Some(&mut preview)),
                        receive(&socket)
                    )
                })
                .await
                .unwrap();
                assert_eq!(reply.unwrap(), "ok");
                assert_eq!(partials, ["ok"]);
                assert!(body.contains("RING_SELECTION") && body.contains("RING_QUESTION"));
                assert_eq!(body.contains("RING_PREVIOUS"), case != "omit");
            } else {
                assert_eq!(builds, 0);
                assert!(!matches!(outcome, Ok(Some(_))));
            }
        }
    }

    #[tokio::test]
    async fn smart_typed_composer_review_and_loopback_are_scoped_and_copy_only() {
        let _lock = LOOPBACK.lock().await;
        let socket = loopback().await;
        let mut cfg = fixture_config(&socket);
        cfg.share_context = true;
        for id in ["@ask", "@write"] {
            for case in ["cancel", "deny", "send"] {
                let token = CancellationToken::new();
                let text = compose_text(id, Some("RING_IGNORED".into()), true, &token, |event| {
                    let Ev::Compose(tx, pane) = event else {
                        panic!("expected composer")
                    };
                    assert_eq!(pane.write, id == "@write");
                    if case == "cancel" {
                        token.cancel();
                        return;
                    }
                    tx.send(pane.submit("RING_TYPED", false).unwrap()).unwrap();
                })
                .await;
                if case == "cancel" {
                    assert!(text.is_none());
                    continue;
                }
                let source = Source::Manual;
                let base =
                    build_request(id, &text.unwrap(), "en", &[], &Default::default()).unwrap();
                let data = Prepared::action(Route::resolve(&cfg, Some(id)), &base, source, None);
                assert!(!transform_source(id, source, true));
                let mut pending = Pending::new(data, token.clone());
                pending.invocation = Some(7);
                let next = cfg.clone();
                let mut builds = 0;
                let provider = pending
                    .authorize_with(
                        &mut cfg,
                        true,
                        None,
                        |event| {
                            if let Ev::ShowPopup(Popup::Review { handle, payload }, _) = event {
                                assert_eq!(payload["input"], "RING_TYPED");
                                for key in ["selection", "app", "title", "previous"] {
                                    assert!(payload[key].is_null());
                                }
                                assert!(payload["files"].as_array().unwrap().is_empty());
                                handle.answer.send((case == "send").then(Vec::new)).unwrap();
                            }
                        },
                        || next.clone(),
                        |cfg, r| {
                            builds += 1;
                            provider_for(cfg, r.provider, &r.model, |_| None)
                        },
                    )
                    .await
                    .unwrap();
                assert_eq!(builds, usize::from(case == "send"));
                if case == "deny" {
                    assert!(provider.is_none());
                    continue;
                }
                let provider = provider.unwrap();
                let req = pending.active().unwrap().request();
                let (reply, body) = tokio::time::timeout(Duration::from_secs(5), async {
                    tokio::join!(provider.complete(req, &token, None), receive(&socket))
                })
                .await
                .unwrap();
                assert_eq!(reply.unwrap(), "ok");
                assert_eq!(body.matches("RING_TYPED").count(), 1);
                assert!(!body.contains("RING_IGNORED"));
            }
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(50), socket.accept())
                .await
                .is_err()
        );
    }

    fn fixture_config(listener: &tokio::net::TcpListener) -> Settings {
        let addr = listener.local_addr().unwrap();
        Settings {
            custom_url: format!("http://{addr}/v1"),
            ..custom(addr.port())
        }
    }

    #[tokio::test]
    async fn ov06_translate_for_speech_blocks_unapproved_destination_with_zero_outbound_requests() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

        let _fixture = LOOPBACK.lock().await;
        let tmp = crate::store::recoverable::Temp::new();
        let listener = loopback().await;
        let cfg = Settings {
            tts_provider: orbit_core::settings::TtsProvider::System,
            ..fixture_config(&listener)
        };
        let host = destination(ProviderId::Custom, &cfg.custom_url).host;
        tmp.0.save_settings(&cfg).unwrap();
        let confirm = Mutex::default();
        let ctl = CancellationToken::new();

        // 1. Unapproved destination declined: zero outbound connections and no live Gemini spawn.
        let (asked_tx, asked_rx) = tokio::sync::oneshot::channel();
        let declined = tokio::select! {
            res = run_translate_for_speech(
                &tmp.0,
                &confirm,
                &ctl,
                "synthetic text",
                &cfg,
                |id, action, _, to| {
                    assert_eq!(action, "translate");
                    assert!(to.contains(&host));
                    let _ = asked_tx.send(id);
                    let mut state = confirm.lock().unwrap();
                    if let Some(pending) = state.take(id) {
                        let _ = pending.sender.send(false);
                    }
                },
                || panic!("must not start live TTS before destination consent"),
            ) => res,
            _ = listener.accept() => panic!("unapproved translate destination was contacted"),
        };
        assert!(asked_rx.await.is_ok());
        assert_eq!(declined.unwrap().1, Err("Cancelled.".into()));

        // 2. Approved destination: request reaches loopback server and returns translated text.
        tmp.0.approve_destination(&host);
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                let n = reader.read_line(&mut line).await.unwrap();
                if n == 0 || line == "\r\n" || line == "\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut req_body = vec![0u8; content_len];
            if content_len > 0 {
                reader.read_exact(&mut req_body).await.unwrap();
            }
            let streaming = serde_json::from_slice::<Value>(&req_body)
                .ok()
                .is_some_and(|v| v["stream"] == true);
            let (mime, body) = if streaming {
                (
                    "text/event-stream",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Bonjour\"}}]}\n\ndata: [DONE]\n\n",
                )
            } else {
                (
                    "application/json",
                    r#"{"choices":[{"message":{"content":"Bonjour"}}]}"#,
                )
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
            reader.get_mut().shutdown().await.unwrap();
            let _ = tokio::time::timeout(Duration::from_secs(2), reader.read(&mut [0])).await;
        });
        let approved = tokio::time::timeout(
            Duration::from_secs(5),
            run_translate_for_speech(
                &tmp.0,
                &confirm,
                &ctl,
                "Hello",
                &cfg,
                |_, _, _, _| panic!("already approved destination must not re-prompt"),
                || None,
            ),
        )
        .await
        .expect("approved translate request timed out")
        .unwrap();
        assert_eq!(approved.1, Ok("Bonjour".into()));
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("loopback server timed out")
            .unwrap();
    }

    #[tokio::test]
    async fn pc06_review_matrix_matches_http_and_leaves_store_clean() {
        use orbit_core::privacy::{Flow, PreviewMode};
        let _fixture = LOOPBACK.lock().await;
        let tmp = crate::store::recoverable::Temp::new();
        let store = &tmp.0;
        let a = loopback().await;
        let b = loopback().await;
        let messages=orbit_core::chat::parse_chat(&json!([
            {"role":"user","content":"PC06_PAST"},{"role":"assistant","content":"PC06_REPLY"},
            {"role":"user","content":"PC06_ASK","attachments":[{"kind":"text","name":"window.txt","mime":"text/plain","data":"PC06_WORDS"}]}
        ])).unwrap();
        let base = build_request("fix", "PC06_SELECTION", "en", &[], &Default::default()).unwrap();
        for receiver in [&a, &b] {
            for mode in [
                PreviewMode::Standard,
                PreviewMode::Accept,
                PreviewMode::Always,
            ] {
                let mut cfg = fixture_config(receiver);
                cfg.share_context = true;
                cfg.companion_see_window = true;
                cfg.request_preview = mode;
                store.save_settings(&cfg).unwrap();
                let mut cfg = store.load_settings();
                for manual in [false, true] {
                    for flow in [
                        Flow::Action(Source::Selection),
                        Flow::FollowUp(Source::Selection),
                        Flow::Chat,
                        Flow::Companion,
                    ] {
                        let ctx = WindowContext::new("PC06_APP", "PC06_TITLE");
                        let route = Route::resolve(&cfg, Some("fix"));
                        let data = match flow {
                            Flow::Action(source) => Prepared::action(route, &base, source, ctx),
                            Flow::FollowUp(source) => Prepared::follow_up(
                                route,
                                &base,
                                source,
                                ctx,
                                "PC06_RESULT",
                                "PC06_ASK",
                            )
                            .unwrap(),
                            _ => Prepared::chat(&cfg, &messages, ctx, flow == Flow::Companion),
                        };
                        let expected = review_payload(&data);
                        let reviewing = needs_review(data.route(), manual);
                        assert_eq!(reviewing, manual || mode == PreviewMode::Always);
                        let token = CancellationToken::new();
                        let mut pending = Pending::new(data, token.clone());
                        let mut reviews = 0;
                        let provider = pending
                            .authorize_with(
                                &mut cfg,
                                reviewing,
                                Some("PC06_APP"),
                                |ev| {
                                    if let Ev::ShowPopup(Popup::Review { handle, payload }, _) = ev
                                    {
                                        reviews += 1;
                                        assert_eq!(payload, expected);
                                        let decision = handle
                                            .decide(&json!([handle.id, true, ["title"]]))
                                            .unwrap();
                                        handle.answer.send(decision).unwrap();
                                    }
                                },
                                || store.load_settings(),
                                |cfg, r| provider_for(cfg, r.provider, &r.model, |_| None),
                            )
                            .await
                            .unwrap()
                            .unwrap();
                        assert_eq!(reviews, usize::from(reviewing));
                        let ready = pending.active().unwrap();
                        let (reply, body) = tokio::time::timeout(Duration::from_secs(5), async {
                            tokio::join!(
                                provider.complete(ready.request(), &token, None),
                                receive(receiver)
                            )
                        })
                        .await
                        .unwrap();
                        assert_eq!(reply.unwrap(), "ok");
                        let wire: Value = serde_json::from_str(&body).unwrap();
                        assert_eq!(wire["model"], expected["model"]);
                        assert_eq!(expected["port"], receiver.local_addr().unwrap().port());
                        for field in ["app", "selection", "input", "previous"] {
                            if let Some(value) = expected[field].as_str() {
                                assert!(body.contains(value));
                            }
                        }
                        assert_eq!(body.contains("PC06_TITLE"), !reviewing);
                        for turn in expected["history"].as_array().unwrap() {
                            assert!(body.contains(turn["content"].as_str().unwrap()));
                        }
                        for file in expected["files"].as_array().unwrap() {
                            assert!(body.contains(file["text"].as_str().unwrap()));
                        }
                    }
                }
            }
        }
        assert!(store.history_list().is_empty());
        assert!(store.approved_hosts().unwrap().is_empty());
        for entry in std::fs::read_dir(&store.dir).unwrap() {
            let path = entry.unwrap().path();
            assert_eq!(path.file_name().unwrap(), "settings.json");
            assert!(!std::fs::read_to_string(path).unwrap().contains("PC06_"));
        }
    }

    #[tokio::test]
    async fn pc06_reviewed_post_must_not_follow_a_redirect() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let _fixture = LOOPBACK.lock().await;
        let origin = loopback().await;
        let other = loopback().await;
        let cfg = fixture_config(&origin);
        let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
        let base = build_request(
            "fix",
            "PC06_PRIVATE_SELECTION",
            "en",
            &[],
            &Default::default(),
        )
        .unwrap();
        let draft = Prepared::action(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            None,
        );
        assert_eq!(
            review_payload(&draft)["port"],
            origin.local_addr().unwrap().port()
        );
        let token = CancellationToken::new();
        let redirect = async {
            let (mut socket, _) = origin.accept().await.unwrap();
            let mut buf = [0; 4096];
            let mut used = 0;
            while !buf[..used]
                .windows(22)
                .any(|w| w == b"PC06_PRIVATE_SELECTION")
            {
                let n = socket.read(&mut buf[used..]).await.unwrap();
                assert_ne!(n, 0);
                used += n;
            }
            let reply=format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",other.local_addr().unwrap());
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
            let _ = tokio::time::timeout(Duration::from_secs(2), socket.read(&mut [0])).await;
        };
        let (result, (), forwarded) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                provider.complete(draft.request(), &token, None),
                redirect,
                tokio::time::timeout(Duration::from_millis(500), receive(&other))
            )
        })
        .await
        .unwrap();
        assert!(
            forwarded.is_err(),
            "a second receiver received an unapproved request"
        );
        assert!(result.is_err());
    }
    #[tokio::test]
    async fn pc05_fresh_id_after_changes_and_no_stale_or_injected_decisions() {
        let mut cfg = custom(9011);
        cfg.share_context = true;
        let mut changed = cfg.clone();
        changed.custom_url.push_str("/changed");
        changed.model = "new-model".into();
        let base = build_request("fix", "keep", "en", &[], &Default::default()).unwrap();
        let data = Prepared::action(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            WindowContext::new("App", "private"),
        );
        let first = data.id();
        let mut pending = Pending::new(data, CancellationToken::new());
        let mut ids = Vec::new();
        let p = pending
            .authorize_with(
                &mut cfg,
                true,
                None,
                |ev| {
                    if let Ev::ShowPopup(Popup::Review { payload, handle }, _) = ev {
                        ids.push(handle.id);
                        for bad in [
                            json!([0, true, []]),
                            json!([handle.id,true,{"text":"injected"}]),
                            json!([handle.id, true, [1]]),
                            json!([handle.id, true, [], "extra"]),
                        ] {
                            assert!(handle.decide(&bad).is_none());
                        }
                        let omit = if handle.id == first {
                            vec!["title"]
                        } else {
                            assert!(handle.decide(&json!([first, true, []])).is_none());
                            assert!(payload["title"].is_null());
                            assert_eq!(payload["model"], "new-model");
                            vec![]
                        };
                        let decision = handle.decide(&json!([handle.id, true, omit])).unwrap();
                        handle.answer.send(decision).unwrap();
                    }
                },
                || changed.clone(),
                |cfg, r| provider_for(cfg, r.provider, &r.model, |_| None),
            )
            .await
            .unwrap();
        assert!(p.is_some());
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        assert!(!pending
            .active()
            .unwrap()
            .request()
            .prompt
            .contains("private"));
    }

    #[tokio::test]
    async fn pc05_changed_chat_destination_and_late_approval_cannot_dispatch() {
        let messages=orbit_core::chat::parse_chat(&json!([{"role":"user","content":"old"},{"role":"assistant","content":"old reply"},{"role":"user","content":"new"}])).unwrap();
        for companion in [true, false] {
            let mut cfg = custom(9011);
            for url in ["https://one.invalid/v1", "https://two.invalid/v1"] {
                let mut next = cfg.clone();
                next.custom_url = url.into();
                let mut pending = Pending::new(
                    Prepared::chat(&cfg, &messages, None, companion),
                    CancellationToken::new(),
                );
                let result = pending
                    .authorize_with(
                        &mut cfg,
                        true,
                        None,
                        |ev| {
                            if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = ev {
                                handle
                                    .answer
                                    .send(Some(vec!["history:0".into(), "history:1".into()]))
                                    .unwrap();
                            }
                        },
                        || next.clone(),
                        |cfg, r| provider_for(cfg, r.provider, &r.model, |_| None),
                    )
                    .await;
                assert_eq!(result.err().unwrap().message, CHANGED);
                cfg = next;
            }
            let token = CancellationToken::new();
            let mut late = None;
            let mut pending = Pending::new(
                Prepared::chat(&cfg, &messages, None, companion),
                token.clone(),
            );
            let result = pending
                .authorize_with(
                    &mut cfg,
                    true,
                    None,
                    |ev| {
                        if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = ev {
                            late = Some(handle);
                            token.cancel();
                        }
                    },
                    || panic!("cancelled"),
                    |_, _| panic!("cancelled"),
                )
                .await
                .unwrap();
            assert!(result.is_none());
            let old = late.unwrap();
            assert!(old.decide(&json!([old.id, true, []])).is_none());
            assert!(old.answer.send(Some(vec![])).is_err());
        }
    }
    #[tokio::test]
    async fn pc05_only_approved_content_reaches_both_receivers() {
        let _fixture = LOOPBACK.lock().await;
        let a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let b = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        for (listener, companion) in [(&a, false), (&b, true)] {
            let mut cfg = custom(listener.local_addr().unwrap().port());
            cfg.share_context = true;
            cfg.companion_see_window = true;
            let messages = serde_json::from_value::<Vec<orbit_core::chat::ChatMessage>>(json!([
                {"role":"user","content":"HIDDEN_HISTORY"},
                {"role":"assistant","content":"VISIBLE_REPLY"},
                {"role":"user","content":"QUESTION","attachments":[
                    {"kind":"image","name":"window.png","mime":"image/png","data":"QUJD"},
                    {"kind":"text","name":"window.txt","mime":"text/plain","data":"SECRET_WORDS"},
                    {"kind":"text","name":"private.txt","mime":"text/plain","data":"PRIVATE_FILE"}]}
            ]))
            .unwrap();
            let draft = Prepared::chat(
                &cfg,
                &messages,
                WindowContext::new("SECRET_APP", "KEEP_TITLE"),
                companion,
            );
            let before = cfg.clone();
            for bad in [
                "input",
                "selection",
                "file:3",
                "history:2",
                "history:-1",
                "injected",
            ] {
                assert!(draft
                    .restricted(&cfg, &[bad.into()], Some("SECRET_APP"))
                    .is_none());
            }
            let first = draft.id();
            let token = CancellationToken::new();
            let mut pending = Pending::new(draft, token.clone());
            let provider = pending
                .authorize_with(
                    &mut cfg,
                    true,
                    Some("SECRET_APP"),
                    |event| {
                        if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = event {
                            let answer = handle
                                .decide(&json!([
                                    first,
                                    true,
                                    ["app", "history:0", "file:0", "file:1", "file:2"]
                                ]))
                                .unwrap();
                            handle.answer.send(answer).unwrap();
                        }
                    },
                    || before.clone(),
                    |cfg, r| provider_for(cfg, r.provider, &r.model, |_| None),
                )
                .await
                .unwrap()
                .unwrap();
            let filtered = pending.active().unwrap();
            assert_ne!(first, filtered.id());
            assert_eq!(cfg, before);
            let mut partial = |_: &str| {};
            let (reply, body) = tokio::time::timeout(Duration::from_secs(8), async {
                tokio::join!(
                    complete(
                        provider.as_ref(),
                        filtered.request(),
                        &token,
                        Some(&mut partial)
                    ),
                    async {
                        let failed = receive_status(listener, 503).await;
                        let retried = receive(listener).await;
                        // A failed stream can also fall back to a non-streaming call.
                        let content = |body: &str| {
                            let mut value: Value = serde_json::from_str(body).unwrap();
                            value.as_object_mut().unwrap().remove("stream");
                            value
                        };
                        assert_eq!(
                            content(&failed),
                            content(&retried),
                            "retry changed the approved payload"
                        );
                        retried
                    }
                )
            })
            .await
            .unwrap();
            assert_eq!(reply.unwrap(), "ok");
            for hidden in [
                "SECRET_APP",
                "HIDDEN_HISTORY",
                "window.png",
                "window.txt",
                "private.txt",
                "QUJD",
                "SECRET_WORDS",
                "PRIVATE_FILE",
            ] {
                assert!(!body.contains(hidden), "{hidden}");
            }
            for visible in ["KEEP_TITLE", "QUESTION", "VISIBLE_REPLY"] {
                assert!(body.contains(visible), "{visible}");
            }
        }
    }

    #[test]
    fn pc05_refresh_detects_path_permission_and_conversation_changes() {
        let mut cfg = custom(9011);
        cfg.share_context = true;
        let base = build_request("fix", "REQUIRED", "en", &[], &Default::default()).unwrap();
        let draft = Prepared::follow_up(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            WindowContext::new("APP_NAME", "HIDDEN_TITLE"),
            "OLD_RESULT",
            "QUESTION",
        )
        .unwrap();
        let mut next = cfg.clone();
        next.custom_url.push_str("/other");
        assert!(review_changed(&draft, &cfg, &next));
        let approved = draft
            .restricted(&next, &["title".into(), "previous".into()], None)
            .unwrap();
        let prompt = &approved.request().prompt;
        assert!(
            prompt.contains("APP_NAME")
                && prompt.contains("REQUIRED")
                && prompt.contains("QUESTION")
        );
        assert!(!prompt.contains("HIDDEN_TITLE") && !prompt.contains("OLD_RESULT"));
        next.share_context = false;
        let fresh = approved.restricted(&next, &[], None).unwrap();
        assert!(fresh.preview().optional.app.is_none());
        assert!(!fresh.request().prompt.contains("<context>"));
        for url in ["https://first.invalid/api", "https://second.invalid/api"] {
            let mut origin = Some(chat_info(&cfg)["route"].as_str().unwrap().to_owned());
            next.custom_url = url.into();
            let info = chat_info(&next);
            assert_eq!(accept_chat(&mut origin, 3, &info, &info), Err(NEW_CHAT));
            cfg = next.clone();
        }
    }
    #[tokio::test]
    async fn pc04_review_is_local_one_shot_and_cancellable() {
        let _fixture = LOOPBACK.lock().await;
        use orbit_core::privacy::PreviewMode;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = custom(listener.local_addr().unwrap().port());
        let messages = serde_json::from_value::<Vec<orbit_core::chat::ChatMessage>>(json!([
            {"role":"user","content":"earlier"},{"role":"assistant","content":"answer"},
            {"role":"user","content":"now","attachments":[{"kind":"text","name":"window.txt","mime":"text/plain","data":"private words"}]}
        ])).unwrap();
        cfg.request_preview = PreviewMode::Accept;
        let local = Prepared::chat(&cfg, &messages, None, true);
        assert!(!needs_review(local.route(), false));
        assert!(needs_review(local.route(), true));
        cfg.request_preview = PreviewMode::Always;
        let data = Prepared::chat(&cfg, &messages, None, true);
        let cancel = CancellationToken::new();
        assert!(needs_review(data.route(), false));
        assert!(wait_review(&data, &cancel, |view, tx| {
            assert_eq!(view["input"], "now");
            assert_eq!(view["history"].as_array().unwrap().len(), 2);
            assert_eq!(view["files"][0]["text"], "private words");
            assert_eq!(view["files"][0]["kind"], "Accessibility text");
            assert_eq!(view["local"], true);
            tx.send(None).unwrap();
        })
        .await
        .is_none());
        assert!(wait_review(&data, &cancel, |_, tx| {
            cancel.cancel();
            tx.send(Some(vec![])).unwrap();
        })
        .await
        .is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(40), listener.accept())
                .await
                .is_err()
        );
        let token = CancellationToken::new();
        assert!(
            wait_review(&data, &token, |_, tx| tx.send(Some(vec![])).unwrap())
                .await
                .is_some()
        );
        let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
        let mut partial = |_: &str| {};
        let (reply, body) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(
                complete(
                    provider.as_ref(),
                    data.request(),
                    &token,
                    Some(&mut partial)
                ),
                receive(&listener)
            )
        })
        .await
        .unwrap();
        assert_eq!(reply.unwrap(), "ok");
        assert!(body.contains("private words") && body.contains("earlier") && body.contains("now"));
    }

    #[test]
    fn pc04_review_projects_only_prepared_fields() {
        let mut cfg = custom(9011);
        cfg.custom_url = "https://user:SECRET@example.org/SECRET?key=SECRET".into();
        cfg.request_preview = orbit_core::privacy::PreviewMode::Always;
        cfg.share_context = true;
        let base = build_request("fix", "selected", "en", &[], &Default::default()).unwrap();
        let data = Prepared::follow_up(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            WindowContext::new("Editor", "Title"),
            "prior",
            "question",
        )
        .unwrap();
        let v = review_payload(&data);
        assert!(needs_review(data.route(), false));
        assert!(!v.to_string().contains("SECRET"));
        assert_eq!(v["host"], "example.org");
        assert_eq!(v["port"], 443);
        assert_eq!(v["selection"], "selected");
        assert_eq!(v["input"], "question");
        assert_eq!(v["previous"], "prior");
        assert_eq!(v["app"], "Editor");
        assert_eq!(v["title"], "Title");
        let own = cfg.builtin_overrides.entry("fix".into()).or_default();
        own.provider = Some("openai".into());
        own.model = Some("override".into());
        let action = Prepared::action(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            None,
        );
        let v = review_payload(&action);
        assert_eq!(v["model"], "override");
        assert_eq!(v["host"], "api.openai.com");
        assert_eq!(v["selection"], "selected");
    }
    #[test]
    fn pc02_revocation_invalidates_only_matching_confirmations() {
        let mut confirmations = Confirmations::default();
        let (old, mut first) = confirmations.ask("a.invalid");
        assert!(!confirmations.invalidate(Some("b.invalid")));
        assert!(confirmations.invalidate(Some("a.invalid")));
        assert!(!first.try_recv().unwrap());
        let (new, mut second) = confirmations.ask("a.invalid");
        assert!(confirmations.take(old).is_none());
        assert!(confirmations.take(new).unwrap().sender.send(true).is_ok());
        assert!(second.try_recv().unwrap());
        let (_, mut third) = confirmations.ask("c.invalid");
        assert!(confirmations.invalidate(None));
        assert!(!third.try_recv().unwrap());
    }
    use orbit_core::privacy::FileKind;
    #[tokio::test]
    async fn pc03_excluded_app_drops_cached_metadata_and_files_but_keeps_explicit_input() {
        let _fixture = LOOPBACK.lock().await;
        let listener = loopback().await;
        let mut cfg = fixture_config(&listener);
        cfg.share_context = true;
        cfg.companion_see_window = true;
        let ctx = WindowContext::new("PRIVATE_APP", "PRIVATE_TITLE");
        cfg.excluded_apps = vec!["private_app".into()];
        let base =
            build_request("fix", "EXPLICIT_SELECTION", "en", &[], &Default::default()).unwrap();
        let prepared = Prepared::action(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            ctx.clone(),
        );
        assert_eq!(prepared.request().prompt, base.prompt);
        let mut draft = ChatDraft {
            messages: serde_json::from_value(
                json!([{"role":"user","content":"TYPED_QUESTION","attachments":[
                {"kind":"image","name":"window.png","mime":"image/png","data":"QUJD"},
                {"kind":"text","name":"window.txt","mime":"text/plain","data":"PRIVATE_WORDS"}]}]),
            )
            .unwrap(),
            context: ctx.clone(),
            window_program: Some("PRIVATE_APP".into()),
            window_permission: None,
            selection: orbit_core::chat_route::ChatSelection::FollowSettings,
            transfer: None,
        };
        let chat = draft.prepare(&cfg, ChatTo::Window).unwrap();
        assert!(chat.preview().optional.app.is_none());
        assert_eq!(chat.preview().optional.files.len(), 2);
        draft.context = ctx;
        let prepared = draft.prepare(&cfg, ChatTo::Companion).unwrap();
        assert!(prepared.preview().optional.files.is_empty());
        let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
        let token = CancellationToken::new();
        let mut partial = |_: &str| {};
        let (reply, body) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(
                complete(
                    provider.as_ref(),
                    prepared.request(),
                    &token,
                    Some(&mut partial)
                ),
                receive(&listener)
            )
        })
        .await
        .unwrap();
        assert_eq!(reply.unwrap(), "ok");
        assert!(body.contains("TYPED_QUESTION"));
        for private in [
            "PRIVATE_APP",
            "PRIVATE_TITLE",
            "PRIVATE_WORDS",
            "QUJD",
            "window.png",
            "window.txt",
        ] {
            assert!(!body.contains(private));
        }
    }

    #[tokio::test]
    async fn voice_chat_sends_only_session_text_even_with_window_sharing_enabled() {
        let _fixture = LOOPBACK.lock().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = custom(listener.local_addr().unwrap().port());
        cfg.share_context = true;
        cfg.companion_see_window = true;
        let mut draft = ChatDraft {
            messages: serde_json::from_value(json!([
                {"role":"user","content":"FIRST_SPOKEN"},
                {"role":"assistant","content":"FIRST_REPLY"},
                {"role":"user","content":"SECOND_SPOKEN","attachments":[
                    {"kind":"text","name":"window.txt","mime":"text/plain","data":"PRIVATE_WORDS"}]}
            ]))
            .unwrap(),
            context: WindowContext::new("PRIVATE_APP", "PRIVATE_TITLE"),
            window_program: Some("PRIVATE_APP".into()),
            window_permission: None,
            selection: orbit_core::chat_route::ChatSelection::FollowSettings,
            transfer: None,
        };
        let prepared = draft.prepare(&cfg, ChatTo::Voice).unwrap();
        assert!(prepared.route().destination.local);
        assert!(!prepared
            .request()
            .system
            .contains(orbit_core::companion::TYPE_HINT));
        let reviewed = prepared
            .restricted(&cfg, &["history:0".to_owned()], None)
            .unwrap();
        assert!(!reviewed
            .request()
            .system
            .contains(orbit_core::companion::TYPE_HINT));
        assert!(prepared.preview().optional.app.is_none());
        assert!(prepared.preview().optional.files.is_empty());
        let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
        let token = CancellationToken::new();
        let (reply, body) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(
                complete(provider.as_ref(), prepared.request(), &token, None),
                receive(&listener)
            )
        })
        .await
        .unwrap();
        assert_eq!(reply.unwrap(), "ok");
        for word in ["FIRST_SPOKEN", "FIRST_REPLY", "SECOND_SPOKEN"] {
            assert!(body.contains(word));
        }
        for word in [
            "PRIVATE_APP",
            "PRIVATE_TITLE",
            "window.txt",
            "PRIVATE_WORDS",
        ] {
            assert!(!body.contains(word));
        }
        assert_eq!(ChatTo::Voice.channel("done"), "vc-done");
    }

    #[test]
    fn pc01_routes_hide_transport_secrets_and_resolve_overrides() {
        let mut cfg = custom(9011);
        for (url, host, port, local) in [
            ("http://127.0.0.1:9011/v1", "127.0.0.1:9011", 9011, true),
            ("http://[::1]/v1", "[::1]", 80, true),
            ("http://192.168.1.9:8080", "192.168.1.9:8080", 8080, false),
            (
                "https://user:SECRET@example.org/SECRET?key=SECRET",
                "example.org",
                443,
                false,
            ),
        ] {
            cfg.custom_url = url.into();
            let route = Route::resolve(&cfg, None);
            assert_eq!(route.destination.host, host);
            assert_eq!(route.destination.local, local);
            assert_eq!(route.port, Some(port));
            assert_eq!(route.model, "sample");
            assert!(!chat_info(&cfg).to_string().contains("SECRET"));
        }
        let own = cfg.builtin_overrides.entry("fix".into()).or_default();
        own.provider = Some("openai".into());
        let route = Route::resolve(&cfg, Some("fix"));
        assert_eq!(route.provider, ProviderId::Openai);
        assert_eq!(route.model, default_model(ProviderId::Openai));
        assert_eq!(route.destination.host, "api.openai.com");
        cfg.builtin_overrides.get_mut("fix").unwrap().model = Some("override".into());
        assert_eq!(Route::resolve(&cfg, Some("fix")).model, "override");
    }

    #[test]
    fn pc01_action_and_follow_up_track_exact_inputs() {
        let mut cfg = custom(9011);
        cfg.share_context = true;
        let base = build_request("fix", "selection", "en", &[], &Default::default()).unwrap();
        let context = WindowContext::new("Editor", "Draft\nTitle");
        let action = Prepared::action(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            context.clone(),
        );
        let view = action.preview();
        assert_eq!(view.required.selection, Some("selection"));
        assert_eq!(view.required.input, None);
        assert_eq!(view.optional.app, Some("Editor"));
        assert_eq!(view.optional.title, Some("Draft Title"));
        assert!(action.request().prompt.contains("Draft Title"));
        let manual = Prepared::action(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Manual,
            None,
        );
        assert_eq!(manual.preview().required.input, Some("selection"));
        assert_eq!(manual.preview().required.selection, None);
        cfg.share_context = false;
        let follow = Prepared::follow_up(
            Route::resolve(&cfg, Some("fix")),
            &base,
            Source::Selection,
            context,
            &"x".repeat(9000),
            &format!("  {}  ", "q".repeat(1100)),
        )
        .unwrap();
        let view = follow.preview();
        assert_eq!(view.required.input.unwrap().len(), 1000);
        assert_eq!(view.required.selection, Some("selection"));
        assert_eq!(view.optional.previous_result.unwrap().len(), 8000);
        assert!(view.optional.title.is_none());
        assert!(!follow.request().prompt.contains("Draft Title"));
        assert!(follow
            .request()
            .prompt
            .contains(view.required.input.unwrap()));
    }

    #[test]
    fn pc01_companion_only_marks_native_window_files() {
        let cfg = custom(9011);
        let messages = serde_json::from_value::<Vec<orbit_core::chat::ChatMessage>>(json!([
            {"role":"user","content":"what?", "attachments":[
                {"kind":"image","name":"window.png","mime":"image/png","data":"iVBORw=="},
                {"kind":"text","name":"window.txt","mime":"text/plain","data":"é"}
            ]}
        ]))
        .unwrap();
        for to in [ChatTo::Window, ChatTo::Companion] {
            let prepared = chat_request(&cfg, &messages, None, to);
            let view = prepared.preview();
            let files = &view.optional.files;
            assert_eq!(files.len(), 2);
            assert_eq!((files[0].bytes, files[1].bytes), (4, 2));
            assert_eq!(files[0].mime, "image/png");
            assert_eq!(files[1].name, "window.txt");
            assert_eq!(
                files[0].kind == FileKind::WindowImage,
                to == ChatTo::Companion
            );
            assert_eq!(
                files[1].kind == FileKind::Accessibility,
                to == ChatTo::Companion
            );
            assert!(view.optional.history.is_empty());
            assert!(view.optional.app.is_none());
        }
    }

    #[tokio::test]
    async fn pc01_preview_is_local_and_cancellable_before_loopback_send() {
        let _fixture = LOOPBACK.lock().await;
        use tokio::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = custom(listener.local_addr().unwrap().port());
        let draft = serde_json::from_value::<Vec<orbit_core::chat::ChatMessage>>(json!([
            {"role":"user","content":"earlier","attachments":[
                {"kind":"image","name":"old.png","mime":"image/png","data":"T0xE"}]},
            {"role":"assistant","content":"reply"},
            {"role":"user","content":"draft","attachments":[
                {"kind":"image","name":"screen.png","mime":"image/png","data":"iVBORw=="}]}
        ]))
        .unwrap();
        let prepare = |token| Pending::new(chat_request(&cfg, &draft, None, ChatTo::Window), token);
        let token = CancellationToken::new();
        let mut first = prepare(token.clone());
        let first_id = first.active().unwrap().id();
        token.cancel();
        assert!(first.active().is_none());
        assert_eq!(draft[2].content, "draft");
        let token = CancellationToken::new();
        let mut next = prepare(token.clone());
        let ready = next.active().unwrap();
        assert_ne!(first_id, ready.id());
        let view = ready.preview();
        assert_eq!(view.required.input, Some("draft"));
        assert_eq!(view.optional.history.len(), 2);
        assert!(view.optional.history[0].content.contains("old.png"));
        assert_eq!(view.optional.files.len(), 1);
        assert_eq!(view.optional.files[0].kind, FileKind::ScreenImage);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
        let provider =
            provider_for(&cfg, view.route.provider, &view.route.model, |_| None).unwrap();
        let mut partial = |_: &str| {};
        let (answer, body) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(
                complete(
                    provider.as_ref(),
                    ready.request(),
                    &token,
                    Some(&mut partial)
                ),
                receive(&listener)
            )
        })
        .await
        .unwrap();
        assert_eq!(answer.unwrap(), "ok");
        for marker in ["draft", "earlier", "reply", "iVBORw==", "sample"] {
            assert!(body.contains(marker));
        }
        assert!(!body.contains("T0xE"));
    }
    fn custom(port: u16) -> Settings {
        Settings {
            provider: ProviderId::Custom,
            custom_url: format!("http://127.0.0.1:{port}/v1"),
            model: "sample".into(),
            ..Settings::default()
        }
    }
    #[test]
    fn speech_rejects_a_custom_key_after_an_endpoint_edit() {
        let tmp = crate::store::recoverable::Temp::new();
        let original = custom(9011);
        tmp.0.save_settings(&original).unwrap();
        let changed = Settings {
            custom_url: "http://127.0.0.1:9011/new".into(),
            ..original.clone()
        };
        let provider = speech_provider_for(&tmp.0, &original, ProviderId::Custom, "sample", |_| {
            tmp.0.save_settings(&changed).unwrap();
            Some("synthetic".into())
        });
        assert!(provider.is_err());
        assert!(
            speech_provider_for(&tmp.0, &changed, ProviderId::Custom, "sample", |_| None).is_ok()
        );
    }

    #[test]
    fn two_custom_destinations_are_distinguishable() {
        let a = chat_info(&custom(9011));
        let b = chat_info(&custom(9012));
        assert_ne!(a, b);
        assert_eq!(b["host"], "127.0.0.1:9012");
    }
    #[test]
    fn history_is_bound_to_the_provider_and_endpoint_but_not_the_model() {
        let mut cfg = custom(9011);
        let a = chat_info(&cfg);
        let mut origin = None;
        assert_eq!(accept_chat(&mut origin, 3, &a, &a), Err(NEW_CHAT));
        accept_chat(&mut origin, 1, &a, &a).unwrap();
        cfg.model = "another".into();
        let b = chat_info(&cfg);
        assert_eq!(accept_chat(&mut origin, 3, &a, &b), Err(CHANGED));
        accept_chat(&mut origin, 3, &b, &b).unwrap();
        cfg.custom_url.push_str("/other");
        let path = chat_info(&cfg);
        assert_eq!(accept_chat(&mut origin, 3, &path, &path), Err(NEW_CHAT));
        cfg.provider = ProviderId::Gemini;
        let other = chat_info(&cfg);
        assert_eq!(accept_chat(&mut origin, 3, &other, &other), Err(NEW_CHAT));
        accept_chat(&mut origin, 3, &a, &a).unwrap();
    }

    // Real HTTP through the compatible adapter. No Store, system credentials or live providers.
    async fn receive(listener: &tokio::net::TcpListener) -> String {
        receive_status(listener, 200).await
    }
    async fn receive_status(listener: &tokio::net::TcpListener, status: u16) -> String {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let (socket, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(socket);
        let mut len = None;
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = Some(n.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; len.unwrap()];
        reader.read_exact(&mut body).await.unwrap();
        let streaming = serde_json::from_slice::<Value>(&body).unwrap()["stream"] == true;
        let (mime, response) = match (status, streaming) {
            (503, _) => ("application/json", "{}"),
            (_, true) => (
                "text/event-stream",
                "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n",
            ),
            (_, false) => (
                "application/json",
                r#"{"choices":[{"message":{"content":"ok"}}]}"#,
            ),
        };
        let http=format!("HTTP/1.1 {status} OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len());
        reader.get_mut().write_all(http.as_bytes()).await.unwrap();
        reader.get_mut().shutdown().await.unwrap();
        // Wait for the peer to consume the response before closing on Windows.
        let _ = tokio::time::timeout(Duration::from_secs(2), reader.read(&mut [0])).await;
        String::from_utf8(body).unwrap()
    }

    #[tokio::test]
    async fn profile_match_is_local_and_does_not_become_request_metadata() {
        let _fixture = LOOPBACK.lock().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = orbit_core::settings::validate_settings_with_current(
            &json!({"shareContext":false,"contextProfiles":{"enabled":true,"profiles":[
                {"id":"profile_marker","name":"PRIVATE_PROFILE","applications":["PRIVATE_APP"],"actionIds":["fix"]}
            ]}}),
            &custom(listener.local_addr().unwrap().port()),
        ).unwrap();
        let profile = cfg
            .context_profiles
            .matching_profile("PRIVATE_APP")
            .unwrap();
        let mut menu = crate::RingState::default();
        menu.prepare(&cfg, Some(profile.id.clone()), None);
        assert!(!menu.apply_capture(menu.open_id, "SAMPLE_TEXT"));
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
        let action = &menu.items[0].id;
        assert_eq!(action, "fix");
        let (pid, model) = action_route(&cfg, action);
        let provider = provider_for(&cfg, pid, &model, |_| None).unwrap();
        let request = build_request(
            action,
            "SAMPLE_TEXT",
            &cfg.language,
            &cfg.custom_actions,
            &cfg.builtin_overrides,
        )
        .unwrap();
        let token = CancellationToken::new();
        let mut partial = |_: &str| {};
        let (answer, body) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(
                complete(provider.as_ref(), &request, &token, Some(&mut partial)),
                receive(&listener)
            )
        })
        .await
        .unwrap();
        assert_eq!(answer.unwrap(), "ok");
        assert!(body.contains("SAMPLE_TEXT"));
        for marker in ["PRIVATE_APP", "PRIVATE_PROFILE", "profile_marker"] {
            assert!(!body.contains(marker));
        }
    }

    #[test]
    fn cached_window_only_follows_its_original_route() {
        let cfg = Settings {
            share_context: true,
            ..Default::default()
        };
        let cached = WindowContext::new("editor", "A_PRIVATE").unwrap();
        assert!(chat_context_for(Some(&cached), Some("A"), &json!({"route":"A"}), &cfg).is_some());
        assert!(chat_context_for(Some(&cached), Some("A"), &json!({"route":"B"}), &cfg).is_none());
    }

    #[tokio::test]
    async fn switching_loopback_servers_never_forwards_old_turns_or_disabled_context() {
        let _fixture = LOOPBACK.lock().await;
        use tokio::net::TcpListener;
        let mut origin = None;
        let mut last = Value::Null;
        let addresses: &[std::net::SocketAddr] = &[
            ([0, 0, 0, 0, 0, 0, 0, 1], 0).into(),
            ([127, 0, 0, 1], 0).into(),
        ];
        let a = TcpListener::bind(addresses).await.unwrap();
        let b = TcpListener::bind(addresses).await.unwrap();
        let cached = WindowContext::new("SYNTHETIC_APP", "SYNTHETIC_TITLE");
        let mut captured = None;
        for (listener, text, share, included) in [
            (&a, "FIRST_ONLY", true, true),
            (&b, "SECOND_ONLY", true, false),
            (&b, "SECOND_ONLY", false, false),
        ] {
            let address = listener.local_addr().unwrap();
            let cfg = Settings {
                custom_url: format!("http://{address}/v1"),
                share_context: share,
                ..custom(address.port())
            };
            let shown = chat_info(&cfg);
            assert_eq!(shown["host"], address.to_string());
            let captured =
                captured.get_or_insert_with(|| shown["route"].as_str().unwrap().to_owned());
            if !last.is_null() && last["route"] != shown["route"] {
                assert_eq!(accept_chat(&mut origin, 3, &last, &shown), Err(CHANGED));
                assert_eq!(accept_chat(&mut origin, 3, &shown, &shown), Err(NEW_CHAT));
            }
            accept_chat(&mut origin, 1, &shown, &shown).unwrap();
            let messages =
                orbit_core::chat::parse_chat(&json!([{"role":"user","content":text}])).unwrap();
            let req = chat_request(
                &cfg,
                &messages,
                chat_context_for(cached.as_ref(), Some(captured), &shown, &cfg),
                ChatTo::Window,
            );
            let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
            let token = CancellationToken::new();
            let mut partial = |_: &str| {};
            let (answer, body) = tokio::time::timeout(Duration::from_secs(8), async {
                tokio::join!(
                    complete(provider.as_ref(), req.request(), &token, Some(&mut partial)),
                    receive(listener)
                )
            })
            .await
            .unwrap();
            assert_eq!(answer.unwrap(), "ok");
            assert!(body.contains(text));
            assert_eq!(body.contains("FIRST_ONLY"), included);
            assert_eq!(body.contains("SYNTHETIC_APP"), included);
            assert_eq!(body.contains("SYNTHETIC_TITLE"), included);
            last = shown;
        }
    }

    #[test]
    fn disabling_sharing_excludes_cached_context() {
        let messages =
            orbit_core::chat::parse_chat(&json!([{"role":"user","content":"hello"}])).unwrap();
        for to in [ChatTo::Window, ChatTo::Companion] {
            for enabled in [false, true] {
                let cfg = Settings {
                    share_context: enabled,
                    ..Settings::default()
                };
                let req = chat_request(
                    &cfg,
                    &messages,
                    WindowContext::new("app", "SYNTHETIC_TITLE"),
                    to,
                );
                assert_eq!(req.request().system.contains("SYNTHETIC_TITLE"), enabled);
            }
        }
    }

    #[tokio::test]
    async fn ms04_two_loopback_servers_match_header_preview_and_payload_for_streamed_and_fallback()
    {
        use orbit_core::chat_route::{ChatSelection, ConversationState};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        async fn spawn_chat_mock(
            streamed: bool,
            reply: &'static str,
        ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
            let listener = match TcpListener::bind("[::1]:0").await {
                Ok(l) => l,
                Err(_) => TcpListener::bind("127.0.0.1:0").await.unwrap(),
            };
            let addr = listener.local_addr().unwrap();
            let base = if addr.is_ipv6() {
                format!("http://[::1]:{}/v1", addr.port())
            } else {
                format!("http://127.0.0.1:{}/v1", addr.port())
            };
            let handle = tokio::spawn(async move {
                let mut bodies = Vec::new();
                let count = if streamed { 1 } else { 2 };
                for idx in 0..count {
                    let (mut sock, _) = listener.accept().await.unwrap();
                    let mut raw = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&tmp[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let headers = String::from_utf8_lossy(&raw[..pos]);
                                for line in headers.lines() {
                                    if let Some((k, v)) = line.split_once(':') {
                                        if k.eq_ignore_ascii_case("content-length") {
                                            content_len = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(end) = header_end {
                            if raw.len() >= end + content_len {
                                break;
                            }
                        }
                    }
                    bodies.push(String::from_utf8_lossy(&raw).to_string());
                    let resp = if streamed {
                        let body = format!(
                            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{reply}\"}}}}]}}\n\ndata: [DONE]\n\n"
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else if idx == 0 {
                        // First streamed call returns empty SSE -> complete() retries once non-streaming on same route.
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
                    } else {
                        let body = format!(
                            "{{\"choices\":[{{\"message\":{{\"content\":\"{reply}\"}}}}]}}"
                        );
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                    let mut drain = [0u8; 64];
                    let _ = tokio::time::timeout(Duration::from_millis(200), sock.read(&mut drain))
                        .await;
                }
                bodies
            });
            (base, handle)
        }

        // Server A: streamed response with explicit model A.
        let (url_a, reqs_a) = spawn_chat_mock(true, "alpha-ok").await;
        let cfg_a = Settings {
            provider: ProviderId::Custom,
            custom_url: url_a.clone(),
            model: "global/default".into(),
            ..Default::default()
        };
        let mut state = ConversationState::new();
        state
            .select(&cfg_a, ProviderId::Custom, "server-a/model-1")
            .unwrap();
        let header_a = chat_info_for(&cfg_a, &state);
        assert_eq!(header_a["model"], json!("server-a/model-1"));
        assert_eq!(header_a["isOverride"], json!(true));

        let messages =
            orbit_core::chat::parse_chat(&json!([{"role":"user","content":"MARKER_A"}])).unwrap();
        let mut draft_a = ChatDraft {
            messages,
            context: None,
            window_program: None,
            window_permission: None,
            selection: state.selection().clone(),
            transfer: None,
        };
        let prepared_a = draft_a.prepare(&cfg_a, ChatTo::Window).unwrap();
        let preview_a = review_payload(&prepared_a);
        assert_eq!(preview_a["model"], header_a["model"]);
        assert_eq!(preview_a["host"], header_a["host"]);

        let provider_a = provider_for(
            &cfg_a,
            prepared_a.route().provider,
            &prepared_a.route().model,
            |_| None,
        )
        .unwrap();
        let ctrl_a = CancellationToken::new();
        let mut seen_delta = String::new();
        let mut on_delta = |s: &str| seen_delta = s.to_owned();
        let out_a = complete(
            provider_a.as_ref(),
            prepared_a.request(),
            &ctrl_a,
            Some(&mut on_delta),
        )
        .await
        .unwrap();
        assert_eq!(out_a, "alpha-ok");
        assert_eq!(seen_delta, "alpha-ok");
        let captured_a = reqs_a.await.unwrap();
        assert_eq!(captured_a.len(), 1);
        assert!(captured_a[0].contains("\"model\":\"server-a/model-1\""));
        assert!(captured_a[0].contains("MARKER_A"));

        // Server B: interrupted stream retries once non-streaming on same route with same approved content.
        let (url_b, reqs_b) = spawn_chat_mock(false, "beta-fallback").await;
        let cfg_b = Settings {
            provider: ProviderId::Custom,
            custom_url: url_b,
            model: "global/default".into(),
            ..Default::default()
        };
        let selection_b = ChatSelection::Explicit {
            provider: ProviderId::Custom,
            model: "server-b/model-2".into(),
        };
        let header_b = chat_info_for_selection(&cfg_b, &selection_b);
        assert_eq!(header_b["model"], json!("server-b/model-2"));
        let messages_b =
            orbit_core::chat::parse_chat(&json!([{"role":"user","content":"MARKER_B"}])).unwrap();
        let mut draft_b = ChatDraft {
            messages: messages_b,
            context: None,
            window_program: None,
            window_permission: None,
            selection: selection_b,
            transfer: None,
        };
        let prepared_b = draft_b.prepare(&cfg_b, ChatTo::Window).unwrap();
        let provider_b = provider_for(
            &cfg_b,
            prepared_b.route().provider,
            &prepared_b.route().model,
            |_| None,
        )
        .unwrap();
        let ctrl_b = CancellationToken::new();
        let mut on_delta_b = |_: &str| {};
        let out_b = complete(
            provider_b.as_ref(),
            prepared_b.request(),
            &ctrl_b,
            Some(&mut on_delta_b),
        )
        .await
        .unwrap();
        assert_eq!(out_b, "beta-fallback");
        let captured_b = reqs_b.await.unwrap();
        assert_eq!(captured_b.len(), 2);
        assert!(captured_b[0].contains("\"model\":\"server-b/model-2\""));
        assert!(captured_b[1].contains("\"model\":\"server-b/model-2\""));
        assert!(captured_b[1].contains("MARKER_B"));
    }

    #[test]
    fn only_a_live_explicit_first_send_persists_destination_consent() {
        let tmp = crate::store::recoverable::Temp::new();
        for (remember, send, closed) in [
            (true, false, false),
            (true, true, true),
            (false, true, false),
            (true, true, false),
        ] {
            let (answer, mut rx) = tokio::sync::oneshot::channel();
            let review = ReviewHandle {
                id: 42,
                flow: orbit_core::privacy::Flow::Chat,
                host: "first.invalid".into(),
                remember,
                answer,
            };
            assert!(review.decide(&json!([41, true, []])).is_none());
            let args = if send {
                json!([42, true, []])
            } else {
                json!([42, false])
            };
            let decision = review.decide(&args).unwrap();
            if closed {
                rx.close();
            }
            review.respond(decision, &tmp.0);
            assert_eq!(
                tmp.0.destination_approved("first.invalid"),
                remember && send && !closed
            );
        }
    }

    #[tokio::test]
    async fn text_chat_only_remembers_first_remote_approval_in_standard_mode() {
        use orbit_core::privacy::PreviewMode::{Accept, Always, Standard};
        let messages =
            orbit_core::chat::parse_chat(&json!([{"role":"user","content":"hello"}])).unwrap();
        for companion in [false, true] {
            for (mode, approved, manual, expected) in [
                (Standard, false, false, Some(true)),
                (Standard, true, false, None),
                (Standard, false, true, Some(false)),
                (Always, true, false, Some(false)),
                (Accept, false, false, None),
                (Accept, false, true, Some(false)),
            ] {
                let cfg = Settings {
                    provider: ProviderId::Openai,
                    request_preview: mode,
                    ..Default::default()
                };
                let prepared = Prepared::chat(&cfg, &messages, None, companion);
                let reviewing = needs_review_prepared(&prepared, manual);
                let mut pending = Pending::new(prepared, CancellationToken::new());
                let mut observed = None;
                let result = pending
                    .authorize_checked(
                        &mut cfg.clone(),
                        reviewing,
                        None,
                        |ev| {
                            if let Ev::ShowPopup(Popup::Review { handle, payload }, _) = ev {
                                observed = Some(handle.remember);
                                assert_eq!(payload["rememberDestination"] == true, handle.remember);
                                handle.answer.send(None).unwrap();
                            }
                        },
                        || cfg.clone(),
                        |c, r| provider_for(c, r.provider, &r.model, |_| Some("test".into())),
                        |_| true,
                        |_| approved,
                    )
                    .await
                    .unwrap();
                assert_eq!(observed, expected);
                assert_eq!(result.is_some(), expected.is_none());
            }
        }
    }

    #[tokio::test]
    async fn ms04_revoked_approval_removed_key_and_endpoint_change_invalidate_without_fallback() {
        use orbit_core::chat_route::ChatSelection;
        use std::cell::Cell;

        let cfg = Settings {
            provider: ProviderId::Ollama,
            model: "qwen3.5:4b".into(),
            custom_url: "http://127.0.0.1:18080/v1".into(),
            ..Default::default()
        };
        let messages =
            orbit_core::chat::parse_chat(&json!([{"role":"user","content":"hello"}])).unwrap();

        // 1. Explicit OpenAI override loses its API key during review -> fails NoKey, never falls back to Ollama.
        let mut draft_key = ChatDraft {
            messages: messages.clone(),
            context: None,
            window_program: None,
            window_permission: None,
            selection: ChatSelection::Explicit {
                provider: ProviderId::Openai,
                model: "gpt-6-luna".into(),
            },
            transfer: None,
        };
        let mut pending = Pending::new(
            draft_key.prepare(&cfg, ChatTo::Window).unwrap(),
            CancellationToken::new(),
        );
        let mut cfg_copy = cfg.clone();
        let res = pending
            .authorize_checked(
                &mut cfg_copy,
                true,
                None,
                |ev| {
                    if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = ev {
                        let _ = handle.answer.send(Some(vec![]));
                    }
                },
                || cfg.clone(),
                |c, r| provider_for(c, r.provider, &r.model, |_| Some("sk-test".into())),
                |_| false, // Key removed before dispatch
                |_| true,
            )
            .await;
        assert_eq!(res.err().unwrap().kind, ErrorKind::NoKey);

        // 2. Host approval revoked during review -> requires a fresh review round before dispatch.
        let mut draft_rev = ChatDraft {
            messages: messages.clone(),
            context: None,
            window_program: None,
            window_permission: None,
            selection: ChatSelection::Explicit {
                provider: ProviderId::Custom,
                model: "mock/fast".into(),
            },
            transfer: None,
        };
        let mut pending_rev = Pending::new(
            draft_rev.prepare(&cfg, ChatTo::Window).unwrap(),
            CancellationToken::new(),
        );
        let mut cfg_rev = cfg.clone();
        let reviews = Cell::new(0usize);
        let approval_checks = Cell::new(0usize);
        let res_rev = pending_rev
            .authorize_checked(
                &mut cfg_rev,
                true,
                None,
                |ev| {
                    if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = ev {
                        reviews.set(reviews.get() + 1);
                        let _ = handle.answer.send(Some(vec![]));
                    }
                },
                || cfg.clone(),
                |c, r| provider_for(c, r.provider, &r.model, |_| None),
                |_| true,
                |_| {
                    let n = approval_checks.get();
                    approval_checks.set(n + 1);
                    // Approved when first review opened, revoked before dispatch, stays unapproved on fresh review.
                    n == 0
                },
            )
            .await;
        assert!(res_rev.unwrap().is_some());
        assert_eq!(reviews.get(), 2);

        // 3. Explicit Custom override loses its URL during review -> fails NoKey, never falls back to global Ollama.
        let mut draft_url = ChatDraft {
            messages,
            context: None,
            window_program: None,
            window_permission: None,
            selection: ChatSelection::Explicit {
                provider: ProviderId::Custom,
                model: "mock/fast".into(),
            },
            transfer: None,
        };
        let mut pending_url = Pending::new(
            draft_url.prepare(&cfg, ChatTo::Window).unwrap(),
            CancellationToken::new(),
        );
        let mut cfg_url = cfg.clone();
        let mut cleared = cfg.clone();
        cleared.custom_url.clear();
        let res_url = pending_url
            .authorize_checked(
                &mut cfg_url,
                true,
                None,
                |ev| {
                    if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = ev {
                        let _ = handle.answer.send(Some(vec![]));
                    }
                },
                || cleared.clone(),
                |c, r| provider_for(c, r.provider, &r.model, |_| None),
                |_| true,
                |_| true,
            )
            .await;
        assert_eq!(res_url.err().unwrap().kind, ErrorKind::NoKey);
    }

    #[test]
    fn ms04_same_destination_model_switch_keeps_history_and_new_chat_resets_to_global() {
        use orbit_core::chat_route::ConversationState;

        let cfg = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/v1".into(),
            model: "mock/default".into(),
            ..Default::default()
        };
        let mut state = ConversationState::new();
        let mut origin = None;

        let info1 = chat_info_for(&cfg, &state);
        assert!(accept_chat(&mut origin, 1, &info1, &info1).is_ok());

        // Switch model on the same endpoint -> history stays accepted.
        state
            .select(&cfg, ProviderId::Custom, "mock/second")
            .unwrap();
        let info2 = chat_info_for(&cfg, &state);
        assert_eq!(info2["model"], json!("mock/second"));
        assert_eq!(info2["route"], info1["route"]);
        assert!(accept_chat(&mut origin, 3, &info2, &info2).is_ok());

        // Switch provider -> cross-destination history remains blocked until MS-05.
        state
            .select(&cfg, ProviderId::Ollama, "qwen3.5:4b")
            .unwrap();
        let info3 = chat_info_for(&cfg, &state);
        assert_eq!(accept_chat(&mut origin, 3, &info3, &info3), Err(NEW_CHAT));

        // New chat resets to global defaults and accepts a fresh first turn.
        state.reset_new_chat();
        origin = None;
        let info4 = chat_info_for(&cfg, &state);
        assert_eq!(info4["provider"], json!("Custom"));
        assert_eq!(info4["model"], json!("mock/default"));
        assert_eq!(info4["isOverride"], json!(false));
        assert!(accept_chat(&mut origin, 1, &info4, &info4).is_ok());
    }

    #[tokio::test]
    async fn ms05_reviewed_transfer_enforces_one_time_preview_omissions_and_rejects_stale_replay() {
        use orbit_core::chat_route::ChatSelection;
        use orbit_core::privacy::{PreviewMode, TransferInfo};
        use std::cell::Cell;

        let cfg = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/v1".into(),
            model: "mock/target".into(),
            request_preview: PreviewMode::Standard,
            ..Default::default()
        };
        let messages = orbit_core::chat::parse_chat(&json!([
            {"role":"user","content":"OLD_SECRET_A"},
            {"role":"assistant","content":"OLD_REPLY_A"},
            {"role":"user","content":"NEW_QUESTION_B"}
        ]))
        .unwrap();
        let transfer = TransferInfo {
            from_provider: ProviderId::Ollama,
            from_host: "127.0.0.1:11434".into(),
            from_port: Some(11434),
            from_local: true,
            local_to_remote: true,
            include_prior: true,
        };
        let mut draft = ChatDraft {
            messages,
            context: None,
            window_program: None,
            window_permission: None,
            selection: ChatSelection::Explicit {
                provider: ProviderId::Custom,
                model: "mock/target".into(),
            },
            transfer: Some(transfer),
        };
        let prepared = draft.prepare(&cfg, ChatTo::Window).unwrap();
        // Mandatory review even in Standard mode and even when host is already approved.
        assert!(needs_review_prepared(&prepared, false));
        let payload = review_payload(&prepared);
        assert_eq!(payload["transfer"]["fromProvider"], json!("Ollama (local)"));
        assert_eq!(payload["transfer"]["localToRemote"], json!(true));

        let mut pending = Pending::new(prepared, CancellationToken::new());
        let mut cfg_copy = cfg.clone();
        let seen_review = Cell::new(false);
        let provider = pending
            .authorize_checked(
                &mut cfg_copy,
                true,
                None,
                |ev| {
                    if let Ev::ShowPopup(Popup::Review { handle, .. }, _) = ev {
                        seen_review.set(true);
                        // Reject replayed/wrong ID and injected keys, then omit history:0.
                        assert!(handle.decide(&json!([handle.id + 99, true, []])).is_none());
                        assert!(handle
                            .decide(&json!([handle.id, true, ["history:0"]]))
                            .is_some());
                        let _ = handle.answer.send(Some(vec!["history:0".into()]));
                    }
                },
                || cfg.clone(),
                |c, r| provider_for(c, r.provider, &r.model, |_| None),
                |_| true,
                |_| true,
            )
            .await
            .unwrap();
        assert!(seen_review.get());
        assert!(provider.is_some());
        let final_req =
            serde_json::to_string(&pending.active().unwrap().request().messages).unwrap();
        assert!(!final_req.contains("OLD_SECRET_A"));
        assert!(final_req.contains("OLD_REPLY_A"));
        assert!(final_req.contains("NEW_QUESTION_B"));
    }
    #[tokio::test]
    async fn reviewed_transfer_and_resumed_followup_keep_omissions_off_the_wire() {
        use orbit_core::{
            chat_history::{to_chat_messages, SavedConversation},
            chat_route::ConversationState,
            privacy::TransferInfo,
        };
        let _fixture = LOOPBACK.lock().await;
        let tmp = crate::store::recoverable::Temp::new();
        let a = loopback().await;
        let b = loopback().await;
        let mut cfg = fixture_config(&b);
        cfg.chat_history = true;
        let turns=orbit_core::chat::parse_chat(&json!([
            {"role":"user","content":"A_PRIVATE"},
            {"role":"assistant","content":"A_ANSWER"},
            {"role":"user","content":"B_CURRENT","attachments":[{"kind":"text","name":"A_FILE.txt","mime":"text/plain","data":"A_BYTES"}]}
        ])).unwrap();
        let mut saves = crate::chat_saves::ChatSaves::fresh(false);
        saves.id = Some("source".into());
        saves.begin(1, &cfg, &ConversationState::new(), true);
        let from = Route::resolve(&fixture_config(&a), None);
        let prepared = Prepared::chat_transfer(
            &cfg,
            None,
            &turns,
            None,
            TransferInfo {
                from_provider: from.provider,
                from_host: from.destination.host,
                from_port: from.port,
                from_local: true,
                local_to_remote: false,
                include_prior: true,
            },
        )
        .unwrap();
        let reviewed = prepared
            .restricted(
                &cfg,
                &["history:0".into(), "history:1".into(), "file:0".into()],
                None,
            )
            .unwrap();
        let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
        let token = CancellationToken::new();
        let mut ready = reviewed;
        for step in 0..2 {
            let (result, wire) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(
                    provider.complete(ready.request(), &token, None),
                    receive(&b)
                )
            })
            .await
            .unwrap();
            let text = result.unwrap();
            assert!(
                wire.contains("B_CURRENT")
                    && !wire.contains("A_PRIVATE")
                    && !wire.contains("A_ANSWER")
                    && !wire.contains("A_FILE")
                    && !wire.contains("A_BYTES")
            );
            if step == 1 {
                assert!(wire.contains("B_FOLLOWUP"));
                break;
            }
            let Ev::ChatCompleted(id, reply, question, true) =
                chat_completed(1, text, &turns, &ready)
            else {
                panic!("missing reviewed completion")
            };
            let (pending, messages) = saves.complete(id, question, &reply).unwrap();
            assert!(pending.id.is_none());
            tmp.0
                .chat_history_upsert(
                    SavedConversation {
                        id: "target".into(),
                        title: "target".into(),
                        created_at: 1,
                        updated_at: 1,
                        pinned: false,
                        origin: pending.origin,
                        messages,
                    },
                    0,
                )
                .unwrap();
            let saved = tmp.0.chat_history_get("target", 0).unwrap().unwrap();
            let mut resumed = to_chat_messages(&saved.messages);
            resumed.push(orbit_core::chat::ChatMessage {
                role: orbit_core::chat::Role::User,
                content: "B_FOLLOWUP".into(),
                attachments: None,
            });
            ready = Prepared::chat(&cfg, &resumed, None, false);
        }
        assert!(tokio::time::timeout(Duration::from_millis(50), a.accept())
            .await
            .is_err());
    }
}
