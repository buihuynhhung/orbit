//! Computer control (experimental). The plan is approved first, then risky steps are confirmed; Pause/Resume and Esc
//! keep the user in control at any moment. Screenshots go to a vision model only when accessibility controls are insufficient
//! and capture is permitted. Nothing is logged or stored. Ported from `agent/run.ts` and `agent/ui.ts`.
use crate::overlay::{Overlay, Win};
use crate::pipeline::{Popup, Shared};
use crate::sys::{input, keys, screen, shots};
use crate::{App, EscOwner, Ev, Target};
use async_trait::async_trait;
use orbit_agent::control::{build as build_control_model, BoundControl, StepRequest};
use orbit_agent::{run_agent_with_control, AgentDeps, AgentStatus, PauseControl, View};
use orbit_core::agent::{
    describe, AgentAction, AgentProgress, Answer, ControlSnapshot, FocusedInfo, Foreground,
    ObservationMode, Rect, RunPhase, Step, UiControl, UiObservation, MAX_STEPS,
};
use orbit_core::control_model::{
    control_route, declared_vision, key_account, key_required, provider_id_str, provider_label,
    route_destination, route_label, ControlRoute, OLLAMA_MISSING, ROUTE_CHANGED,
};
use orbit_core::settings::Settings;
use orbit_providers::{CancellationToken, ErrorKind, ProviderError};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopWindowTarget;
use tokio::sync::oneshot;

const RUN_CAP: Duration = Duration::from_secs(10 * 60);
/// A plan nobody answers is dropped.
const PLAN_WAIT: Duration = Duration::from_secs(60);
/// Longest wait after a step for the screen to stop changing; most steps settle in a few hundred ms.
const SETTLE: Duration = Duration::from_millis(1500);
const SETTLE_MIN: Duration = Duration::from_millis(120);
/// Longest wait for the list of the front app's controls; slower than that and a screenshot goes instead.
const CONTROLS_WAIT: Duration = Duration::from_millis(900);
const OBSERVE_WAIT: Duration = Duration::from_millis(500);
const W: f64 = 460.0;
const H: f64 = 340.0;
const MAX_STEPS_SHOWN: usize = 12;

#[derive(Default)]
pub struct AgentState {
    chip: Option<Overlay>,
    ctrl: Option<CancellationToken>,
    route: Option<ControlRoute>,
    route_changed: bool,
    pause: Option<PauseControl>,
    pause_id: Option<u32>,
    ask: Option<oneshot::Sender<bool>>,
    enter_id: Option<u32>,
    finish_at: Option<Instant>,
    paused: bool,
    last_task: String,
    last_view: Option<Value>,
}

fn phase_key(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Running => "running",
        RunPhase::Paused => "paused",
        RunPhase::Rechecking => "rechecking",
        RunPhase::ReviewPlan => "review",
        RunPhase::ConfirmStep => "confirm",
        RunPhase::RevalidateFocus => "revalidate",
        RunPhase::Done => "done",
    }
}

fn phase_label(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Running => "Running",
        RunPhase::Paused => "Paused",
        RunPhase::Rechecking => "Rechecking",
        RunPhase::ReviewPlan => "Review plan",
        RunPhase::ConfirmStep => "Confirm step",
        RunPhase::RevalidateFocus => "Focus changed",
        RunPhase::Done => "Done",
    }
}

fn obs_label(obs: ObservationMode) -> &'static str {
    match obs {
        ObservationMode::None => "",
        ObservationMode::Accessibility => "Accessibility",
        ObservationMode::Screen => "Screen",
    }
}

fn view(text: &str, steps: Vec<String>, ask: bool, risky: bool, work: Option<&str>) -> Value {
    let mut v = json!({
        "text": text,
        "steps": steps,
        "hint": "",
        "ask": ask,
        "risky": risky,
    });
    if let Some(w) = work {
        v["work"] = json!(w);
    }
    v
}

