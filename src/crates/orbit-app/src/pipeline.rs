//! The action pipeline: pick -> capture -> provider -> card. Ported from `main.ts` (pick handler, followUp, showFailure).
use crate::store::Store;
use crate::sys::capture::Capture;
use crate::Ev;
use orbit_core::actions::with_rewrite_tone;
use orbit_core::actions::{is_tool, ActionKind, BUILTIN};
use orbit_core::destination::{destination, Destination};
use orbit_core::history::HistoryEntry;
use orbit_core::prompts::{build_follow_up, build_request, strip_result_tags, CompletionRequest};
use orbit_core::settings::{action_route, default_model, ProviderId, Settings, PROVIDERS};
use orbit_providers::anthropic::Anthropic;
use orbit_providers::gemini::Gemini;
use orbit_providers::ollama::{self, Ollama};
use orbit_providers::openai::OpenAi;
use orbit_providers::{complete, CancellationToken, ErrorKind, Provider, ProviderError};
use serde_json::{json, Value};
use std::sync::Mutex;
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
    confirm: Mutex<Option<tokio::sync::oneshot::Sender<bool>>>,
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
struct LastRun {
    id: String,
    input: String,
    base: CompletionRequest,
    result: String,
    can_replace: bool,
}

impl Shared {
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
    fn begin(&self) -> CancellationToken {
        self.answer_destination(false); // a newer request replaces a card still asking
        let t = CancellationToken::new();
        if let Some(old) = self.current.lock().unwrap().replace(t.clone()) {
            old.cancel();
        }
        t
    }

    /// The user's answer on the card that asks before text first goes to a host.
    pub fn answer_destination(&self, send: bool) {
        if let Some(tx) = self.confirm.lock().unwrap().take() {
            let _ = tx.send(send);
        }
    }
}

