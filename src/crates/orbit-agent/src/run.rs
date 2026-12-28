//! Runs one task: accessibility/screenshot, model, confirm, act, verify, recover, repeat. Always returns; every way of
//! ending is a status. Everything the loop touches is injected, so tests run it without a screen, a model or a window.
use async_trait::async_trait;
use orbit_core::agent::{
    describe, foreground_changed, format_with_last_confirmed, grid_to_screen, guard,
    reconcile_target, side_effect_key, step_summary, stuck, verify_step, AgentAction,
    AgentProgress, Answer, ConfirmedStep, ControlSnapshot, Foreground, ObservationMode, Rect,
    RunPhase, Step, StepProgress, TargetMatch, UiObservation, VerifyOutcome, MAX_REPEATS,
    MAX_STEPS,
};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// Host-side handle to pause or resume an active computer-control run.
#[derive(Clone)]
pub struct PauseControl {
    tx: watch::Sender<bool>,
}

/// Loop-side receiver for pause/resume signals.
pub struct PauseReceiver {
    rx: watch::Receiver<bool>,
}

impl PauseControl {
    pub fn new() -> (Self, PauseReceiver) {
        let (tx, rx) = watch::channel(false);
        (Self { tx }, PauseReceiver { rx })
    }

    pub fn pause(&self) {
        let _ = self.tx.send(true);
    }

    pub fn resume(&self) {
        let _ = self.tx.send(false);
    }

    pub fn toggle(&self) -> bool {
        let next = !self.is_paused();
        let _ = self.tx.send(next);
        next
    }

    pub fn is_paused(&self) -> bool {
        *self.tx.borrow()
    }
}

impl PauseReceiver {
    // A complete pause/resume can occur during an await. The final bool alone loses it.
    fn pending(&self) -> bool {
        self.is_paused() || self.rx.has_changed().unwrap_or(false)
    }

    pub fn is_paused(&self) -> bool {
        *self.rx.borrow()
    }

    async fn wait_until_resumed(&mut self, cancel: &CancellationToken) -> bool {
        while *self.rx.borrow_and_update() {
            tokio::select! {
                _ = cancel.cancelled() => return false,
                changed = self.rx.changed() => {
                    if changed.is_err() {
                        return false;
                    }
                }
            }
        }
        !cancel.is_cancelled()
    }
}

#[async_trait]
pub trait AgentDeps: Send {
    /// The main display as a picture shrunk for the model, with the display's rectangle in physical pixels.
    async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)>;
    /// The next steps, from what the loop could see.
    async fn next(&mut self, view: View<'_>, history: &[String]) -> Result<Answer, String>;
    /// The front app's controls as lines (see `controls_text`) and the display they are placed on. None: send a picture.
    async fn controls(&mut self) -> Option<(String, Rect)> {
        None
    }
    /// Structured snapshot of the front app's accessible controls (preferred over `controls`).
    async fn controls_snapshot(&mut self) -> Option<ControlSnapshot> {
        None
    }
    /// Lightweight pre/post-step state observation. When `expected_typed` is Some, checks field containment locally.
    async fn observe(&mut self, _expected_typed: Option<&str>) -> UiObservation {
        UiObservation::default()
    }
    /// A fixed plan cannot be regenerated after an interrupted or failed step.
    fn fixed_plan(&self) -> bool {
        false
    }
    /// Whether the selected control model accepts screenshots.
    fn can_see_screen(&self) -> bool {
        true
    }
    /// A response or approval may arrive after the control route was revoked.
    fn route_is_current(&self) -> bool {
        true
    }
    /// Whether falling back to a screen capture is allowed right now.
    async fn capture_allowed(&mut self) -> bool {
        true
    }
    /// Whether the given foreground program is excluded by Privacy settings.
    async fn is_excluded(&mut self, _fg: &Foreground) -> bool {
        false
    }
    /// After a step: wait until the screen has settled, at most `max`.
    async fn settle(&mut self, max: Duration) {
        tokio::time::sleep(max).await;
    }
    /// After a step: lets hosts avoid screenshot polling when the turn used accessibility controls only.
    async fn settle_for(&mut self, max: Duration, _used_screen: bool) {
        self.settle(max).await;
    }
    async fn foreground(&mut self) -> Option<Foreground>;
    async fn password_at(&mut self, x: i32, y: i32) -> bool;
    async fn password_focused(&mut self) -> bool;
    /// Asked once, with the first answer's steps, before anything runs.
    async fn approve_plan(&mut self, first: &[Step]) -> bool;
    /// Asked after resuming from a pause when focus moved to a different app.
    async fn approve_resume(
        &mut self,
        _previous_app: &str,
        _current_app: &str,
        next_steps: &[Step],
    ) -> bool {
        self.approve_plan(next_steps).await
    }
    /// Only called for a step the model marks irreversible (and for repeating typed text or confirmed side effects).
    async fn confirm(&mut self, text: &str, risky: bool) -> bool;
    /// "" = done, otherwise why not.
    async fn exec(&mut self, action: &AgentAction, at: Option<(i32, i32)>) -> String;
    fn status(&mut self, text: &str);
    fn progress(&mut self, _progress: &AgentProgress) {}
}