fn progress_view(p: &AgentProgress, task: &str, paused: bool) -> Value {
    let phase = if paused && matches!(p.phase, RunPhase::Running | RunPhase::Rechecking) {
        RunPhase::Paused
    } else {
        p.phase
    };
    let steps: Vec<Value> = p
        .steps
        .iter()
        .take(MAX_STEPS_SHOWN)
        .map(|s| json!({"index": s.index, "label": s.label, "state": s.state}))
        .collect();
    let last_confirmed = p.last_confirmed.as_ref().map(|c| {
        json!({
            "step": c.step,
            "kind": c.kind,
            "summary": c.summary,
        })
    });
    let text = p.detail.as_deref().unwrap_or(task);
    json!({
        "phase": phase_key(phase),
        "phaseLabel": phase_label(phase),
        "paused": phase == RunPhase::Paused,
        "text": text,
        "task": task,
        "step": p.current_step,
        "maxSteps": p.max_steps,
        "observation": obs_label(p.observation),
        "activeApp": p.active_app.as_deref().unwrap_or(""),
        "lastConfirmed": last_confirmed,
        "stepItems": steps,
        "steps": [],
        "ask": matches!(phase, RunPhase::ReviewPlan | RunPhase::ConfirmStep | RunPhase::RevalidateFocus),
        "risky": p.risky,
        "hint": "",
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentCmd {
    Pause,
    Resume,
    Approve,
    Cancel,
}

fn parse_agent_cmd(v: &Value) -> Option<AgentCmd> {
    match v["ch"].as_str()? {
        "agent-pause" => Some(AgentCmd::Pause),
        "agent-resume" => Some(AgentCmd::Resume),
        "agent-approve" => Some(AgentCmd::Approve),
        "agent-cancel" => Some(AgentCmd::Cancel),
        _ => None,
    }
}

struct ClickThroughGuard {
    shared: Arc<Shared>,
}

impl ClickThroughGuard {
    fn new(shared: Arc<Shared>) -> Self {
        shared.send(Ev::AgentClickThrough(true));
        Self { shared }
    }
}

impl Drop for ClickThroughGuard {
    fn drop(&mut self) {
        self.shared.send(Ev::AgentClickThrough(false));
    }
}

impl AgentState {
    // Cancel in-flight requests, retries and pending approvals even on an A → B → A switch.
    pub(crate) fn settings_saved(&mut self, next: &Settings) {
        if let Some(route) = &self.route {
            if !next.agent_control || control_route(next).as_ref() != Ok(route) {
                self.invalidate_route();
            }
        }
    }

    pub(crate) fn key_updated(&mut self, account: &str) {
        if self.route.as_ref().and_then(|r| key_account(r.provider)) == Some(account) {
            self.invalidate_route();
        }
    }

    fn invalidate_route(&mut self) {
        if let Some(ctrl) = &self.ctrl {
            self.route_changed = true;
            ctrl.cancel();
        }
    }

    pub(crate) fn finish_pending(&self) -> bool {
        self.finish_at.is_some() || self.chip.as_ref().is_some_and(|c| c.visible)
    }
}

impl App {
    pub(crate) fn agent_busy(&self) -> bool {
        self.agent.ctrl.is_some()
    }

    /// Fork: a task typed in the full chat. Opening one app needs no model and no switch; anything more is the
    /// full computer-control loop, which stays behind the Computer control switch and its plan approval.
    pub(crate) fn run_task(&mut self, target: &EventLoopWindowTarget<Ev>, task: String) {
        let task = task.trim().to_string();
        if task.is_empty() {
            return;
        }
        if let Some(name) = orbit_core::agent::quick_open(&task) {
            if self.agent_busy() {
                return self.start_agent(target, task); // says it is already running
            }
            println!("action=quick-open chars={}", name.chars().count()); // never the name
            let shared = self.shared.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250)); // the chat steps aside first
                let err = open_app(&name, || true);
                if !err.is_empty() {
                    shared.send(Ev::ShowPopup(
                        Popup::Notice {
                            action: "Computer control".into(),
                            message: format!("Could not open {name}: {err}"),
                        },
                        None,
                    ));
                }
            });
            return;
        }
        if !self.shared.store.load_settings().agent_control {
            return self.show_popup(
                target,
                Popup::Notice {
                    action: "Computer control".into(),
                    message: "Opening one app works now. For longer tasks, turn on Computer control in Settings, under Voice."
                        .into(),
                },
                None,
            );
        }
        self.start_agent(target, task);
    }

    /// Runs one spoken task.
    pub(crate) fn start_agent(&mut self, target: &EventLoopWindowTarget<Ev>, task: String) {
        if self.agent_busy() {
            return self.show_popup(
                target,
                Popup::Notice {
                    action: "Computer control".into(),
                    message: "Computer control is already running. Press Esc to stop it.".into(),
                },
                None,
            );
        }
        println!("action=agent chars={}", task.chars().count()); // never the text
        let cfg = self.shared.store.load_settings();
        let route = match control_route(&cfg) {
            Ok(r) => r,
            Err(msg) => {
                return self.show_popup(
                    target,
                    Popup::Notice {
                        action: "Computer control".into(),
                        message: msg.into(),
                    },
                    None,
                );
            }
        };
        let plan = if cfg!(windows) {
            orbit_core::agent::notepad_plan(&task)
        } else {
            None
        };
        let key = if plan.is_some() {
            None
        } else {
            key_account(route.provider).and_then(|acct| self.shared.store.key(acct))
        };
        if plan.is_none() && key_required(route.provider) && key.is_none() {
            let e = ProviderError::new(ErrorKind::NoKey, "No API key set. Add one in Settings.");
            return crate::pipeline::show_failure(
                &self.shared,
                &e,
                "Computer control",
                provider_label(route.provider),
            );
        }
        let ctrl = CancellationToken::new();
        let (pause_ctrl, mut pause_rx) = PauseControl::new();
        self.agent.ctrl = Some(ctrl.clone());
        self.agent.route = Some(route.clone());
        self.agent.pause = Some(pause_ctrl.clone());
        self.agent.paused = false;
        self.agent.last_task = task.clone();
        self.agent.last_view = None;
        if let Some(id) = self.reg("Control+Alt+P", Target::AgentPause) {
            self.agent.pause_id = Some(id);
        }
        self.claim_escape(EscOwner::Agent);
        let (dest, dest_local) = planner_destination(&route, plan.is_some());
        self.agent_render(
            target,
            json!({
                "phase": "running",
                "phaseLabel": if plan.is_some() { "Running" } else { "Thinking" },
                "paused": false,
                "text": task,
                "task": task,
                "step": 0,
                "maxSteps": MAX_STEPS,
                "observation": "",
                "activeApp": "",
                "lastConfirmed": Value::Null,
                "stepItems": [],
                "steps": [],
                "ask": false,
                "risky": false,
                "hint": "",
                "destination": dest,
                "destinationLocal": dest_local,
            }),
        );
        let shared = self.shared.clone();
        self.rt.spawn(async move {
            let cap = ctrl.clone();
            tokio::spawn(async move {
                tokio::time::sleep(RUN_CAP).await; // a run that hangs must never leave the next request ignored
                cap.cancel();
            });
            let vision = if plan.is_some() {
                Ok(false)
            } else {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => Err("Stopped.".to_string()),
                    result = control_vision(&route) => result,
                }
            };
            let vision = match vision {
                Ok(vision) => vision,
                Err(message) => {
                    shared.send(Ev::AgentEnded(message, false));
                    return;
                }
            };
            let key_at_start = key.clone();
            let control = plan.is_none().then(|| {
                BoundControl::new(route.clone(), build_control_model(&route, key, vision))
            });
            let mut deps = RealDeps {
                shared: shared.clone(),
                ctrl: ctrl.clone(),
                pause: pause_ctrl,
                control,
                route,
                plan,
                editor: None,
                key_at_start,
                task: task.clone(),
            };
            #[cfg(target_os = "linux")]
            let _awake = crate::sys::uia::Awake::new(); // until the run ends: apps describe their fields
            let t = Instant::now();
            let res = run_agent_with_control(&mut deps, &ctrl, Some(&mut pause_rx), SETTLE).await;
            println!(
                "agent run_ms={} provider={} status={:?}",
                t.elapsed().as_millis(),
                if deps.fixed_plan() {
                    "local"
                } else {
                    provider_id_str(deps.route.provider)
                },
                res.status
            );
            let _ = shared
                .proxy
                .send_event(Ev::AgentEnded(res.message, res.status == AgentStatus::Done));
        });
    }

    pub(crate) fn agent_ended(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        message: String,
        ok: bool,
    ) {
        self.agent.route = None;
        let (message, ok) = if std::mem::take(&mut self.agent.route_changed) {
            (ROUTE_CHANGED.to_string(), false)
        } else {
            (message, ok)
        };
        self.agent_finish(target, ok);
        if let Some(id) = self.agent.pause_id.take() {
            self.unregister(id);
        }
        self.agent.pause = None;
        self.agent.paused = false;
        self.agent.ctrl = None;
        self.agent.last_view = None;
        self.agent.last_task.clear();
        self.agent_set_click_through(false);
        self.release_escape(EscOwner::Agent);
        self.show_popup(
            target,
            Popup::Notice {
                action: if ok {
                    "Computer control".into()
                } else {
                    "Computer control stopped".into()
                },
                message,
            },
            None,
        );
    }

    /// Esc while a task runs.
    pub(crate) fn agent_escape(&mut self) {
        if let Some(c) = &self.agent.ctrl {
            c.cancel();
        }
    }

    pub(crate) fn agent_toggle_pause(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if !self.agent_busy() {
            return;
        }
        let next = !self.agent.paused;
        self.agent_set_paused(target, next);
    }

    pub(crate) fn agent_set_paused(&mut self, target: &EventLoopWindowTarget<Ev>, paused: bool) {
        if self.agent.ask.is_some() || self.agent.paused == paused {
            return;
        }
        let Some(p) = &self.agent.pause else {
            return;
        };
        if paused {
            p.pause();
        } else {
            p.resume();
        }
        self.agent.paused = paused;
        if let Some(mut v) = self.agent.last_view.clone() {
            v["paused"] = json!(paused);
            v["phase"] = json!(if paused { "paused" } else { "running" });
            v["phaseLabel"] = json!(if paused { "Paused" } else { "Running" });
            v["ask"] = json!(false);
            v["text"] = json!(self.agent.last_task);
            self.agent_render(target, v);
        }
    }

    pub(crate) fn agent_set_click_through(&self, on: bool) {
        if let Some(c) = self.agent.chip.as_ref() {
            c.set_click_through(on);
        }
    }

    pub(crate) fn agent_ipc(&mut self, target: &EventLoopWindowTarget<Ev>, v: &Value) {
        match parse_agent_cmd(v) {
            Some(AgentCmd::Pause) => self.agent_set_paused(target, true),
            Some(AgentCmd::Resume) => self.agent_set_paused(target, false),
            Some(AgentCmd::Approve) => self.agent_resolve(true),
            Some(AgentCmd::Cancel) => {
                self.agent_resolve(false);
                self.agent_escape();
            }
            None => {}
        }
    }

    fn agent_place(&mut self) {
        let (area, s) = screen::primary();
        let s = s * screen::text_scale(); // the chip's page grows with Windows text size
        let (w, h) = ((W * s).round(), (H * s).round());
        if let Some(c) = self.agent.chip.as_ref() {
            c.set_bounds(
                (area.x + (area.w - w) / 2.0).round() as i32,
                (area.y + 8.0 * s).round() as i32,
                w as u32,
                h as u32,
            );
        }
    }

    /// Shows the chip (once its page has loaded) and puts `view` on it. The text only ever travels as JSON data.
    pub(crate) fn agent_render(&mut self, target: &EventLoopWindowTarget<Ev>, v: Value) {
        if self.agent.chip.is_none() {
            let html = include_str!("../../../ui/agent/agent.html");
            let c = Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Agent,
                html,
                (W, H),
            );
            // Interactive non-activating overlay so Pause/Resume/Continue/Cancel stay clickable without stealing focus.
            self.agent.chip = Some(c);
        }
        self.agent.finish_at = None;
        if v.get("work").is_none() {
            self.agent.last_view = Some(v.clone());
        }
        self.agent_place();
        if let Some(c) = self.agent.chip.as_mut() {
            c.show();
            c.eval(&format!("set({v})"));
        }
        self.update_ticking();
    }

    pub(crate) fn agent_chip_loaded(&mut self) {
        if let Some(c) = self.agent.chip.as_mut() {
            c.on_loaded();
        }
    }

    /// Waits for Enter / Continue (true) or Esc / Cancel (false). Enter is held only while this is open.
    pub(crate) fn agent_ask(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        v: Value,
        tx: oneshot::Sender<bool>,
    ) {
        self.agent_resolve(false); // a new prompt replaces an unanswered one
        let Some(id) = self.reg("Enter", Target::AgentEnter) else {
            let _ = tx.send(false); // Enter taken by another app: refusing is safer than a prompt that cannot be answered
            return;
        };
        self.agent.enter_id = Some(id);
        self.agent.ask = Some(tx);
        self.claim_escape(EscOwner::AgentConfirm);
        self.agent_render(target, v);
    }

    pub(crate) fn agent_resolve(&mut self, ok: bool) {
        if let Some(id) = self.agent.enter_id.take() {
            self.unregister(id);
        }
        self.release_escape(EscOwner::AgentConfirm);
        if let Some(tx) = self.agent.ask.take() {
            let _ = tx.send(ok);
        }
    }

    /// The animation stops. On success a tick is drawn for a moment first.
    fn agent_finish(&mut self, target: &EventLoopWindowTarget<Ev>, ok: bool) {
        self.agent.finish_at = None;
        if !ok {
            return self.agent_hide();
        }
        self.agent_render(target, view("", vec![], false, false, Some("done")));
        self.agent.finish_at = Some(Instant::now() + Duration::from_millis(1100));
    }

    pub(crate) fn agent_hide(&mut self) {
        self.agent.finish_at = None;
        self.agent_resolve(false);
        if let Some(id) = self.agent.pause_id.take() {
            self.unregister(id);
        }
        self.agent.pause = None;
        self.agent.paused = false;
        self.agent_set_click_through(false);
        if let Some(c) = self.agent.chip.as_mut() {
            c.hide();
        }
        self.update_ticking();
    }

    pub(crate) fn agent_tick(&mut self, now: Instant) {
        if self.agent.finish_at.is_some_and(|t| now >= t) {
            self.agent_hide();
        }
    }
}