/// #125: the first time text would go to a host, the card names it and waits for Send. Closing the card any other way cancels.
async fn destination_ok(shared: &Shared, action: &str, provider: &str, to: &Destination) -> bool {
    if shared.store.destination_approved(&to.host) {
        return true;
    }
    if let Some(old) = shared.current.lock().unwrap().take() {
        old.cancel(); // an older answer must not land on the asking card
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    if let Some(old) = shared.confirm.lock().unwrap().replace(tx) {
        let _ = old.send(false);
    }
    shared.send_popup(Popup::Confirm {
        action: action.into(),
        provider: provider.into(),
        to: to.text(),
    });
    let send = rx.await.unwrap_or(false);
    println!("destination asked send={send}");
    if send {
        shared.store.approve_destination(&to.host);
    }
    send
}

/// What the card shows. Mirrors Orbit's `PopupState`.
pub enum Popup {
    Loading {
        action: String,
        provider: String,
        /// Host and whether the text leaves this computer (#125).
        to: String,
    },
    /// Asks before text first goes to a host (#125).
    Confirm {
        action: String,
        provider: String,
        to: String,
    },
    Result {
        action: String,
        text: String,
        can_replace: bool,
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
            Popup::Loading { .. } => "loading",
            Popup::Confirm { .. } => "confirm",
            Popup::Result { .. } => "result",
            Popup::Error { .. } => "error",
            Popup::Notice { .. } => "notice",
        }
    }

    pub fn json(&self) -> Value {
        match self {
            Popup::Loading {
                action,
                provider,
                to,
            } => {
                json!({"kind": "loading", "action": action, "provider": provider, "to": to})
            }
            Popup::Confirm {
                action,
                provider,
                to,
            } => {
                json!({"kind": "confirm", "action": action, "provider": provider, "to": to})
            }
            Popup::Result {
                action,
                text,
                can_replace,
            } => {
                json!({"kind": "result", "action": action, "text": text, "canReplace": can_replace})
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
    if e.kind == ErrorKind::Cancelled {
        shared.send(Ev::ClosePopup);
        return;
    }
    println!("error kind={:?}", e.kind); // never the text
    let fix = fixed_in_settings(shared, e);
    shared.send(Ev::ShowPopup(
        Popup::Error {
            action: id.into(),
            message: e.message.clone(),
            provider: provider.into(),
            fix,
        },
        None,
    ));
}

/// The text the selection reader found, or empty when it found none or stopped.
async fn captured(cap: Option<watch::Receiver<Option<String>>>) -> String {
    let Some(mut rx) = cap else {
        return String::new();
    };
    loop {
        if let Some(t) = rx.borrow().clone() {
            return t;
        }
        if rx.changed().await.is_err() {
            return String::new();
        }
    }
}

pub async fn run_pick(
    shared: std::sync::Arc<Shared>,
    id: String,
    cap: Option<watch::Receiver<Option<String>>>,
    from_screen: bool,
) {
    tokio::time::sleep(Duration::from_millis(80)).await; // let the menu window go away
    if is_tool(&id) {
        shared.send(Ev::ScreenTool(id, cap));
        return;
    }
    // A website, program or shortcut the user set up runs at once and needs no selection.
    let custom = shared.store.load_settings().custom_actions;
    if let Some(c) = custom.iter().find(|c| c.id == id && !c.kind.is_prompt()) {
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
    let mut text = captured(cap).await;
    let mut source = if text.is_empty() {
        "manual"
    } else if from_screen {
        "screen"
    } else {
        "selection"
    };
    if text.is_empty() {
        // Nothing was selected: a small paste box takes the text instead.
        let (tx, rx) = tokio::sync::oneshot::channel();
        shared.send(Ev::AskText(tx));
        text = rx.await.unwrap_or_default();
        if text.is_empty() {
            return;
        }
        source = "manual";
    }
    println!("action={id} source={source} chars={}", text.chars().count()); // never log content

    let cfg = shared.store.load_settings();
    let (pid, model) = action_route(&cfg, &id); // the action's own provider/model, else the global one
    let label = label_of(pid);
    let provider = match build_provider(&shared.store, &cfg, pid, &model) {
        Ok(p) => p,
        Err(e) => return show_failure(&shared, &e, &id, &label),
    };
    println!("provider={}", provider.id());
    let to = destination(pid, &cfg.custom_url);
    if !destination_ok(&shared, &id, &label, &to).await {
        return;
    }

    let ctrl = shared.begin();
    shared.send(Ev::ShowPopup(
        Popup::Loading {
            action: id.clone(),
            provider: label.clone(),
            to: to.text(),
        },
        Some(ctrl.clone()),
    ));
    let overrides = with_rewrite_tone(&cfg.builtin_overrides, cfg.rewrite_tone);
    let base = match build_request(&id, &text, &cfg.language, &cfg.custom_actions, &overrides) {
        Ok(b) => b,
        Err(m) => {
            return show_failure(
                &shared,
                &ProviderError::new(ErrorKind::Provider, &m),
                &id,
                &label,
            )
        }
    };
    let mut base = base;
    if cfg.share_context {
        // Fork: the app and window in front help the model read the text (an error message, a code file, a mail).
        let note = crate::context_now();
        base.prompt = orbit_core::context::with_note(&base.prompt, note.as_deref());
    }
    let s2 = shared.clone();
    let c2 = ctrl.clone();
    let mut on_partial = move |so_far: &str| {
        if !c2.is_cancelled() {
            s2.send(Ev::Partial(so_far.to_string()));
        }
    };
    println!("request sent");
    let result = complete(provider.as_ref(), &base, &ctrl, Some(&mut on_partial)).await;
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
            let can_replace = source == "selection";
            *shared.last.lock().unwrap() = Some(LastRun {
                id: id.clone(),
                input: text.clone(),
                base,
                result: result.clone(),
                can_replace,
            });
            if cfg.history {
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
                    can_replace,
                },
                None,
            ));
        }
        Err(e) => show_failure(&shared, &e, &id, &label),
    }
}