/// What goes with a request: nothing (the first one), the front app's controls as text, or a screenshot.
#[derive(Debug, Clone, Copy)]
pub enum View<'a> {
    Text,
    Controls(&'a str),
    Picture(&'a [u8]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStatus {
    Done,
    Failed,
    Stopped,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentResult {
    pub status: AgentStatus,
    pub message: String,
    pub last_confirmed: Option<ConfirmedStep>,
}

fn result(status: AgentStatus, message: &str) -> AgentResult {
    AgentResult {
        status,
        message: message.into(),
        last_confirmed: None,
    }
}

fn result_with_last(
    status: AgentStatus,
    message: &str,
    last: Option<&ConfirmedStep>,
) -> AgentResult {
    let text = if status == AgentStatus::Done {
        message.to_string()
    } else {
        format_with_last_confirmed(message, last)
    };
    AgentResult {
        status,
        message: text,
        last_confirmed: last.cloned(),
    }
}

/// What the model is told about a finished step. Never the typed text, which may be private.
fn history_line(a: &AgentAction) -> String {
    match a {
        AgentAction::Click { right, double, .. } => (if *double {
            "double-clicked"
        } else if *right {
            "right-clicked"
        } else {
            "clicked"
        })
        .into(),
        AgentAction::Type { .. } => "typed text".into(),
        AgentAction::Key { combo } => format!("pressed {combo}"),
        AgentAction::Scroll { amount } => (if *amount > 0 {
            "scrolled down"
        } else {
            "scrolled up"
        })
        .into(),
        AgentAction::OpenApp { name } => format!("opened {name}"),
        AgentAction::OpenUrl { .. } => "opened the website".into(),
        _ => String::new(),
    }
}

struct ProgressCtx<'a> {
    current_step: usize,
    observation: ObservationMode,
    active_fg: &'a Foreground,
    last_confirmed: Option<&'a ConfirmedStep>,
}

fn emit_progress(
    deps: &mut dyn AgentDeps,
    ctx: &ProgressCtx<'_>,
    phase: RunPhase,
    detail: Option<String>,
    steps: Vec<StepProgress>,
    risky: bool,
) {
    deps.progress(&AgentProgress {
        phase,
        task: String::new(),
        current_step: ctx.current_step,
        max_steps: MAX_STEPS,
        observation: ctx.observation,
        active_app: Some(ctx.active_fg.process.clone()),
        detail,
        last_confirmed: ctx.last_confirmed.cloned(),
        steps,
        risky,
    });
}

fn plan_progress_items(
    steps: &[Step],
    verified: &[usize],
    active_idx: Option<usize>,
    state: &'static str,
) -> Vec<StepProgress> {
    steps
        .iter()
        .enumerate()
        .filter(|(_, s)| !ends(&s.action))
        .map(|(i, s)| StepProgress {
            index: i + 1,
            label: step_summary(s),
            state: if active_idx == Some(i) {
                state
            } else if verified.contains(&i) {
                "confirmed"
            } else if active_idx.is_some_and(|a| i < a) {
                "unverified"
            } else {
                "pending"
            },
        })
        .collect()
}

enum PauseOutcome {
    Continue,
    Cancelled,
    FocusChanged {
        previous: String,
        current: Foreground,
    },
    Refused(String),
}

async fn wait_if_paused(
    deps: &mut dyn AgentDeps,
    cancel: &CancellationToken,
    pause: &mut Option<&mut PauseReceiver>,
    active_fg: &Foreground,
    current_step: usize,
    observation: ObservationMode,
    last_confirmed: Option<&ConfirmedStep>,
) -> PauseOutcome {
    let Some(rx) = pause.as_deref_mut() else {
        return if cancel.is_cancelled() {
            PauseOutcome::Cancelled
        } else {
            PauseOutcome::Continue
        };
    };
    if !rx.pending() {
        return if cancel.is_cancelled() {
            PauseOutcome::Cancelled
        } else {
            PauseOutcome::Continue
        };
    }
    if rx.is_paused() {
        emit_progress(
            deps,
            &ProgressCtx {
                current_step,
                observation,
                active_fg,
                last_confirmed,
            },
            RunPhase::Paused,
            Some("Computer control paused.".into()),
            vec![],
            false,
        );
    }
    if !rx.wait_until_resumed(cancel).await {
        return PauseOutcome::Cancelled;
    }
    let Some(fg) = deps.foreground().await else {
        return PauseOutcome::Refused("Could not tell which app is in front.".into());
    };
    if cancel.is_cancelled() {
        return PauseOutcome::Cancelled;
    }
    if deps.is_excluded(&fg).await {
        return PauseOutcome::Refused(
            "That app is excluded in Privacy settings; Orbit cannot control or capture it.".into(),
        );
    }
    if fg.unreadable {
        return PauseOutcome::Refused(
            "That app runs as administrator or is protected; Orbit cannot control it.".into(),
        );
    }
    if foreground_changed(active_fg, &fg) {
        return PauseOutcome::FocusChanged {
            previous: active_fg.process.clone(),
            current: fg,
        };
    }
    PauseOutcome::Continue
}

pub async fn run_agent(
    deps: &mut dyn AgentDeps,
    cancel: &CancellationToken,
    settle: Duration,
) -> AgentResult {
    run_agent_with_control(deps, cancel, None, settle).await
}

pub async fn run_agent_with_control(
    deps: &mut dyn AgentDeps,
    cancel: &CancellationToken,
    mut pause: Option<&mut PauseReceiver>,
    settle: Duration,
) -> AgentResult {
    let stopped =
        |last: Option<&ConfirmedStep>| result_with_last(AgentStatus::Stopped, "Stopped.", last);
    if cancel.is_cancelled() {
        return stopped(None);
    }
    let start = deps.foreground().await;
    if cancel.is_cancelled() {
        return stopped(None);
    }
    let Some(start) = start else {
        return result(
            AgentStatus::Refused,
            "Could not tell which app is in front.",
        );
    };
    if deps.is_excluded(&start).await {
        return result(
            AgentStatus::Refused,
            "That app is excluded in Privacy settings; Orbit cannot control or capture it.",
        );
    }
    if start.unreadable {
        return result(
            AgentStatus::Refused,
            "That app runs as administrator or is protected; Orbit cannot control it.",
        );
    }

    let mut active_fg = start;
    let mut history: Vec<String> = vec![];
    let mut typed: HashSet<String> = HashSet::new(); // texts already typed in this run; typing one again is asked about
    let mut attempted_effects: HashSet<String> = HashSet::new();
    let mut confirmed: Vec<ConfirmedStep> = vec![];
    let mut actions: Vec<AgentAction> = vec![];
    let mut approved = false;
    let mut needs_resume_revalidation = false;
    let mut previous_app: Option<String> = None;
    let mut consecutive_failures = 0usize;
    let mut last_failure: Option<String> = None;
    let mut observation_mode = ObservationMode::None;
    // How much the next request shows: 0 nothing (opening an app or a website needs no picture), 1 the front app's
    // controls as text, 2 a screenshot. Asking to look moves up one; after steps run, the next request starts at 1.
    let mut look = 0u8;

    macro_rules! check {
        () => {
            if cancel.is_cancelled() {
                return stopped(confirmed.last());
            }
        };
    }

    // Requests that run nothing (asking to look, a click after another step) count too, so a run always ends.
    'requests: for _ in 0..MAX_STEPS * 2 {
        if actions.len() >= MAX_STEPS {
            break;
        }
        match wait_if_paused(
            deps,
            cancel,
            &mut pause,
            &active_fg,
            actions.len(),
            observation_mode,
            confirmed.last(),
        )
        .await
        {
            PauseOutcome::Continue => {}
            PauseOutcome::Cancelled => return stopped(confirmed.last()),
            PauseOutcome::Refused(reason) => {
                return result_with_last(AgentStatus::Refused, &reason, confirmed.last());
            }
            PauseOutcome::FocusChanged { previous, current } => {
                previous_app = Some(previous);
                active_fg = current;
                needs_resume_revalidation = true;
                approved = false;
                look = 1;
                history
                    .push("paused and foreground app changed; rechecking before continuing".into());
            }
        }

        let t = Instant::now();
        if look > 0 && deps.fixed_plan() {
            return result_with_last(
                AgentStatus::Failed,
                last_failure.as_deref().unwrap_or("Input interrupted."),
                confirmed.last(),
            );
        }
        let mut current_snapshot: Option<ControlSnapshot> = None;
        let mut listed: Option<(String, Rect)> = None;
        let mut shot: Option<(Vec<u8>, Rect)> = None;
        let mut used_screen = false;

        if look >= 1 {
            let fg_now = deps.foreground().await;
            check!();
            let Some(fg_now) = fg_now else {
                return result_with_last(
                    AgentStatus::Refused,
                    "Could not tell which app is in front.",
                    confirmed.last(),
                );
            };
            if deps.is_excluded(&fg_now).await {
                return result_with_last(
                    AgentStatus::Refused,
                    "That app is excluded in Privacy settings; Orbit cannot control or capture it.",
                    confirmed.last(),
                );
            }
            if fg_now.unreadable {
                return result_with_last(
                    AgentStatus::Refused,
                    "That app runs as administrator or is protected; Orbit cannot control it.",
                    confirmed.last(),
                );
            }
            active_fg = fg_now;
        }

        if look == 1 {
            deps.status("Looking at the screen");
            if let Some(snap) = deps.controls_snapshot().await {
                check!();
                if let Some(text) = snap.text() {
                    listed = Some((text, snap.screen));
                    current_snapshot = Some(snap);
                    observation_mode = ObservationMode::Accessibility;
                }
            } else {
                check!();
                let c = deps.controls().await;
                check!();
                if c.is_some() {
                    observation_mode = ObservationMode::Accessibility;
                }
                listed = c;
            }
        }

        if look == 2 || (look == 1 && listed.is_none()) {
            if !deps.can_see_screen() {
                return result_with_last(
                    AgentStatus::Refused,
                    orbit_core::control_model::NO_VISION,
                    confirmed.last(),
                );
            }
            let fg_now = deps.foreground().await;
            check!();
            let Some(fg_now) = fg_now else {
                return result_with_last(
                    AgentStatus::Refused,
                    "Could not tell which app is in front.",
                    confirmed.last(),
                );
            };
            if deps.is_excluded(&fg_now).await {
                return result_with_last(
                    AgentStatus::Refused,
                    "That app is excluded in Privacy settings; Orbit cannot control or capture it.",
                    confirmed.last(),
                );
            }
            if fg_now.unreadable {
                return result_with_last(
                    AgentStatus::Refused,
                    "That app runs as administrator or is protected; Orbit cannot control it.",
                    confirmed.last(),
                );
            }
            if !deps.capture_allowed().await {
                return result_with_last(
                    AgentStatus::Refused,
                    "Accessibility controls are unavailable and screen capture is not permitted.",
                    confirmed.last(),
                );
            }
            check!();
            deps.status("Looking at the screen");
            let mut got = deps.shoot().await;
            check!();
            if got.is_none() {
                // A capture can fail for a moment while the screen changes: one more try before giving up.
                tokio::time::sleep(Duration::from_millis(150)).await;
                check!();
                if !deps.capture_allowed().await {
                    return result_with_last(
                        AgentStatus::Refused,
                        "Screen capture is not permitted.",
                        confirmed.last(),
                    );
                }
                check!();
                got = deps.shoot().await;
                check!();
            }
            let Some(got) = got else {
                return result_with_last(
                    AgentStatus::Failed,
                    "Could not capture the screen.",
                    confirmed.last(),
                );
            };
            look = 2;
            used_screen = true;
            observation_mode = ObservationMode::Screen;
            shot = Some(got);
        }
        // Discard an observation if its source changed while the worker was busy.
        if pause.as_deref().is_some_and(PauseReceiver::pending) {
            continue;
        }
        if look > 0 {
            let fg = deps.foreground().await;
            check!();
            let Some(fg) = fg else {
                return result_with_last(
                    AgentStatus::Refused,
                    "Could not tell which app is in front.",
                    confirmed.last(),
                );
            };
            if fg.unreadable || foreground_changed(&active_fg, &fg) || deps.is_excluded(&fg).await {
                return result_with_last(
                    AgentStatus::Refused,
                    "The foreground app changed or is protected.",
                    confirmed.last(),
                );
            }
            check!();
        }
        let look_ms = t.elapsed().as_millis();
        // The display the points of this answer are on.
        let bounds = match (&shot, &listed) {
            (Some((_, b)), _) | (None, Some((_, b))) => Some(*b),
            _ => None,
        };
        let view = match (&shot, &listed) {
            (Some((png, _)), _) => View::Picture(png),
            (None, Some((text, _))) => View::Controls(text),
            _ => View::Text,
        };
        let kind_seen = match view {
            View::Text => "text",
            View::Controls(_) => "controls",
            View::Picture(_) => "picture",
        };

        emit_progress(
            deps,
            &ProgressCtx {
                current_step: actions.len(),
                observation: observation_mode,
                active_fg: &active_fg,
                last_confirmed: confirmed.last(),
            },
            if consecutive_failures > 0 {
                RunPhase::Rechecking
            } else {
                RunPhase::Running
            },
            last_failure.clone(),
            vec![],
            false,
        );
        deps.status("Thinking");
        let t = Instant::now();
        let next = deps.next(view, &history).await;
        let model_ms = t.elapsed().as_millis();
        println!("agent request view={kind_seen} look_ms={look_ms} model_ms={model_ms}");
        let answer = match next {
            Ok(a) => a,
            Err(e) => {
                check!();
                let msg = if let Some(prev) = last_failure.as_deref() {
                    prev
                } else if e.is_empty() {
                    "The model request failed."
                } else {
                    &e
                };
                return result_with_last(AgentStatus::Failed, msg, confirmed.last());
            }
        };
        check!();
        let had_picture = bounds.is_some();
        if pause.as_deref().is_some_and(PauseReceiver::pending) {
            continue;
        }
        if answer.steps.is_empty() {
            look = (look + 1).min(2); // it asked to see more
            continue;
        }
        look = 1; // after these steps, a fresh look first

        let mut verified = Vec::new();
        if !approved || needs_resume_revalidation {
            let shown: Vec<Step> = answer
                .steps
                .iter()
                .filter(|s| !ends(&s.action))
                .cloned()
                .collect();
            if !shown.is_empty() {
                println!("agent asking");
                let t = Instant::now();
                let ok = if needs_resume_revalidation {
                    let prev = previous_app.as_deref().unwrap_or("");
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::RevalidateFocus,
                        Some(format!("{prev} → {}", active_fg.process)),
                        plan_progress_items(&shown, &verified, None, "pending"),
                        false,
                    );
                    deps.approve_resume(prev, &active_fg.process, &shown).await
                } else {
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::ReviewPlan,
                        None,
                        plan_progress_items(&shown, &verified, None, "pending"),
                        false,
                    );
                    deps.approve_plan(&shown).await
                };
                println!("agent ask_ms={}", t.elapsed().as_millis());
                check!();
                if !ok {
                    return result_with_last(
                        AgentStatus::Stopped,
                        "Plan not approved.",
                        confirmed.last(),
                    );
                }
                approved = true;
                needs_resume_revalidation = false;
                previous_app = None;
            }
        }

        for (i, step) in answer.steps.iter().enumerate() {
            match wait_if_paused(
                deps,
                cancel,
                &mut pause,
                &active_fg,
                actions.len(),
                observation_mode,
                confirmed.last(),
            )
            .await
            {
                PauseOutcome::Continue => {}
                PauseOutcome::Cancelled => return stopped(confirmed.last()),
                PauseOutcome::Refused(reason) => {
                    return result_with_last(AgentStatus::Refused, &reason, confirmed.last());
                }
                PauseOutcome::FocusChanged { previous, current } => {
                    previous_app = Some(previous);
                    active_fg = current;
                    needs_resume_revalidation = true;
                    approved = false;
                    look = 1;
                    history.push(
                        "paused and foreground app changed; rechecking before continuing".into(),
                    );
                    break;
                }
            }

            let a = step.action.clone();
            match &a {
                // "Done" before anything ran and without a picture or controls is a guess: look first.
                AgentAction::Done { .. } if actions.is_empty() && !had_picture => break,
                AgentAction::Done { summary } => {
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::Done,
                        Some(summary.clone()),
                        vec![],
                        false,
                    );
                    return AgentResult {
                        status: AgentStatus::Done,
                        message: summary.clone(),
                        last_confirmed: confirmed.last().cloned(),
                    };
                }
                AgentAction::Fail { reason } => {
                    return result_with_last(AgentStatus::Failed, reason, confirmed.last());
                }
                // A point is only right on the picture or controls it was read from: after any step, look again first.
                AgentAction::Click { .. } if i > 0 || !had_picture => break,
                _ => {}
            }
            let n = actions.len();
            actions.push(a.clone());
            if stuck(&actions, MAX_REPEATS) {
                return result_with_last(
                    AgentStatus::Stopped,
                    "The same step kept repeating, so Orbit stopped.",
                    confirmed.last(),
                );
            }

            // The plan was approved once; steps then run on their own. Risky steps, repeated typed text and
            // already-confirmed side effects always ask again. Esc stops any time.
            if step.risky {
                println!("agent asking");
                emit_progress(
                    deps,
                    &ProgressCtx {
                        current_step: actions.len(),
                        observation: observation_mode,
                        active_fg: &active_fg,
                        last_confirmed: confirmed.last(),
                    },
                    RunPhase::ConfirmStep,
                    Some(describe(step)),
                    plan_progress_items(&answer.steps, &verified, Some(i), "active"),
                    true,
                );
                let go = deps.confirm(&describe(step), true).await;
                check!();
                if !go {
                    return stopped(confirmed.last());
                }
            }

            if let AgentAction::Type { text } = &a {
                if typed.contains(text) {
                    println!("agent asking");
                    let prompt = "It is about to type the same text again. Go?";
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::ConfirmStep,
                        Some(prompt.into()),
                        plan_progress_items(&answer.steps, &verified, Some(i), "active"),
                        true,
                    );
                    let go = deps.confirm(prompt, true).await;
                    check!();
                    if !go {
                        return stopped(confirmed.last());
                    }
                }
            }

            if let Some(effect_key) = side_effect_key(&a) {
                if attempted_effects.contains(&effect_key) {
                    println!("agent asking");
                    let prompt = "That action was already attempted. Run it again?";
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::ConfirmStep,
                        Some(prompt.into()),
                        plan_progress_items(&answer.steps, &verified, Some(i), "active"),
                        true,
                    );
                    let go = deps.confirm(prompt, true).await;
                    check!();
                    if !go {
                        return stopped(confirmed.last());
                    }
                }
            }

            check!();
            if pause.as_deref().is_some_and(PauseReceiver::pending) {
                actions.pop();
                continue 'requests;
            }
            let before_obs = deps.observe(None).await;
            check!();
            let t = Instant::now();
            let mut at = match (&a, bounds) {
                (AgentAction::Click { x, y, .. }, Some(b)) => Some(grid_to_screen(*x, *y, b)),
                _ => None,
            };

            // Before clicking a control identified via accessibility, verify it did not move or disappear.
            if let (AgentAction::Click { x, y, .. }, Some(snap), Some(planned_at)) =
                (&a, &current_snapshot, at)
            {
                let target = match snap.control_at(*x, *y) {
                    Some(planned) => {
                        let live = deps.controls_snapshot().await;
                        check!();
                        live.map(|s| reconcile_target(&planned, planned_at, &s))
                    }
                    None => None,
                };
                let reason = match target {
                    Some(TargetMatch::Stationary(pt)) => {
                        at = Some(pt);
                        None
                    }
                    Some(TargetMatch::Moved { .. }) => Some("The target moved before clicking."),
                    Some(TargetMatch::Missing { .. }) => {
                        Some("The target disappeared before clicking.")
                    }
                    None => Some("The click target could not be rechecked."),
                };
                if let Some(reason) = reason {
                    consecutive_failures += 1;
                    let msg = format!("Step {} (click): {reason}", n + 1);
                    if consecutive_failures >= MAX_REPEATS || actions.len() >= MAX_STEPS {
                        return result_with_last(AgentStatus::Failed, &msg, confirmed.last());
                    }
                    history.push(format!("{reason} Rechecking controls."));
                    last_failure = Some(msg.clone());
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::Rechecking,
                        Some(msg),
                        plan_progress_items(&answer.steps, &verified, Some(i), "retrying"),
                        false,
                    );
                    look = 1;
                    break;
                }
            }

            let password = match (&a, at) {
                (AgentAction::Click { .. }, Some((x, y))) => deps.password_at(x, y).await,
                (AgentAction::Type { .. }, _) => deps.password_focused().await,
                _ => false,
            };
            check!();

            let fg = deps.foreground().await;
            check!();
            if let Some(fg_ref) = fg.as_ref() {
                if deps.is_excluded(fg_ref).await {
                    return result_with_last(
                        AgentStatus::Refused,
                        &format!(
                            "Step {} ({}): That app is excluded in Privacy settings; Orbit cannot control or capture it.",
                            n + 1,
                            kind(&a)
                        ),
                        confirmed.last(),
                    );
                }
            }
            if let Err(reason) = guard(fg.as_ref(), password, &a) {
                return result_with_last(
                    AgentStatus::Refused,
                    &format!("Step {} ({}): {reason}", n + 1, kind(&a)),
                    confirmed.last(),
                );
            }
            check!();
            if pause.as_deref().is_some_and(PauseReceiver::pending) {
                actions.pop(); // This step never ran. Revalidate before planning another.
                continue 'requests;
            }
            if fg
                .as_ref()
                .is_some_and(|now| foreground_changed(&active_fg, now))
            {
                return result_with_last(
                    AgentStatus::Refused,
                    "The foreground app changed before the step.",
                    confirmed.last(),
                );
            }
            let guard_ms = t.elapsed().as_millis();

            let summary = step_summary(step);
            emit_progress(
                deps,
                &ProgressCtx {
                    current_step: actions.len(),
                    observation: observation_mode,
                    active_fg: &active_fg,
                    last_confirmed: confirmed.last(),
                },
                RunPhase::Running,
                Some(summary.clone()),
                plan_progress_items(&answer.steps, &verified, Some(i), "active"),
                false,
            );
            deps.status(&summary);
            let t = Instant::now();
            check!();
            if !deps.route_is_current() {
                return result_with_last(
                    AgentStatus::Stopped,
                    orbit_core::control_model::ROUTE_CHANGED,
                    confirmed.last(),
                );
            }
            check!();
            let why = deps.exec(&a, at).await;
            // Durations only, never the text or the picture.
            println!(
                "agent step={} kind={} guard_ms={guard_ms} exec_ms={}",
                n + 1,
                kind(&a),
                t.elapsed().as_millis()
            );
            check!();
            if !why.is_empty() {
                let _ = deps.observe(None).await;
                check!();
                consecutive_failures += 1;
                let msg = format!("Step {} ({}): {why}", n + 1, kind(&a));
                if consecutive_failures >= MAX_REPEATS || actions.len() >= MAX_STEPS {
                    return result_with_last(AgentStatus::Failed, &msg, confirmed.last());
                }
                last_failure = Some(msg.clone());
                history.push(format!(
                    "step {} ({}) failed: {why}; rechecking state",
                    n + 1,
                    kind(&a)
                ));
                emit_progress(
                    deps,
                    &ProgressCtx {
                        current_step: actions.len(),
                        observation: observation_mode,
                        active_fg: &active_fg,
                        last_confirmed: confirmed.last(),
                    },
                    RunPhase::Rechecking,
                    Some(msg),
                    plan_progress_items(&answer.steps, &verified, Some(i), "retrying"),
                    false,
                );
                look = 1;
                break;
            }

            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = deps.settle_for(settle, used_screen) => {}
            }
            check!();

            let expected_typed = match &a {
                AgentAction::Type { text } => Some(text.as_str()),
                _ => None,
            };
            let after_obs = deps.observe(expected_typed).await;
            check!();
            if let Some(fg_after) = after_obs
                .foreground
                .clone()
                .filter(|_| !pause.as_deref().is_some_and(PauseReceiver::pending))
            {
                active_fg = fg_after;
            }
            // Even if verification is inconclusive, input may have reached the field.
            if let AgentAction::Type { text } = &a {
                typed.insert(text.clone());
            }
            if let Some(effect_key) = side_effect_key(&a) {
                attempted_effects.insert(effect_key);
            }
            match verify_step(&a, &before_obs, &after_obs) {
                VerifyOutcome::Confirmed => {
                    consecutive_failures = 0;
                    last_failure = None;
                    verified.push(i);
                    confirmed.push(ConfirmedStep {
                        step: n + 1,
                        kind: kind(&a).into(),
                        summary: summary.clone(),
                    });
                    history.push(
                        if step.say.is_empty()
                            || matches!(a, AgentAction::Type { .. } | AgentAction::OpenUrl { .. })
                        {
                            format!("{} — verified", history_line(&a))
                        } else {
                            format!("{} ({} — verified)", step.say, history_line(&a))
                        },
                    );
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::Running,
                        Some(summary),
                        plan_progress_items(&answer.steps, &verified, Some(i + 1), "pending"),
                        false,
                    );
                }
                VerifyOutcome::Unverified
                    if deps.fixed_plan() && matches!(a, AgentAction::Type { .. }) =>
                {
                    return result_with_last(
                        AgentStatus::Failed,
                        "Could not verify the typed text.",
                        confirmed.last(),
                    );
                }
                VerifyOutcome::Unverified => {
                    consecutive_failures = 0;
                    last_failure = None;
                    // What was meant, so the model can tell the task is done and not repeat it.
                    history.push(
                        if step.say.is_empty()
                            || matches!(a, AgentAction::Type { .. } | AgentAction::OpenUrl { .. })
                        {
                            history_line(&a)
                        } else {
                            format!("{} ({})", step.say, history_line(&a))
                        },
                    );
                }
                VerifyOutcome::NoEffect(reason) => {
                    consecutive_failures += 1;
                    let msg = format!("Step {} ({}): {reason}", n + 1, kind(&a));
                    if consecutive_failures >= MAX_REPEATS || actions.len() >= MAX_STEPS {
                        return result_with_last(AgentStatus::Failed, &msg, confirmed.last());
                    }
                    last_failure = Some(msg.clone());
                    history.push(format!(
                        "step {} ({}) had no verified effect: {reason}; rechecking state",
                        n + 1,
                        kind(&a)
                    ));
                    emit_progress(
                        deps,
                        &ProgressCtx {
                            current_step: actions.len(),
                            observation: observation_mode,
                            active_fg: &active_fg,
                            last_confirmed: confirmed.last(),
                        },
                        RunPhase::Rechecking,
                        Some(msg),
                        plan_progress_items(&answer.steps, &verified, Some(i), "retrying"),
                        false,
                    );
                    look = 1;
                    break;
                }
            }
            if actions.len() >= MAX_STEPS {
                break;
            }
        }
    }
    result_with_last(
        AgentStatus::Failed,
        &format!("Gave up after {MAX_STEPS} steps."),
        confirmed.last(),
    )
}