/// Everything the loop touches, backed by the real screen, keyboard, mouse and bound control model.
struct RealDeps {
    shared: Arc<Shared>,
    ctrl: CancellationToken,
    pause: PauseControl,
    control: Option<BoundControl>,
    route: ControlRoute,
    plan: Option<Answer>,
    editor: Option<(isize, isize)>,
    key_at_start: Option<String>,
    task: String,
}

async fn control_vision(route: &ControlRoute) -> Result<bool, String> {
    use orbit_providers::ollama;
    if let Some(vision) = declared_vision(route.provider) {
        return Ok(vision);
    }
    let base = ollama::DEFAULT_URL;
    ollama::ensure_running(base).await.map_err(|e| e.message)?;
    if !ollama::installed(base)
        .await
        .is_some_and(|models| ollama::is_installed(&models, &route.model))
    {
        return Err(OLLAMA_MISSING.into());
    }
    Ok(ollama::capabilities(base, &route.model)
        .await
        .is_some_and(|caps| caps.iter().any(|c| c == "vision")))
}

fn destination_fields(route: &ControlRoute) -> (String, bool) {
    (route_label(route), route_destination(route).local)
}

fn planner_destination(route: &ControlRoute, fixed: bool) -> (String, bool) {
    if fixed {
        ("Local".into(), true)
    } else {
        destination_fields(route)
    }
}