pub async fn run_follow_up(shared: std::sync::Arc<Shared>, question: String) {
    let Some(prev) = shared.last.lock().unwrap().clone() else {
        return;
    };
    println!(
        "action={} followup chars={}",
        prev.id,
        question.chars().count()
    ); // never the text
    let cfg = shared.store.load_settings();
    let (pid, model) = action_route(&cfg, &prev.id);
    let label = label_of(pid);
    let provider = match build_provider(&shared.store, &cfg, pid, &model) {
        Ok(p) => p,
        Err(e) => return show_failure(&shared, &e, &prev.id, &label),
    };
    let to = destination(pid, &cfg.custom_url); // the provider may have changed since the first answer
    if !destination_ok(&shared, &prev.id, &label, &to).await {
        return;
    }
    let ctrl = shared.begin();
    shared.send(Ev::ShowPopup(
        Popup::Loading {
            action: prev.id.clone(),
            provider: label.clone(),
            to: to.text(),
        },
        Some(ctrl.clone()),
    ));
    let req = match build_follow_up(&prev.base, &prev.result, &question) {
        Ok(r) => r,
        Err(m) => {
            return show_failure(
                &shared,
                &ProviderError::new(ErrorKind::Provider, &m),
                &prev.id,
                &label,
            )
        }
    };
    let result = provider
        .complete(&req, &ctrl, None)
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
            *shared.last.lock().unwrap() = Some(LastRun {
                result: result.clone(),
                ..prev.clone()
            });
            shared.send(Ev::ShowPopup(
                Popup::Result {
                    action: prev.id,
                    text: result,
                    can_replace: prev.can_replace,
                },
                None,
            ));
        }
        Err(e) => show_failure(&shared, &e, &prev.id, &label),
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
            ChatTo::Companion => &self.companion_chat,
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
    let model = if cfg.model.is_empty() {
        default_model(cfg.provider).to_string()
    } else {
        cfg.model.clone()
    };
    let host = destination(cfg.provider, &cfg.custom_url).host;
    // Distinguish paths on the same host without exposing the private URL path in the header or IPC.
    use sha2::{Digest, Sha256};
    let endpoint = if cfg.provider == ProviderId::Custom {
        &cfg.custom_url
    } else {
        &host
    };
    let route = format!(
        "{:?}-{:x}",
        cfg.provider,
        Sha256::digest(endpoint.as_bytes())
    );
    json!({"provider":label_of(cfg.provider),"model":model,"host":host,"route":route})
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

/// Where a chat turn's reply goes: the chat window, or the companion's panel (fork).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatTo {
    Window,
    Companion,
}

impl ChatTo {
    /// The page event for a turn's step (`delta`, `done`, `stopped`, `error`).
    fn channel(self, step: &str) -> &'static str {
        match (self, step) {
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

/// One chat turn: the whole conversation goes out and the reply streams back.
pub async fn run_chat(
    shared: std::sync::Arc<Shared>,
    id: u64,
    messages: Vec<orbit_core::chat::ChatMessage>,
    context: Option<String>,
    expected: Value,
    to: ChatTo,
    ctrl: CancellationToken,
) {
    if ctrl.is_cancelled() {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})));
    }
    let cfg = shared.store.load_settings();
    if chat_info(&cfg) != expected {
        if to == ChatTo::Window {
            shared.send(Ev::Chat("chat-info", chat_info(&cfg)));
        }
        return shared.send(Ev::Chat(
            to.channel("error"),
            json!({"id":id,"message":CHANGED}),
        ));
    }
    let model = cfg.model.clone();
    let provider = match build_provider(&shared.store, &cfg, cfg.provider, &model) {
        Ok(p) => p,
        Err(e) => return chat_failure(&shared, id, &e, to),
    };
    let req = chat_request(&cfg, &messages, context, to);
    let (s2, c2) = (shared.clone(), ctrl.clone());
    let mut on_partial = move |so_far: &str| {
        if !c2.is_cancelled() {
            s2.send(Ev::Chat(
                to.channel("delta"),
                json!({"id": id, "text": so_far}),
            ));
        }
    };
    if ctrl.is_cancelled() {
        return shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})));
    }
    match complete(provider.as_ref(), &req, &ctrl, Some(&mut on_partial)).await {
        Ok(text) => shared.send(Ev::Chat(
            to.channel("done"),
            json!({"id": id, "text": text}),
        )),
        Err(e) if e.kind == ErrorKind::Cancelled => {
            shared.send(Ev::Chat(to.channel("stopped"), json!({"id": id})))
        }
        Err(e) => chat_failure(&shared, id, &e, to),
    }
}