fn ends(a: &AgentAction) -> bool {
    matches!(a, AgentAction::Done { .. } | AgentAction::Fail { .. })
}

fn kind(a: &AgentAction) -> &'static str {
    match a {
        AgentAction::Click { .. } => "click",
        AgentAction::Type { .. } => "type",
        AgentAction::Key { .. } => "key",
        AgentAction::Scroll { .. } => "scroll",
        AgentAction::OpenApp { .. } => "open app",
        AgentAction::OpenUrl { .. } => "open website",
        AgentAction::Done { .. } => "done",
        AgentAction::Fail { .. } => "fail",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct Mock {
        steps: VecDeque<Step>,
        fg: Option<Foreground>,
        password: bool,
        password_on_confirm: bool,
        switch_on_confirm: bool,
        approve: bool,
        confirm: bool,
        exec_error: String,
        shoot_ok: bool,
        shoot_fails: usize,
        log: Vec<String>,
        confirms: Vec<String>,
        cancel: Option<(usize, CancellationToken)>,
        execs: usize,
        /// Whole answers, used before `steps`. Without them a request with no picture just asks to look.
        answers: VecDeque<Answer>,
        pictures: Vec<bool>,
        approved: Vec<usize>,
        fixed: bool,
        verified_text: Option<bool>,
        controls: Option<String>,
    }

    fn mock(steps: Vec<Step>) -> Mock {
        Mock {
            steps: steps.into(),
            fg: Some(Foreground {
                process: "notepad".into(),
                unreadable: false,
            }),
            password: false,
            password_on_confirm: false,
            switch_on_confirm: false,
            approve: true,
            confirm: true,
            exec_error: String::new(),
            shoot_ok: true,
            shoot_fails: 0,
            log: vec![],
            confirms: vec![],
            cancel: None,
            execs: 0,
            answers: VecDeque::new(),
            pictures: vec![],
            approved: vec![],
            fixed: false,
            verified_text: None,
            controls: None,
        }
    }

    #[async_trait]
    impl AgentDeps for Mock {
        fn fixed_plan(&self) -> bool {
            self.fixed
        }
        async fn observe(&mut self, expected: Option<&str>) -> UiObservation {
            UiObservation {
                typed_verified: expected.and(self.verified_text),
                ..Default::default()
            }
        }
        async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
            if self.shoot_fails > 0 {
                self.shoot_fails -= 1;
                return None;
            }
            self.shoot_ok.then(|| {
                (
                    vec![1],
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1001.0,
                        height: 1001.0,
                    },
                )
            })
        }
        async fn next(&mut self, view: View<'_>, history: &[String]) -> Result<Answer, String> {
            self.log.push(format!("history={}", history.len()));
            let png = match view {
                View::Picture(p) => Some(p),
                View::Controls(_) => {
                    self.log.push("controls".into());
                    Some(&[][..])
                }
                View::Text => None,
            };
            self.pictures.push(png.is_some());
            if let Some(a) = self.answers.pop_front() {
                return Ok(a);
            }
            if png.is_none() {
                return Ok(Answer {
                    steps: vec![],
                    look: true,
                });
            }
            self.steps
                .pop_front()
                .map(|s| Answer {
                    steps: vec![s],
                    look: false,
                })
                .ok_or_else(|| "no more steps".to_string())
        }
        async fn foreground(&mut self) -> Option<Foreground> {
            self.fg.clone()
        }
        async fn controls(&mut self) -> Option<(String, Rect)> {
            self.controls.clone().map(|c| {
                (
                    c,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1001.0,
                        height: 1001.0,
                    },
                )
            })
        }
        async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
            self.password
        }
        async fn password_focused(&mut self) -> bool {
            self.password
        }
        async fn approve_plan(&mut self, first: &[Step]) -> bool {
            self.approved.push(first.len());
            self.approve
        }
        async fn confirm(&mut self, text: &str, _risky: bool) -> bool {
            self.confirms.push(text.into());
            self.password |= self.password_on_confirm;
            if self.switch_on_confirm {
                self.fg.as_mut().unwrap().process = "other".into();
            }
            self.confirm
        }
        async fn exec(&mut self, a: &AgentAction, at: Option<(i32, i32)>) -> String {
            self.execs += 1;
            self.log.push(format!("exec {} at={at:?}", kind(a)));
            if let Some((n, c)) = &self.cancel {
                if self.execs >= *n {
                    c.cancel();
                }
            }
            self.exec_error.clone()
        }
        fn status(&mut self, _text: &str) {}
    }

    fn click(say: &str) -> Step {
        Step {
            action: AgentAction::Click {
                x: 500.0,
                y: 500.0,
                right: false,
                double: false,
            },
            say: say.into(),
            risky: false,
        }
    }

    fn typ(text: &str) -> Step {
        Step {
            action: AgentAction::Type { text: text.into() },
            say: "Typing".into(),
            risky: false,
        }
    }

    fn done() -> Step {
        Step {
            action: AgentAction::Done {
                summary: "All done.".into(),
            },
            say: "All done.".into(),
            risky: false,
        }
    }

    async fn run(m: &mut Mock) -> AgentResult {
        run_agent(m, &CancellationToken::new(), Duration::ZERO).await
    }

    #[tokio::test]
    async fn a_task_runs_and_finishes() {
        let mut m = mock(vec![click("Open"), typ("hello"), done()]);
        let r = run(&mut m).await;
        assert_eq!(r, result(AgentStatus::Done, "All done."));
        assert_eq!(m.execs, 2);
        assert!(m
            .log
            .contains(&"exec click at=Some((500, 500))".to_string()));
        assert!(
            m.log.contains(&"history=2".to_string()),
            "the model is told what was done"
        );
    }

    #[tokio::test]
    async fn an_unapproved_plan_runs_nothing() {
        let mut m = mock(vec![click("Open"), done()]);
        m.approve = false;
        assert_eq!(
            run(&mut m).await,
            result(AgentStatus::Stopped, "Plan not approved.")
        );
        assert_eq!(m.execs, 0);
    }

    #[tokio::test]
    async fn the_model_can_fail_the_task() {
        let mut m = mock(vec![Step {
            action: AgentAction::Fail {
                reason: "No luck".into(),
            },
            say: "No luck".into(),
            risky: false,
        }]);
        assert_eq!(run(&mut m).await, result(AgentStatus::Failed, "No luck"));
    }

    #[tokio::test]
    async fn protected_apps_and_unknown_foregrounds_are_refused_up_front() {
        let mut m = mock(vec![click("x")]);
        m.fg = Some(Foreground {
            process: "taskmgr".into(),
            unreadable: true,
        });
        assert_eq!(run(&mut m).await.status, AgentStatus::Refused);
        m.fg = None;
        assert_eq!(run(&mut m).await.status, AgentStatus::Refused);
        assert_eq!(m.execs, 0);
    }

    #[tokio::test]
    async fn password_fields_are_never_touched() {
        let mut m = mock(vec![click("Open the login")]);
        m.password = true;
        let r = run(&mut m).await;
        assert_eq!(r.status, AgentStatus::Refused);
        assert!(r
            .message
            .starts_with("Step 1 (click): That is a password field."));
        assert_eq!(m.execs, 0);
        let mut m = mock(vec![typ("secret")]);
        m.password = true;
        assert_eq!(run(&mut m).await.status, AgentStatus::Refused);
        assert_eq!(m.execs, 0);
    }

    #[tokio::test]
    async fn approval_cannot_authorize_a_different_app_or_password_field() {
        for switch in [true, false] {
            let mut risky = typ("synthetic");
            risky.risky = true;
            let mut m = mock(vec![risky, done()]);
            m.switch_on_confirm = switch;
            m.password_on_confirm = !switch;
            assert_eq!(run(&mut m).await.status, AgentStatus::Refused);
            assert_eq!(m.execs, 0);
        }
    }

    #[tokio::test]
    async fn only_risky_steps_ask_again() {
        let mut risky = click("Send it");
        risky.risky = true;
        let mut m = mock(vec![click("Open"), risky, done()]);
        assert_eq!(run(&mut m).await.status, AgentStatus::Done);
        assert_eq!(m.confirms.len(), 1);
        assert!(m.confirms[0].starts_with("Cannot be undone. Send it"));
    }

    #[tokio::test]
    async fn refusing_a_risky_step_stops() {
        let mut risky = click("Delete");
        risky.risky = true;
        let mut m = mock(vec![risky]);
        m.confirm = false;
        assert_eq!(run(&mut m).await, result(AgentStatus::Stopped, "Stopped."));
        assert_eq!(m.execs, 0);
    }

    #[tokio::test]
    async fn typing_the_same_text_twice_is_asked_about() {
        let mut m = mock(vec![typ("hi"), click("Elsewhere"), typ("hi"), done()]);
        assert_eq!(run(&mut m).await.status, AgentStatus::Done);
        assert_eq!(
            m.confirms,
            vec!["It is about to type the same text again. Go?".to_string()]
        );
    }

    #[tokio::test]
    async fn a_stuck_loop_is_stopped() {
        let mut m = mock(vec![click("a"), click("a"), click("a"), click("a")]);
        let r = run(&mut m).await;
        assert_eq!(
            r,
            result(
                AgentStatus::Stopped,
                "The same step kept repeating, so Orbit stopped."
            )
        );
        assert_eq!(m.execs, 2);
    }

    #[tokio::test]
    async fn a_failing_step_ends_the_run_with_its_reason() {
        let mut m = mock(vec![click("Open")]);
        m.exec_error = "The pointer is locked.".into();
        assert_eq!(
            run(&mut m).await,
            result(
                AgentStatus::Failed,
                "Step 1 (click): The pointer is locked."
            )
        );
    }

    #[tokio::test]
    async fn accessibility_find_type_and_verify_completes_without_screenshots() {
        use orbit_core::agent::UiControl;

        struct A11yMock {
            step_idx: usize,
            shoot_calls: usize,
            settle_screens: Vec<bool>,
            histories: Vec<Vec<String>>,
            progress: Vec<AgentProgress>,
            screen: Rect,
            execs: usize,
        }

        #[async_trait]
        impl AgentDeps for A11yMock {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                self.shoot_calls += 1;
                None
            }
            async fn controls_snapshot(&mut self) -> Option<ControlSnapshot> {
                Some(ControlSnapshot {
                    controls: vec![
                        UiControl {
                            kind: "text box".into(),
                            name: "Search".into(),
                            rect: Rect {
                                x: 100.0,
                                y: 100.0,
                                width: 200.0,
                                height: 40.0,
                            },
                        },
                        UiControl {
                            kind: "button".into(),
                            name: "Go".into(),
                            rect: Rect {
                                x: 320.0,
                                y: 100.0,
                                width: 80.0,
                                height: 40.0,
                            },
                        },
                        UiControl {
                            kind: "text".into(),
                            name: "Ready".into(),
                            rect: Rect {
                                x: 100.0,
                                y: 160.0,
                                width: 120.0,
                                height: 24.0,
                            },
                        },
                    ],
                    screen: self.screen,
                })
            }
            async fn observe(&mut self, expected_typed: Option<&str>) -> UiObservation {
                UiObservation {
                    foreground: Some(Foreground {
                        process: "demo".into(),
                        unreadable: false,
                    }),
                    window_id: 42,
                    controls_fingerprint: Some(if self.execs > 0 { 2 } else { 1 }),
                    typed_verified: expected_typed.map(|_| true),
                    ..Default::default()
                }
            }
            async fn settle_for(&mut self, _max: Duration, used_screen: bool) {
                self.settle_screens.push(used_screen);
            }
            async fn next(&mut self, view: View<'_>, history: &[String]) -> Result<Answer, String> {
                self.histories.push(history.to_vec());
                let idx = self.step_idx;
                self.step_idx += 1;
                Ok(match idx {
                    0 => Answer {
                        steps: vec![],
                        look: true,
                    },
                    1 => {
                        assert!(matches!(view, View::Controls(_)));
                        batch(vec![
                            Step {
                                action: AgentAction::Click {
                                    x: 200.0,
                                    y: 120.0,
                                    right: false,
                                    double: false,
                                },
                                say: "Focus Search".into(),
                                risky: false,
                            },
                            Step {
                                say: "Type SYNTHETIC_HELLO".into(),
                                ..typ("SYNTHETIC_HELLO")
                            },
                        ])
                    }
                    _ => batch(vec![done()]),
                })
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                Some(Foreground {
                    process: "demo".into(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
                true
            }
            async fn exec(&mut self, _a: &AgentAction, _at: Option<(i32, i32)>) -> String {
                self.execs += 1;
                String::new()
            }
            fn status(&mut self, _text: &str) {}
            fn progress(&mut self, p: &AgentProgress) {
                self.progress.push(p.clone());
            }
        }

        let mut m = A11yMock {
            step_idx: 0,
            shoot_calls: 0,
            settle_screens: vec![],
            histories: vec![],
            progress: vec![],
            screen: Rect {
                x: 0.0,
                y: 0.0,
                width: 1001.0,
                height: 1001.0,
            },
            execs: 0,
        };
        let r = run_agent(&mut m, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Done);
        assert_eq!(m.shoot_calls, 0);
        assert_eq!(m.settle_screens, vec![false, false]);
        assert!(r.last_confirmed.is_some());
        let last_history = m.histories.last().unwrap().join("\n");
        assert!(last_history.contains("verified"));
        assert!(!last_history.contains("SYNTHETIC_HELLO"));
        assert!(m
            .progress
            .iter()
            .any(|p| p.observation == ObservationMode::Accessibility));
    }

    #[tokio::test]
    async fn unavailable_controls_never_broaden_capture_permissions() {
        struct NoCaptureMock {
            excluded: bool,
            shoot_calls: usize,
        }
        #[async_trait]
        impl AgentDeps for NoCaptureMock {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                self.shoot_calls += 1;
                None
            }
            async fn capture_allowed(&mut self) -> bool {
                false
            }
            async fn is_excluded(&mut self, fg: &Foreground) -> bool {
                self.excluded && fg.process == "secret"
            }
            async fn next(
                &mut self,
                _view: View<'_>,
                _history: &[String],
            ) -> Result<Answer, String> {
                Ok(Answer {
                    steps: vec![],
                    look: true,
                })
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                Some(Foreground {
                    process: if self.excluded { "secret" } else { "opaque" }.into(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
                true
            }
            async fn exec(&mut self, _a: &AgentAction, _at: Option<(i32, i32)>) -> String {
                String::new()
            }
            fn status(&mut self, _text: &str) {}
        }

        let mut denied = NoCaptureMock {
            excluded: false,
            shoot_calls: 0,
        };
        let r = run_agent(&mut denied, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Refused);
        assert_eq!(denied.shoot_calls, 0);

        let mut excl = NoCaptureMock {
            excluded: true,
            shoot_calls: 0,
        };
        let r = run_agent(&mut excl, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Refused);
        assert_eq!(excl.shoot_calls, 0);
    }

    #[tokio::test]
    async fn moved_target_rechecks_state_before_retrying_without_stale_click() {
        use orbit_core::agent::UiControl;

        struct MovedMock {
            snap_calls: usize,
            lose_snapshot: bool,
            always_move: bool,
            clicked_at: Vec<(i32, i32)>,
            model_calls: usize,
            screen: Rect,
        }
        impl MovedMock {
            fn snap(&self, offset: f64) -> ControlSnapshot {
                ControlSnapshot {
                    controls: vec![
                        UiControl {
                            kind: "button".into(),
                            name: "Save".into(),
                            rect: Rect {
                                x: 100.0 + offset,
                                y: 100.0,
                                width: 80.0,
                                height: 40.0,
                            },
                        },
                        UiControl {
                            kind: "button".into(),
                            name: "Cancel".into(),
                            rect: Rect {
                                x: 250.0,
                                y: 100.0,
                                width: 80.0,
                                height: 40.0,
                            },
                        },
                        UiControl {
                            kind: "text".into(),
                            name: "Status".into(),
                            rect: Rect {
                                x: 100.0,
                                y: 160.0,
                                width: 100.0,
                                height: 24.0,
                            },
                        },
                    ],
                    screen: self.screen,
                }
            }
        }
        #[async_trait]
        impl AgentDeps for MovedMock {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                None
            }
            async fn controls_snapshot(&mut self) -> Option<ControlSnapshot> {
                let c = self.snap_calls;
                self.snap_calls += 1;
                if self.lose_snapshot && c > 0 {
                    return None;
                }
                if self.always_move {
                    return Some(self.snap((c as f64) * 100.0));
                }
                // Call 0: original (140, 120). Call 1 (pre-click recheck): moved to (340, 120).
                // Call 2+ (after recovery): stays at (340, 120).
                Some(self.snap(if c == 0 { 0.0 } else { 200.0 }))
            }
            async fn observe(&mut self, _expected: Option<&str>) -> UiObservation {
                UiObservation {
                    foreground: Some(Foreground {
                        process: "editor".into(),
                        unreadable: false,
                    }),
                    controls_fingerprint: Some(if self.clicked_at.is_empty() { 1 } else { 2 }),
                    ..Default::default()
                }
            }
            async fn next(
                &mut self,
                _view: View<'_>,
                history: &[String],
            ) -> Result<Answer, String> {
                let idx = self.model_calls;
                self.model_calls += 1;
                if idx == 0 {
                    return Ok(Answer {
                        steps: vec![],
                        look: true,
                    });
                }
                if !self.always_move && history.iter().any(|h| h.contains("verified")) {
                    return Ok(batch(vec![done()]));
                }
                let x = if !self.always_move && history.iter().any(|h| h.contains("moved")) {
                    340.0
                } else if self.always_move {
                    // Always aim at the control's previous snapshot center so each retry has fresh coords.
                    140.0 + ((self.snap_calls.saturating_sub(1)) as f64) * 100.0
                } else {
                    140.0
                };
                Ok(batch(vec![Step {
                    action: AgentAction::Click {
                        x,
                        y: 120.0,
                        right: false,
                        double: false,
                    },
                    say: "Click Save".into(),
                    risky: false,
                }]))
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                Some(Foreground {
                    process: "editor".into(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
                true
            }
            async fn exec(&mut self, _a: &AgentAction, at: Option<(i32, i32)>) -> String {
                if let Some(pt) = at {
                    self.clicked_at.push(pt);
                }
                String::new()
            }
            fn status(&mut self, _text: &str) {}
        }

        let screen = Rect {
            x: 0.0,
            y: 0.0,
            width: 1001.0,
            height: 1001.0,
        };
        let mut recover = MovedMock {
            snap_calls: 0,
            lose_snapshot: false,
            always_move: false,
            clicked_at: vec![],
            model_calls: 0,
            screen,
        };
        let r = run_agent(&mut recover, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Done);
        assert_eq!(recover.clicked_at, vec![(340, 120)]);

        let mut stuck_moving = MovedMock {
            snap_calls: 0,
            lose_snapshot: false,
            always_move: true,
            clicked_at: vec![],
            model_calls: 0,
            screen,
        };
        let r = run_agent(&mut stuck_moving, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Failed);
        assert!(stuck_moving.clicked_at.is_empty());
        assert!(r.message.contains("moved"));

        let mut lost = MovedMock {
            snap_calls: 0,
            model_calls: 0,
            lose_snapshot: true,
            clicked_at: vec![],
            ..recover
        };
        let _ = run_agent(&mut lost, &CancellationToken::new(), Duration::ZERO).await;
        assert!(lost.clicked_at.is_empty());
    }

    #[tokio::test]
    async fn stalled_window_and_repeated_failures_stop_without_repeating_confirmed_side_effect() {
        struct StalledMock {
            obs_calls: usize,
            exec_log: Vec<String>,
            confirms: Vec<String>,
            model_calls: usize,
        }
        #[async_trait]
        impl AgentDeps for StalledMock {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                Some((
                    vec![1],
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1001.0,
                        height: 1001.0,
                    },
                ))
            }
            async fn observe(&mut self, _expected: Option<&str>) -> UiObservation {
                let c = self.obs_calls;
                self.obs_calls += 1;
                if c <= 1 {
                    UiObservation {
                        foreground: Some(Foreground {
                            process: if c == 1 { "notepad" } else { "desktop" }.into(),
                            unreadable: false,
                        }),
                        controls_fingerprint: Some(c as u64 + 1),
                        ..Default::default()
                    }
                } else {
                    UiObservation {
                        foreground: Some(Foreground {
                            process: "notepad".into(),
                            unreadable: false,
                        }),
                        stalled: true,
                        ..Default::default()
                    }
                }
            }
            async fn next(
                &mut self,
                _view: View<'_>,
                _history: &[String],
            ) -> Result<Answer, String> {
                let i = self.model_calls;
                self.model_calls += 1;
                if i == 0 {
                    Ok(batch(vec![
                        open("Notepad"),
                        Step {
                            action: AgentAction::Key {
                                combo: "ctrl+n".into(),
                            },
                            say: "New tab".into(),
                            risky: false,
                        },
                        typ("should not run"),
                    ]))
                } else {
                    Ok(batch(vec![
                        open("Notepad"), // must ask before repeating confirmed side effect
                        Step {
                            action: AgentAction::Key {
                                combo: "ctrl+n".into(),
                            },
                            say: "New tab".into(),
                            risky: false,
                        },
                    ]))
                }
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                Some(Foreground {
                    process: "notepad".into(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn confirm(&mut self, text: &str, _risky: bool) -> bool {
                self.confirms.push(text.into());
                false
            }
            async fn exec(&mut self, a: &AgentAction, _at: Option<(i32, i32)>) -> String {
                self.exec_log.push(kind(a).into());
                String::new()
            }
            fn status(&mut self, _text: &str) {}
        }

        let mut m = StalledMock {
            obs_calls: 0,
            exec_log: vec![],
            confirms: vec![],
            model_calls: 0,
        };
        let r = run_agent(&mut m, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Stopped);
        assert_eq!(m.exec_log, vec!["open app", "key"]);
        assert_eq!(
            m.confirms,
            vec!["That action was already attempted. Run it again?"]
        );
        assert_eq!(r.last_confirmed.as_ref().map(|c| c.step), Some(1));
        assert!(r.message.contains("Last confirmed step: Step 1"));
    }

    #[tokio::test]
    async fn pause_change_foreground_and_resume_revalidates_focus_and_plan() {
        struct PauseMock {
            pause: PauseControl,
            current_fg: String,
            resume_calls: Vec<(String, String)>,
            approve_resume_result: bool,
            execs: usize,
            model_calls: usize,
        }
        #[async_trait]
        impl AgentDeps for PauseMock {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                Some((
                    vec![1],
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1001.0,
                        height: 1001.0,
                    },
                ))
            }
            async fn next(
                &mut self,
                _view: View<'_>,
                _history: &[String],
            ) -> Result<Answer, String> {
                let i = self.model_calls;
                self.model_calls += 1;
                if i == 0 {
                    Ok(batch(vec![open("Notepad"), typ("after pause"), done()]))
                } else {
                    Ok(batch(vec![typ("revalidated"), done()]))
                }
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                Some(Foreground {
                    process: self.current_fg.clone(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn approve_resume(
                &mut self,
                previous_app: &str,
                current_app: &str,
                _next_steps: &[Step],
            ) -> bool {
                self.resume_calls
                    .push((previous_app.into(), current_app.into()));
                self.approve_resume_result
            }
            async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
                true
            }
            async fn exec(&mut self, _a: &AgentAction, _at: Option<(i32, i32)>) -> String {
                self.execs += 1;
                if self.execs == 1 {
                    // Pause immediately after step 1 and switch focus before resuming.
                    self.pause.pause();
                    self.current_fg = "calc".into();
                    self.pause.resume();
                }
                String::new()
            }
            fn status(&mut self, _text: &str) {}
        }

        // Actually block on pause by testing a separate task that changes focus before calling resume.
        let (pause, mut rx) = PauseControl::new();
        let mut m = PauseMock {
            pause: pause.clone(),
            current_fg: "notepad".into(),
            resume_calls: vec![],
            approve_resume_result: false,
            execs: 0,
            model_calls: 0,
        };
        let r = run_agent_with_control(
            &mut m,
            &CancellationToken::new(),
            Some(&mut rx),
            Duration::ZERO,
        )
        .await;
        // Even a complete pause/resume between two polls invalidates the previous plan.
        assert_eq!(m.execs, 1);
        assert_eq!(m.resume_calls, vec![("notepad".into(), "calc".into())]);
        assert_eq!(r.status, AgentStatus::Stopped);

        // True paused state: pause before starting, wait in paused state, switch app, resume -> approve_resume called.
        let (pause2, mut rx2) = PauseControl::new();
        pause2.pause();
        let pause_handle = pause2.clone();
        struct AsyncPauseMock {
            switched: bool,
            fg_reads: usize,
            resume_calls: Vec<(String, String)>,
            allow: bool,
            execs: usize,
            pause: PauseControl,
            model_calls: usize,
        }
        #[async_trait]
        impl AgentDeps for AsyncPauseMock {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                Some((
                    vec![1],
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1001.0,
                        height: 1001.0,
                    },
                ))
            }
            async fn next(
                &mut self,
                _view: View<'_>,
                _history: &[String],
            ) -> Result<Answer, String> {
                let i = self.model_calls;
                self.model_calls += 1;
                if i == 0 {
                    Ok(batch(vec![typ("first"), done()]))
                } else {
                    Ok(batch(vec![done()]))
                }
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                self.fg_reads += 1;
                let proc_name = if self.switched { "calc" } else { "notepad" };
                Some(Foreground {
                    process: proc_name.into(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn approve_resume(
                &mut self,
                previous_app: &str,
                current_app: &str,
                _next_steps: &[Step],
            ) -> bool {
                self.resume_calls
                    .push((previous_app.into(), current_app.into()));
                self.allow
            }
            async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
                true
            }
            async fn exec(&mut self, _a: &AgentAction, _at: Option<(i32, i32)>) -> String {
                self.execs += 1;
                String::new()
            }
            fn status(&mut self, _text: &str) {
                if self.fg_reads >= 1 && !self.switched {
                    // unused
                }
            }
            fn progress(&mut self, p: &AgentProgress) {
                if p.phase == RunPhase::Paused && !self.switched {
                    self.switched = true;
                    self.pause.resume();
                }
            }
        }

        let mut am = AsyncPauseMock {
            switched: false,
            fg_reads: 0,
            resume_calls: vec![],
            allow: false,
            execs: 0,
            pause: pause_handle,
            model_calls: 0,
        };
        let r = run_agent_with_control(
            &mut am,
            &CancellationToken::new(),
            Some(&mut rx2),
            Duration::ZERO,
        )
        .await;
        assert_eq!(r.status, AgentStatus::Stopped);
        assert_eq!(am.execs, 0);
        assert_eq!(am.resume_calls, vec![("notepad".into(), "calc".into())]);
    }

    #[tokio::test]
    async fn esc_while_paused_prevents_further_input() {
        let (pause, mut rx) = PauseControl::new();
        pause.pause();
        let cancel = CancellationToken::new();
        struct CancelWhilePaused {
            cancel: CancellationToken,
            execs: usize,
        }
        #[async_trait]
        impl AgentDeps for CancelWhilePaused {
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                None
            }
            async fn next(
                &mut self,
                _view: View<'_>,
                _history: &[String],
            ) -> Result<Answer, String> {
                Ok(batch(vec![typ("never"), done()]))
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                Some(Foreground {
                    process: "notepad".into(),
                    unreadable: false,
                })
            }
            async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
                false
            }
            async fn password_focused(&mut self) -> bool {
                false
            }
            async fn approve_plan(&mut self, _first: &[Step]) -> bool {
                true
            }
            async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
                true
            }
            async fn exec(&mut self, _a: &AgentAction, _at: Option<(i32, i32)>) -> String {
                self.execs += 1;
                String::new()
            }
            fn status(&mut self, _text: &str) {}
            fn progress(&mut self, p: &AgentProgress) {
                if p.phase == RunPhase::Paused {
                    self.cancel.cancel();
                }
            }
        }
        let mut m = CancelWhilePaused {
            cancel: cancel.clone(),
            execs: 0,
        };
        let r = run_agent_with_control(&mut m, &cancel, Some(&mut rx), Duration::ZERO).await;
        assert_eq!(r.status, AgentStatus::Stopped);
        assert_eq!(m.execs, 0);
    }

    #[tokio::test]
    async fn no_picture_and_model_errors_fail_cleanly() {
        let mut m = mock(vec![]);
        m.shoot_ok = false;
        assert_eq!(
            run(&mut m).await,
            result(AgentStatus::Failed, "Could not capture the screen.")
        );
        let mut m = mock(vec![]);
        assert_eq!(
            run(&mut m).await,
            result(AgentStatus::Failed, "no more steps")
        );
    }

    #[tokio::test]
    async fn the_step_cap_ends_a_wandering_run() {
        let mut steps = vec![];
        for i in 0..40 {
            steps.push(Step {
                action: AgentAction::Scroll {
                    amount: if i % 2 == 0 { 1 } else { -1 },
                },
                say: "Scroll".into(),
                risky: false,
            });
        }
        let mut m = mock(steps);
        assert_eq!(
            run(&mut m).await,
            result(AgentStatus::Failed, "Gave up after 25 steps.")
        );
        assert_eq!(m.execs, 25);
    }

    #[tokio::test]
    async fn escape_stops_at_the_next_check() {
        let cancel = CancellationToken::new();
        let mut m = mock(vec![click("a"), typ("b"), click("c"), done()]);
        m.cancel = Some((1, cancel.clone()));
        let r = run_agent(&mut m, &cancel, Duration::ZERO).await;
        assert_eq!(r, result(AgentStatus::Stopped, "Stopped."));
        assert_eq!(m.execs, 1);
        let pre = CancellationToken::new();
        pre.cancel();
        assert_eq!(
            run_agent(&mut mock(vec![done()]), &pre, Duration::ZERO)
                .await
                .status,
            AgentStatus::Stopped
        );
    }

    fn open(name: &str) -> Step {
        Step {
            action: AgentAction::OpenApp { name: name.into() },
            say: format!("Opening {name}"),
            risky: false,
        }
    }

    fn batch(steps: Vec<Step>) -> Answer {
        Answer { steps, look: false }
    }

    #[tokio::test]
    async fn unobserved_launch_is_not_reported_as_verified_or_silently_repeated() {
        let mut m = mock(vec![]);
        m.answers = vec![batch(vec![open("Paint"), open("Paint"), done()])].into();
        m.confirm = false;
        let r = run(&mut m).await;
        assert_eq!(r.status, AgentStatus::Stopped);
        assert_eq!(m.execs, 1);
        assert_eq!(r.last_confirmed, None);
    }

    #[tokio::test]
    async fn fixed_notepad_plan_requires_approval_and_verified_text_without_replanning() {
        for (approve, verified, done, count) in [
            (true, Some(true), true, 2),
            (true, None, false, 2),
            (true, Some(false), false, 2),
            (false, None, false, 0),
        ] {
            let mut m = mock(vec![]);
            m.fixed = true;
            m.approve = approve;
            m.verified_text = verified;
            m.answers.push_back(
                orbit_core::agent::notepad_plan(r#"mở notepad rồi nhập "hello""#).unwrap(),
            );
            let r = run(&mut m).await;
            assert_eq!(r.status == AgentStatus::Done, done);
            assert_eq!(m.execs, count);
            assert_eq!(m.pictures, [false]);
            assert_eq!(m.approved, [2]);
        }
    }

    #[tokio::test]
    async fn opening_an_app_and_typing_needs_one_request_and_no_picture() {
        let mut m = mock(vec![]);
        m.answers = vec![batch(vec![open("Notepad"), typ("hello"), done()])].into();
        let r = run(&mut m).await;
        assert_eq!(r.status, AgentStatus::Done);
        assert_eq!(r.message, "All done.");
        assert_eq!(r.last_confirmed, None);
        assert_eq!(
            (m.execs, m.pictures.clone(), m.approved.clone()),
            (2, vec![false], vec![2])
        );
    }

    #[tokio::test]
    async fn a_click_after_another_step_waits_for_a_new_picture() {
        let mut m = mock(vec![click("Then"), done()]);
        m.answers = vec![batch(vec![open("Paint"), click("Stale")])].into();
        assert_eq!(run(&mut m).await.status, AgentStatus::Done);
        assert_eq!(m.pictures, vec![false, true, true]);
        assert_eq!(
            m.log.iter().filter(|l| l.starts_with("exec click")).count(),
            1
        );
        assert_eq!(m.execs, 2);
    }

    #[tokio::test]
    async fn done_without_a_picture_and_without_steps_looks_first() {
        let mut m = mock(vec![done()]);
        m.answers = vec![batch(vec![done()])].into();
        assert_eq!(run(&mut m).await.status, AgentStatus::Done);
        assert_eq!(m.pictures, vec![false, true]);
    }

    #[tokio::test]
    async fn every_step_of_a_batch_is_still_checked() {
        let mut m = mock(vec![]);
        m.answers = vec![batch(vec![open("Notepad"), typ("secret"), done()])].into();
        m.password = true;
        let r = run(&mut m).await;
        assert_eq!(r.status, AgentStatus::Refused);
        assert!(r.message.starts_with("Step 2 (type)"), "{}", r.message);
        assert_eq!(m.execs, 1);

        let mut send = typ("hi");
        send.risky = true;
        let mut m = mock(vec![]);
        m.answers = vec![batch(vec![open("Mail"), send, done()])].into();
        m.confirm = false;
        assert_eq!(run(&mut m).await.status, AgentStatus::Stopped);
        assert_eq!((m.execs, m.confirms.len()), (1, 1));
    }

    #[tokio::test]
    async fn the_control_list_comes_before_a_picture() {
        // Asks to look: gets the controls. Asks again: gets the picture. After a click, the controls again.
        let mut m = mock(vec![]);
        m.controls = Some("- button \"Save\" at 500,500".into());
        let look = Answer {
            steps: vec![],
            look: true,
        };
        m.answers = vec![
            look.clone(),
            look,
            batch(vec![click("Save")]),
            batch(vec![done()]),
        ]
        .into();
        assert_eq!(run(&mut m).await.status, AgentStatus::Done);
        assert_eq!(m.log.iter().filter(|l| *l == "controls").count(), 2);
        assert!(m
            .log
            .contains(&"exec click at=Some((500, 500))".to_string()));
    }

    #[tokio::test]
    async fn one_failed_capture_is_tried_again() {
        let mut m = mock(vec![click("Open"), done()]);
        m.shoot_fails = 1;
        assert_eq!(run(&mut m).await.status, AgentStatus::Done);
        let mut m = mock(vec![click("Open"), done()]);
        m.shoot_fails = 2;
        assert_eq!(
            run(&mut m).await,
            result(AgentStatus::Failed, "Could not capture the screen.")
        );
    }

    #[tokio::test]
    async fn non_vision_model_refuses_screenshot_without_capturing() {
        struct BlindMock {
            inner: Mock,
            shoots: usize,
        }
        #[async_trait]
        impl AgentDeps for BlindMock {
            fn can_see_screen(&self) -> bool {
                false
            }
            async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
                self.shoots += 1;
                self.inner.shoot().await
            }
            async fn next(&mut self, view: View<'_>, history: &[String]) -> Result<Answer, String> {
                self.inner.next(view, history).await
            }
            async fn foreground(&mut self) -> Option<Foreground> {
                self.inner.foreground().await
            }
            async fn password_at(&mut self, x: i32, y: i32) -> bool {
                self.inner.password_at(x, y).await
            }
            async fn password_focused(&mut self) -> bool {
                self.inner.password_focused().await
            }
            async fn approve_plan(&mut self, first: &[Step]) -> bool {
                self.inner.approve_plan(first).await
            }
            async fn confirm(&mut self, text: &str, risky: bool) -> bool {
                self.inner.confirm(text, risky).await
            }
            async fn exec(&mut self, action: &AgentAction, at: Option<(i32, i32)>) -> String {
                self.inner.exec(action, at).await
            }
            fn status(&mut self, text: &str) {
                self.inner.status(text);
            }
        }
        let look = Answer {
            steps: vec![],
            look: true,
        };
        let mut inner = mock(vec![]);
        inner.controls = Some("- button \"Save\" at 500,500".into());
        inner.answers = vec![look.clone(), look].into();
        let mut bm = BlindMock { inner, shoots: 0 };
        let res = run_agent(&mut bm, &CancellationToken::new(), Duration::ZERO).await;
        assert_eq!(res.status, AgentStatus::Refused);
        assert_eq!(res.message, orbit_core::control_model::NO_VISION);
        assert_eq!(bm.shoots, 0);
    }
}