fn current_route_checked(
    current: Result<ControlRoute, &str>,
    key_at_start: Option<&str>,
    key_now: Option<&str>,
) -> Result<ControlRoute, String> {
    if key_now != key_at_start {
        return Err(ROUTE_CHANGED.into());
    }
    current.map_err(|_| ROUTE_CHANGED.to_string())
}

impl RealDeps {
    fn current_route(&self) -> Result<ControlRoute, String> {
        let settings = self.shared.store.load_settings();
        if !settings.agent_control {
            return Err("Computer control is off.".into());
        }
        let key_now = if self.control.is_none() {
            None
        } else {
            key_account(self.route.provider).and_then(|acct| self.shared.store.key(acct))
        };
        current_route_checked(
            control_route(&settings),
            self.key_at_start.as_deref(),
            key_now.as_deref(),
        )
    }

    async fn ask(&self, v: Value, wait: Option<Duration>) -> bool {
        let (tx, rx) = oneshot::channel();
        self.shared.send(Ev::AgentAsk(v, tx));
        let answer = async { rx.await.unwrap_or(false) };
        let ok = tokio::select! {
            _ = self.ctrl.cancelled() => false,
            r = async { match wait { Some(w) => tokio::time::timeout(w, answer).await.unwrap_or(false), None => answer.await } } => r,
        };
        if !ok {
            self.shared.send(Ev::AgentResolve);
        }
        ok
    }

    fn working(&self) {
        self.shared.send(Ev::AgentRender(json!({
            "phase": "running",
            "phaseLabel": "Running",
            "paused": false,
            "text": self.task,
            "task": self.task,
            "step": 0,
            "maxSteps": MAX_STEPS,
            "observation": "",
            "activeApp": "",
            "lastConfirmed": Value::Null,
            "stepItems": [],
            "steps": [],
            "ask": false,
            "risky": false,
            "hint": "",
        })));
    }
}

fn foreground_now() -> Option<Foreground> {
    input::profile_foreground().map(|(process, unreadable)| Foreground {
        // Test builds only: ORBIT_AGENT_DENY lists apps a timed run must never act on (the terminal running it).
        #[cfg(debug_assertions)]
        unreadable: unreadable
            || std::env::var("ORBIT_AGENT_DENY").is_ok_and(|d| {
                d.split(',')
                    .any(|n| n.trim().eq_ignore_ascii_case(&process))
            }),
        #[cfg(not(debug_assertions))]
        unreadable,
        process,
    })
}