fn chat_failure(shared: &Shared, id: u64, e: &ProviderError, to: ChatTo) {
    println!("chat error kind={:?}", e.kind); // never the text
    let mut v = json!({"id": id, "message": e.message});
    if fixed_in_settings(shared, e) {
        v["fix"] = json!("settings");
    }
    shared.send(Ev::Chat(to.channel("error"), v));
}

/// Reads the selection for a read-aloud shortcut (a paste box if there is none), then hands the text to the main thread.
pub async fn run_speak_capture(shared: std::sync::Arc<Shared>, translate: bool) {
    let t = Instant::now();
    // Ctrl, Alt, Shift and Win must be up before the selection is read; most people let go well before the limit.
    while t.elapsed() < Duration::from_millis(150)
        && [0x10, 0x11, 0x12, 0x5B, 0x5C]
            .into_iter()
            .any(crate::sys::keys::is_down)
    {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let s2 = shared.clone();
    let mut text = tokio::task::spawn_blocking(move || s2.capture.capture_selection())
        .await
        .unwrap_or_default();
    let source = if text.is_empty() {
        "manual"
    } else {
        "selection"
    };
    println!("speech selection_ms={}", t.elapsed().as_millis());
    if text.is_empty() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        shared.send(Ev::AskText(tx));
        text = rx.await.unwrap_or_default();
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
        shared.send(Ev::SpeakText(text, translate));
    }
    shared.send(Ev::CaptureDone);
}

/// The translation for "translate and read aloud", through the Translate action's own provider and model.
/// With `live` the text goes there as it is written, so the voice can start on the first sentence.
pub async fn translate_for_speech(
    shared: std::sync::Arc<Shared>,
    job: u64,
    ctl: CancellationToken,
    text: String,
    live: Option<watch::Sender<(String, bool)>>,
) {
    let cfg = shared.store.load_settings();
    let (pid, model) = action_route(&cfg, "translate");
    let result = match build_provider(&shared.store, &cfg, pid, &model) {
        Err(e) => Err(e.message),
        Ok(provider) => match build_request(
            "translate",
            &text,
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
                complete(provider.as_ref(), &req, &ctl, on_partial).await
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
        return;
    }
    match (live, result) {
        (Some(tx), Ok(text)) => {
            tx.send_replace((text, true));
        }
        (_, result) => shared.send(Ev::SpeechText(job, result)),
    }
}

/// A spoken request. The transcript is the instruction; when it talks about "this" or the selection, the selected text is read
/// now (the keys are up) and goes along as the data to work on. Otherwise nothing is read. Nothing of either is logged.
pub async fn run_voice(shared: std::sync::Arc<Shared>, instruction: String) {
    let mut selection = String::new();
    if orbit_core::voice::refers_to_selection(&instruction) {
        let s2 = shared.clone();
        let t = tokio::task::spawn_blocking(move || s2.capture.capture_selection())
            .await
            .unwrap_or_default();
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
    let cfg = shared.store.load_settings();
    let label = label_of(cfg.provider);
    let provider = match build_provider(&shared.store, &cfg, cfg.provider, &cfg.model) {
        Ok(p) => p,
        Err(e) => return show_failure(&shared, &e, "voice", &label),
    };
    let to = destination(cfg.provider, &cfg.custom_url);
    if !destination_ok(&shared, "voice", &label, &to).await {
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
            let can_replace = !selection.trim().is_empty(); // pasted over the selection only on the user's own Ctrl+Alt+V
            *shared.last.lock().unwrap() = Some(LastRun {
                id: "voice".into(),
                input: selection.clone(),
                base,
                result: result.clone(),
                can_replace,
            });
            shared.send(Ev::ShowPopup(
                Popup::Result {
                    action: "voice".into(),
                    text: result.clone(),
                    can_replace,
                },
                None,
            ));
            if cfg.voice_read_answer {
                shared.send(Ev::SpeakAnswer(orbit_core::speech_text::first_speakable(
                    &result,
                    orbit_core::speech_text::VOICE_ANSWER_MAX,
                ))); // after the card, so Esc stops the voice first
            }
            if cfg.history {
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

fn chat_request(
    cfg: &Settings,
    messages: &[orbit_core::chat::ChatMessage],
    context: Option<String>,
    to: ChatTo,
) -> CompletionRequest {
    let mut req = orbit_core::chat::build_chat_request(messages);
    if let Some(n) = context.filter(|_| cfg.share_context) {
        req.system = format!("{}\n\nContext: {n} The user may ask about it.", req.system);
    }
    if to == ChatTo::Companion {
        req.system = format!("{}\n\n{}", req.system, orbit_core::companion::TYPE_HINT);
        // FK-10: the panel added the window's picture or text to this question.
        if messages
            .last()
            .and_then(|m| m.attachments.as_ref())
            .is_some_and(|f| f.iter().any(|a| a.name.starts_with("window.")))
        {
            req.system = format!("{}\n\n{}", req.system, orbit_core::companion::SEE_HINT);
        }
    }
    req
}

#[cfg(test)]
mod privacy8 {
    use super::*;
    fn custom(port: u16) -> Settings {
        Settings {
            provider: ProviderId::Custom,
            custom_url: format!("http://127.0.0.1:{port}/v1"),
            model: "sample".into(),
            ..Settings::default()
        }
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
        let response = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";
        let http=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len());
        reader.get_mut().write_all(http.as_bytes()).await.unwrap();
        String::from_utf8(body).unwrap()
    }

    #[tokio::test]
    async fn profile_match_is_local_and_does_not_become_request_metadata() {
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

    #[tokio::test]
    async fn switching_loopback_servers_never_forwards_old_turns_or_disabled_context() {
        use tokio::net::TcpListener;
        let mut origin = None;
        let mut last = Value::Null;
        let addresses: &[std::net::SocketAddr] = &[
            ([0, 0, 0, 0, 0, 0, 0, 1], 0).into(),
            ([127, 0, 0, 1], 0).into(),
        ];
        let a = TcpListener::bind(addresses).await.unwrap();
        let b = TcpListener::bind(addresses).await.unwrap();
        for (listener, text, share) in [(&a, "FIRST_ONLY", true), (&b, "SECOND_ONLY", false)] {
            let address = listener.local_addr().unwrap();
            let cfg = Settings {
                custom_url: format!("http://{address}/v1"),
                share_context: share,
                ..custom(address.port())
            };
            let shown = chat_info(&cfg);
            assert_eq!(shown["host"], address.to_string());
            if !last.is_null() {
                assert_eq!(accept_chat(&mut origin, 3, &last, &shown), Err(CHANGED));
                assert_eq!(accept_chat(&mut origin, 3, &shown, &shown), Err(NEW_CHAT));
            }
            accept_chat(&mut origin, 1, &shown, &shown).unwrap();
            let messages =
                orbit_core::chat::parse_chat(&json!([{"role":"user","content":text}])).unwrap();
            let req = chat_request(
                &cfg,
                &messages,
                Some("SYNTHETIC_APP SYNTHETIC_TITLE".into()),
                ChatTo::Window,
            );
            let provider = provider_for(&cfg, cfg.provider, &cfg.model, |_| None).unwrap();
            let token = CancellationToken::new();
            let mut partial = |_: &str| {};
            let (answer, body) = tokio::time::timeout(Duration::from_secs(8), async {
                tokio::join!(
                    complete(provider.as_ref(), &req, &token, Some(&mut partial)),
                    receive(listener)
                )
            })
            .await
            .unwrap();
            assert_eq!(answer.unwrap(), "ok");
            assert!(body.contains(text));
            assert_eq!(body.contains("FIRST_ONLY"), share);
            assert_eq!(body.contains("SYNTHETIC_APP"), share);
            assert_eq!(body.contains("SYNTHETIC_TITLE"), share);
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
                let req = chat_request(&cfg, &messages, Some("SYNTHETIC_TITLE".into()), to);
                assert_eq!(req.system.contains("SYNTHETIC_TITLE"), enabled);
            }
        }
    }
}