fn controls_from_uia(shared: &Shared, timeout: Duration) -> Option<ControlSnapshot> {
    let (area, _) = screen::primary();
    let screen = Rect {
        x: area.x,
        y: area.y,
        width: area.w,
        height: area.h,
    };
    let list: Vec<UiControl> = shared
        .capture
        .uia
        .controls(timeout)
        .into_iter()
        .map(|c| UiControl {
            kind: c.kind.into(),
            name: c.name,
            rect: Rect {
                x: c.rect.0 as f64,
                y: c.rect.1 as f64,
                width: f64::from(c.rect.2) - f64::from(c.rect.0),
                height: f64::from(c.rect.3) - f64::from(c.rect.1),
            },
        })
        .collect();
    if list.is_empty() {
        return None;
    }
    Some(ControlSnapshot {
        controls: list,
        screen,
    })
}

#[async_trait]
impl AgentDeps for RealDeps {
    async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
        if !self.capture_allowed().await {
            return None;
        }
        tokio::task::spawn_blocking(|| {
            let full = shots::capture_primary()?;
            let bounds = Rect {
                x: full.x as f64,
                y: full.y as f64,
                width: full.width as f64,
                height: full.height as f64,
            };
            let png = full.shrink(1280).to_png()?;
            Some((png, bounds))
        })
        .await
        .ok()
        .flatten()
    }

    async fn next(&mut self, view: View<'_>, history: &[String]) -> Result<Answer, String> {
        let Some(control) = &self.control else {
            return self.plan.clone().ok_or_else(|| "Input interrupted.".into());
        };
        control
            .next(
                self.current_route(),
                &StepRequest {
                    task: &self.task,
                    history,
                    view,
                },
                &self.ctrl,
            )
            .await
            .map_err(|e| e.message)
    }

    fn fixed_plan(&self) -> bool {
        self.control.is_none()
    }

    fn can_see_screen(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(|c| c.capabilities().vision)
    }

    fn route_is_current(&self) -> bool {
        self.current_route().as_ref() == Ok(&self.route)
    }

    async fn controls_snapshot(&mut self) -> Option<ControlSnapshot> {
        let fg = self.foreground().await?;
        if fg.unreadable || self.is_excluded(&fg).await {
            return None;
        }
        let s = self.shared.clone();
        tokio::task::spawn_blocking(move || controls_from_uia(&s, CONTROLS_WAIT))
            .await
            .ok()
            .flatten()
    }

    async fn observe(&mut self, expected_typed: Option<&str>) -> UiObservation {
        let s = self.shared.clone();
        let expected = expected_typed.map(str::to_string);
        let fixed = self.fixed_plan();
        let editor = self.editor;
        tokio::task::spawn_blocking(move || {
            let foreground = foreground_now();
            let window_id = keys::grab_foreground();
            let settings = s.store.load_settings();
            let excluded = !settings.agent_control
                || foreground
                    .as_ref()
                    .is_some_and(|fg| settings.excludes(&fg.process));
            let unreadable = foreground.as_ref().is_none_or(|fg| fg.unreadable);
            if excluded || unreadable {
                return UiObservation {
                    foreground,
                    window_id,
                    stalled: input::foreground_hung(),
                    ..Default::default()
                };
            }
            let stalled = input::foreground_hung();
            if fixed {
                let typed_verified = expected.as_deref().map(|text| {
                    editor.is_some_and(|(root, edit)| {
                        window_id == root
                            && input::notepad_matches((root, edit), text)
                            && keys::grab_foreground() == root
                    })
                });
                return UiObservation {
                    foreground,
                    window_id,
                    stalled,
                    typed_verified,
                    ..Default::default()
                };
            }
            let focused = s
                .capture
                .uia
                .focused_info(OBSERVE_WAIT)
                .map(|(kind, name)| FocusedInfo { kind, name });
            let snap = controls_from_uia(&s, OBSERVE_WAIT);
            let controls_fingerprint = snap.as_ref().map(ControlSnapshot::fingerprint);
            let controls_count = snap.as_ref().map_or(0, |c| c.controls.len());
            let typed_verified = expected
                .as_deref()
                .and_then(|e| s.capture.uia.verify_typed(e, OBSERVE_WAIT));
            UiObservation {
                foreground,
                window_id,
                focused,
                controls_fingerprint,
                controls_count,
                stalled,
                typed_verified,
                screen_changed: None,
            }
        })
        .await
        .unwrap_or_default()
    }

    async fn capture_allowed(&mut self) -> bool {
        if !self.shared.store.load_settings().agent_control {
            return false;
        }
        let Some(fg) = self.foreground().await else {
            return false;
        };
        !fg.unreadable && !self.is_excluded(&fg).await
    }

    async fn is_excluded(&mut self, fg: &Foreground) -> bool {
        let settings = self.shared.store.load_settings();
        !settings.agent_control || settings.excludes(&fg.process)
    }

    /// Waits until two small snapshots in a row settle. When `used_screen` is false, polls accessibility only
    /// so screenshot capture is never broadened when controls suffice.
    async fn settle_for(&mut self, max: Duration, used_screen: bool) {
        if self.fixed_plan() {
            // The launcher waits for the editor and insertion is synchronous.
            return;
        }
        if !used_screen {
            let t = Instant::now();
            tokio::time::sleep(SETTLE_MIN).await;
            let mut last: Option<(isize, Option<u64>)> = None;
            while t.elapsed() < max {
                let s = self.shared.clone();
                let now = tokio::task::spawn_blocking(move || {
                    let fg = foreground_now()?;
                    let settings = s.store.load_settings();
                    if fg.unreadable || !settings.agent_control || settings.excludes(&fg.process) {
                        return None;
                    }
                    let wid = keys::grab_foreground();
                    let fp =
                        controls_from_uia(&s, Duration::from_millis(250)).map(|c| c.fingerprint());
                    Some((wid, fp))
                })
                .await
                .ok()
                .flatten();
                if let (Some(a), Some(b)) = (&now, &last) {
                    if a == b {
                        break;
                    }
                }
                last = now;
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            println!("agent settle_ms={} mode=a11y", t.elapsed().as_millis());
            return;
        }
        self.settle(max).await;
    }

    /// Waits until two small pictures of the screen in a row look the same (a blinking caret is let through), at most `max`.
    async fn settle(&mut self, max: Duration) {
        let t = Instant::now();
        tokio::time::sleep(SETTLE_MIN).await; // the app reacts to the step first
        let mut last: Option<Vec<u8>> = None;
        while t.elapsed() < max {
            if !self.capture_allowed().await {
                break;
            }
            let now = tokio::task::spawn_blocking(|| {
                shots::capture_primary().map(|s| s.shrink(160).rgba)
            })
            .await
            .ok()
            .flatten();
            let (Some(a), Some(b)) = (&now, &last) else {
                last = now;
                tokio::time::sleep(Duration::from_millis(60)).await;
                continue;
            };
            if a.len() == b.len() && same_picture(a, b) {
                break;
            }
            last = now;
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        println!("agent settle_ms={} mode=screen", t.elapsed().as_millis());
    }

    async fn foreground(&mut self) -> Option<Foreground> {
        tokio::task::spawn_blocking(foreground_now)
            .await
            .ok()
            .flatten()
    }

    // A password box, a field that cannot be read, or a silent helper all count as "password": the guard then refuses.
    async fn password_at(&mut self, x: i32, y: i32) -> bool {
        let s = self.shared.clone();
        tokio::task::spawn_blocking(move || s.capture.uia.password_at(x, y))
            .await
            .unwrap_or(true)
    }

    async fn password_focused(&mut self) -> bool {
        let s = self.shared.clone();
        tokio::task::spawn_blocking(move || s.capture.uia.password_focused())
            .await
            .unwrap_or(true)
    }

    async fn approve_plan(&mut self, first: &[Step]) -> bool {
        let mut shown: Vec<String> = first
            .iter()
            .map(|s| {
                if s.say.is_empty() {
                    describe(s)
                } else {
                    s.say.clone()
                }
            })
            .take(MAX_STEPS_SHOWN - 1)
            .collect();
        if !self.fixed_plan() {
            shown.push("Then it carries on by itself. Esc stops it at any time.".to_string());
        }
        let mut v = view(&self.task, shown, true, false, None);
        let (dest, dest_local) = planner_destination(&self.route, self.fixed_plan());
        v["phase"] = json!("review");
        v["phaseLabel"] = json!("Review plan");
        v["destination"] = json!(dest);
        v["destinationLocal"] = json!(dest_local);
        let ok = self.ask(v, Some(PLAN_WAIT)).await;
        if ok {
            self.working();
        }
        ok
    }

    async fn approve_resume(
        &mut self,
        previous_app: &str,
        current_app: &str,
        next_steps: &[Step],
    ) -> bool {
        let shown: Vec<String> = next_steps
            .iter()
            .map(|s| {
                if s.say.is_empty() {
                    describe(s)
                } else {
                    s.say.clone()
                }
            })
            .take(MAX_STEPS_SHOWN)
            .collect();
        let (dest, dest_local) = planner_destination(&self.route, self.fixed_plan());
        let v = json!({
            "phase": "revalidate",
            "phaseLabel": "Focus changed",
            "text": "Focus changed. Review the updated plan before continuing.",
            "detail": format!("{previous_app} → {current_app}"),
            "steps": shown,
            "ask": true,
            "risky": false,
            "hint": "",
            "destination": dest,
            "destinationLocal": dest_local,
        });
        let ok = self.ask(v, Some(PLAN_WAIT)).await;
        if ok {
            self.working();
        }
        ok
    }

    async fn confirm(&mut self, text: &str, risky: bool) -> bool {
        let mut v = view(text, vec![], true, risky, None);
        v["phase"] = json!("confirm");
        v["phaseLabel"] = json!("Confirm step");
        let ok = self.ask(v, None).await;
        if ok {
            self.working();
        }
        ok
    }

    async fn exec(&mut self, a: &AgentAction, at: Option<(i32, i32)>) -> String {
        let ctrl = self.ctrl.clone();
        let pause = self.pause.clone();
        let running = move || !ctrl.is_cancelled() && !pause.is_paused();
        if !running() {
            return "Input interrupted.".into();
        }
        match a {
            AgentAction::Click { right, double, .. } => {
                let Some((x, y)) = at else {
                    return "No target point.".into();
                };
                // Temporarily make the HUD click-through so a click near the top never hits Orbit's own card.
                let _ct = ClickThroughGuard::new(self.shared.clone());
                let window = keys::grab_foreground();
                let source = self.foreground().await;
                let glide = running.clone();
                if tokio::task::spawn_blocking(move || input::glide(x, y, glide))
                    .await
                    .is_err()
                    || !running()
                {
                    return "Input interrupted.".into();
                }
                self.shared.send(Ev::FlashPointer); // brackets around the target, so the user sees where it will click
                tokio::time::sleep(Duration::from_millis(200)).await;
                if !running()
                    || self.password_at(x, y).await
                    || !self.capture_allowed().await
                    || self.foreground().await != source
                {
                    return "The click target could not be rechecked.".into();
                }
                let (right, count) = (*right, if *double { 2 } else { 1 });
                input_result(
                    tokio::task::spawn_blocking(move || {
                        input::click(x, y, right, count, || {
                            running() && keys::grab_foreground() == window
                        })
                    })
                    .await,
                )
            }
            AgentAction::Type { text } if self.fixed_plan() => {
                let Some(target) = self.editor else {
                    return "Input interrupted.".into();
                };
                let text = text.clone();
                input_result(
                    tokio::task::spawn_blocking(move || {
                        input::insert_notepad(target, &text, || {
                            running() && keys::grab_foreground() == target.0
                        })
                    })
                    .await,
                )
            }
            AgentAction::Type { text } => {
                let t = text.clone();
                let window = keys::grab_foreground();
                input_result(
                    tokio::task::spawn_blocking(move || {
                        input::type_text_if(&t, || running() && keys::grab_foreground() == window)
                    })
                    .await,
                )
            }
            AgentAction::Key { combo } => {
                let c = combo.clone();
                tokio::task::spawn_blocking(move || {
                    if running() {
                        input::press_key(&c)
                    } else {
                        Err("Input interrupted.".into())
                    }
                })
                .await
                .map(|r| r.err().unwrap_or_default())
                .unwrap_or_else(|_| "The input helper failed.".into())
            }
            AgentAction::Scroll { amount } => {
                let n = *amount;
                input_result(
                    tokio::task::spawn_blocking(move || {
                        if !running() {
                            return false;
                        }
                        input::scroll(n);
                        true
                    })
                    .await,
                )
            }
            AgentAction::OpenApp { .. } if self.fixed_plan() => {
                if self.shared.store.load_settings().excludes("notepad") {
                    return "That app is excluded in Privacy settings; Orbit cannot control or capture it.".into();
                }
                self.editor = tokio::task::spawn_blocking(move || {
                    input::open_blank_notepad(running, keys::grab_foreground)
                })
                .await
                .ok()
                .flatten();
                if self.editor.is_some() {
                    String::new()
                } else {
                    "Could not find a blank Notepad editor.".into()
                }
            }
            AgentAction::OpenApp { name } => {
                let name = name.clone();
                tokio::task::spawn_blocking(move || open_app(&name, running))
                    .await
                    .unwrap_or_else(|_| "The input helper failed.".into())
            }
            AgentAction::OpenUrl { url } => {
                if crate::sys::shell::open_url(url) {
                    String::new()
                } else {
                    "Could not open the website.".into()
                }
            }
            _ => String::new(),
        }
    }

    fn status(&mut self, _text: &str) {}

    fn progress(&mut self, p: &AgentProgress) {
        let paused = self.pause.is_paused();
        let mut view = progress_view(p, &self.task, paused);
        if !paused && !self.fixed_plan() && p.phase == RunPhase::Running && p.steps.is_empty() {
            view["phaseLabel"] = json!("Thinking");
        }
        self.shared.send(Ev::AgentRender(view));
    }
}

/// Start or the search panel, which takes the keyboard while it is open.
fn launcher(process: &str) -> bool {
    [
        "SearchHost",
        "StartMenuExperienceHost",
        "SearchApp",
        "ShellExperienceHost",
    ]
    .iter()
    .any(|p| p.eq_ignore_ascii_case(process))
}

fn front() -> String {
    input::foreground().map(|(p, _)| p).unwrap_or_default()
}

/// Polls `ok` until it holds or `limit` passes.
fn wait_for(limit: Duration, ok: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < limit {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    ok()
}

/// Opens an app the way a person does: Start, its name, Enter. "" when another app came to the front.
fn open_app(name: &str, running: impl Fn() -> bool) -> String {
    if !running() {
        return "Input interrupted.".into();
    }
    if let Err(e) = input::press_key("win") {
        return e;
    }
    // Type only once Start has the keyboard, or the name would land in the app behind it.
    if cfg!(windows) && !wait_for(Duration::from_secs(2), || launcher(&front())) {
        return "Start did not open.".into();
    }
    if cfg!(not(windows)) {
        std::thread::sleep(Duration::from_millis(700)); // the GNOME overview reports no app of its own
    }
    if !input::type_text_if(name, || running() && (!cfg!(windows) || launcher(&front()))) {
        return "Input interrupted.".into();
    }
    std::thread::sleep(Duration::from_millis(600)); // search results
    if !running() || (cfg!(windows) && !launcher(&front())) {
        return "Input interrupted.".into();
    }
    if let Err(e) = input::press_key("enter") {
        return e;
    }
    if cfg!(windows) && !wait_for(Duration::from_secs(8), || !launcher(&front())) {
        return "The app did not open.".into();
    }
    String::new()
}

fn input_result(result: Result<bool, tokio::task::JoinError>) -> String {
    match result {
        Ok(true) => String::new(),
        Ok(false) => "Input interrupted.".into(),
        Err(_) => "The input helper failed.".into(),
    }
}

/// Mean difference per byte under 1: a blinking caret or a cursor moves less than that on a 160 px picture.
fn same_picture(a: &[u8], b: &[u8]) -> bool {
    let diff: u64 = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    diff < a.len() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbit_core::settings::ProviderId;

    #[test]
    fn only_changes_to_active_control_settings_or_key_cancel_pending_work() {
        let cfg = Settings {
            agent_control: true,
            agent_provider: ProviderId::Custom,
            agent_model: "local".into(),
            custom_url: "http://localhost:1234/one".into(),
            ..Settings::default()
        };
        let active = || AgentState {
            route: Some(control_route(&cfg).unwrap()),
            ctrl: Some(CancellationToken::new()),
            ..Default::default()
        };
        let mut agent = active();
        let mut next = cfg.clone();
        next.provider = ProviderId::Openai;
        agent.settings_saved(&next);
        agent.key_updated("openai");
        assert!(!agent.ctrl.as_ref().unwrap().is_cancelled());
        next.custom_url = "http://localhost:1234/two".into();
        agent.settings_saved(&next);
        agent.settings_saved(&cfg);
        assert!(agent.ctrl.as_ref().unwrap().is_cancelled());
        assert!(agent.route_changed);

        let mut agent = active();
        agent.key_updated("custom");
        assert!(agent.ctrl.as_ref().unwrap().is_cancelled());
        let mut agent = active();
        agent.settings_saved(&Settings {
            agent_control: false,
            ..cfg.clone()
        });
        assert!(agent.ctrl.as_ref().unwrap().is_cancelled());
    }

    #[test]
    fn a_caret_blink_counts_as_settled_and_a_new_window_does_not() {
        let still = vec![200u8; 160 * 90 * 4];
        let mut caret = still.clone();
        caret[1000..1004].copy_from_slice(&[0, 0, 0, 255]);
        assert!(same_picture(&still, &caret));
        let other = vec![30u8; still.len()];
        assert!(!same_picture(&still, &other));
    }

    #[test]
    fn ipc_command_parser_accepts_only_known_agent_channels() {
        assert_eq!(
            parse_agent_cmd(&json!({"ch": "agent-pause"})),
            Some(AgentCmd::Pause)
        );
        assert_eq!(
            parse_agent_cmd(&json!({"ch": "agent-resume"})),
            Some(AgentCmd::Resume)
        );
        assert_eq!(
            parse_agent_cmd(&json!({"ch": "agent-approve"})),
            Some(AgentCmd::Approve)
        );
        assert_eq!(
            parse_agent_cmd(&json!({"ch": "agent-cancel"})),
            Some(AgentCmd::Cancel)
        );
        assert_eq!(parse_agent_cmd(&json!({"ch": "agent-exec"})), None);
        assert_eq!(parse_agent_cmd(&json!({})), None);
    }

    #[test]
    fn progress_view_serializes_phase_and_last_confirmed_safely() {
        let p = AgentProgress {
            phase: RunPhase::Running,
            task: "Open Notepad".into(),
            current_step: 2,
            max_steps: MAX_STEPS,
            observation: ObservationMode::Accessibility,
            active_app: Some("notepad".into()),
            detail: Some("Type text".into()),
            last_confirmed: Some(orbit_core::agent::ConfirmedStep {
                step: 1,
                kind: "open app".into(),
                summary: "Opening Notepad".into(),
            }),
            steps: vec![orbit_core::agent::StepProgress {
                index: 1,
                label: "Opening Notepad".into(),
                state: "confirmed",
            }],
            risky: false,
        };
        let v = progress_view(&p, "Open Notepad", true);
        assert_eq!(v["phase"], "paused");
        assert_eq!(v["phaseLabel"], "Paused");
        assert_eq!(v["paused"], true);
        assert_eq!(v["observation"], "Accessibility");
        assert_eq!(v["step"], 2);
        assert_eq!(v["maxSteps"], MAX_STEPS);
        assert_eq!(v["lastConfirmed"]["step"], 1);
        assert_eq!(v["stepItems"][0]["state"], "confirmed");
    }

    #[test]
    fn destination_fields_and_key_change_check_cover_every_route_kind() {
        let gemini = ControlRoute {
            provider: ProviderId::Gemini,
            model: "gemini-flash-lite-latest".into(),
            endpoint: String::new(),
        };
        let (label, local) = destination_fields(&gemini);
        assert_eq!(
            label,
            "Google Gemini · gemini-flash-lite-latest · generativelanguage.googleapis.com"
        );
        assert!(!local);

        let ollama = ControlRoute {
            provider: ProviderId::Ollama,
            model: "qwen3-vl:4b".into(),
            endpoint: String::new(),
        };
        let (label, local) = destination_fields(&ollama);
        assert_eq!(label, "Ollama (local) · qwen3-vl:4b · 127.0.0.1:11434");
        assert!(local);

        let custom = ControlRoute {
            provider: ProviderId::Custom,
            model: "local-m".into(),
            endpoint: "http://192.168.1.5:1234/secret/v1".into(),
        };
        let (label, local) = destination_fields(&custom);
        assert_eq!(label, "Custom · local-m · 192.168.1.5:1234");
        assert!(!label.contains("/secret"));
        assert!(!local);

        assert_eq!(
            current_route_checked(Ok(gemini.clone()), Some("k1"), Some("k1")),
            Ok(gemini.clone())
        );
        assert_eq!(
            current_route_checked(Ok(gemini.clone()), Some("k1"), Some("k2")).unwrap_err(),
            ROUTE_CHANGED
        );
        assert_eq!(
            current_route_checked(Ok(gemini), Some("k1"), None).unwrap_err(),
            ROUTE_CHANGED
        );
        assert_eq!(
            current_route_checked(Err("bad"), None, None).unwrap_err(),
            ROUTE_CHANGED
        );
    }
}
