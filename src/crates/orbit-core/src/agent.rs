//! Pure parts of the experimental computer-use agent. Ported from `agent/core.ts`.
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

pub const MAX_STEPS: usize = 25;
/// The same action this many times in a row means the model is stuck.
pub const MAX_REPEATS: usize = 3;
pub const MAX_TYPE_CHARS: usize = 500;
pub const MAX_PLAN_STEPS: usize = 12;
/// The model answers in a 0-1000 grid over the picture, whatever its pixel size.
pub const COORD_SCALE: f64 = 1000.0;
/// Most steps one answer may carry. Each still passes every check before it runs.
pub const MAX_BATCH: usize = 6;
/// A target whose center shifted by more than this (in physical pixels) is treated as moved.
pub const MOVE_TOLERANCE_PX: f64 = 12.0;

#[derive(Debug, Clone, PartialEq)]
pub enum AgentAction {
    Click {
        x: f64,
        y: f64,
        right: bool,
        double: bool,
    },
    Type {
        text: String,
    },
    Key {
        combo: String,
    },
    Scroll {
        amount: i32,
    },
    /// Opens an app by its name, the way a person does from Start. Needs no picture.
    OpenApp {
        name: String,
    },
    /// Opens an https address in the default browser. Needs no picture.
    OpenUrl {
        url: String,
    },
    Done {
        summary: String,
    },
    Fail {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub action: AgentAction,
    /// One plain sentence shown before the step runs.
    pub say: String,
    /// The model thinks this cannot be undone (send, submit, delete, pay).
    pub risky: bool,
}

/// A spoken request becomes an agent task only when it opens with one of these words; everything else stays an ordinary voice question.
const TRIGGERS: [&str; 4] = ["computer", "agent", "orbit do", "take control"];

/// The task after the trigger word, or None when the transcript is no agent request.
pub fn agent_task(transcript: &str) -> Option<String> {
    let t = transcript.trim();
    let lower: String = t.to_lowercase();
    let lower = lower.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    for w in TRIGGERS {
        if !lower.starts_with(w) {
            continue;
        }
        let rest = &lower[w.len()..];
        if rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue; // "computers are..." is not the trigger
        }
        // Cut the same amount off the end of the original text, so the task keeps its own casing.
        let tail_chars = rest.chars().count();
        let skip = t.chars().count() - tail_chars;
        let task: String = t.chars().skip(skip).collect();
        let task = task
            .trim_start_matches(|c: char| c.is_whitespace() || ",.:;!-".contains(c))
            .trim()
            .to_string();
        return if task.is_empty() { None } else { Some(task) };
    }
    None
}

const KEY_NAMES: [&str; 14] = [
    "enter",
    "tab",
    "escape",
    "backspace",
    "delete",
    "space",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];
const MODS: [&str; 4] = ["ctrl", "alt", "shift", "win"];

/// A key combo like "ctrl+t" or "enter", checked; None if it is not one the helper can press. Alt+F4 and every
/// Windows-key combo except "win" and "win+d" are refused.
pub fn normalize_combo(raw: &str) -> Option<String> {
    let whole = raw.to_lowercase();
    let whole = whole.trim();
    if whole == "win" || whole == "win+d" {
        return Some(whole.to_string()); // Start menu and show desktop: how a task reaches an app that is not on screen
    }
    let combo = parse_combo(raw)?;
    let (mods, key) = combo.rsplit_once('+').unwrap_or(("", &combo));
    if mods.split('+').any(|m| m == "win") || (mods.split('+').any(|m| m == "alt") && key == "f4") {
        return None; // closing windows and Windows-key shortcuts are never the agent's call
    }
    Some(combo)
}

/// A shortcut the user typed for a "Press keys" ring action (#106), such as "Ctrl+Shift+T" or "Win+D", in the
/// helper's form ("ctrl+shift+t"). Unlike the agent's combos, any Windows-key shortcut and Alt+F4 are the user's call.
pub fn user_combo(raw: &str) -> Option<String> {
    parse_combo(raw)
}

fn parse_combo(raw: &str) -> Option<String> {
    static FKEY: OnceLock<Regex> = OnceLock::new();
    let fkey = FKEY.get_or_init(|| Regex::new(r"^f([1-9]|1[0-2])$").unwrap());
    let alias = |p: &str| {
        match p {
            "control" => "ctrl",
            "windows" | "super" | "meta" => "win",
            "esc" => "escape",
            "del" => "delete",
            "return" => "enter",
            "pgup" => "pageup",
            "pgdn" => "pagedown",
            p => p,
        }
        .to_string()
    };
    let parts: Vec<String> = raw
        .to_lowercase()
        .split('+')
        .map(|p| alias(p.trim()))
        .collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let key = parts.last()?.clone();
    let mods = &parts[..parts.len() - 1];
    let uniq: HashSet<&String> = mods.iter().collect();
    if uniq.len() != mods.len() || !mods.iter().all(|m| MODS.contains(&m.as_str())) {
        return None;
    }
    let single = key.chars().count() == 1
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !(KEY_NAMES.contains(&key.as_str()) || single || fkey.is_match(&key) || key == "win") {
        return None;
    }
    if key == "win" && !mods.is_empty() {
        return None;
    }
    Some(parts.join("+"))
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

/// One answer from the model: the steps to run in order, or a request to see the screen first.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub steps: Vec<Step>,
    pub look: bool,
}

fn json_object(raw: &str) -> Option<Value> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end < start {
        return None;
    }
    serde_json::from_str(&raw[start..=end]).ok()
}

/// The model's answer is untrusted text: one step, `{"steps": [...]}`, or `{"look": true}`. Every step is checked; one bad
/// step, too many steps, or "done"/"fail" before the end makes the whole answer unusable.
pub fn parse_answer(raw: &str) -> Option<Answer> {
    let o = json_object(raw)?;
    let obj = o.as_object()?;
    let Some(list) = obj.get("steps") else {
        if obj.get("look") == Some(&Value::Bool(true)) && obj.get("action").is_none() {
            return Some(Answer {
                steps: vec![],
                look: true,
            });
        }
        return Some(Answer {
            steps: vec![step_of(&o)?],
            look: false,
        });
    };
    let list = list
        .as_array()
        .filter(|l| (1..=MAX_BATCH).contains(&l.len()))?;
    let steps: Vec<Step> = list.iter().map(step_of).collect::<Option<_>>()?;
    let ends = |s: &Step| {
        matches!(
            s.action,
            AgentAction::Done { .. } | AgentAction::Fail { .. }
        )
    };
    if steps[..steps.len() - 1].iter().any(ends) {
        return None;
    }
    Some(Answer { steps, look: false })
}

/// The model's answer is untrusted text: pulls out one JSON object and checks every field. None when anything is off.
pub fn parse_step(raw: &str) -> Option<Step> {
    step_of(&json_object(raw)?)
}

fn step_of(o: &Value) -> Option<Step> {
    let obj = o.as_object()?;
    let say: String = obj
        .get("say")
        .and_then(Value::as_str)
        .map(|s| s.trim().chars().take(200).collect())
        .unwrap_or_default();
    let risky = obj.get("risky") == Some(&Value::Bool(true));
    let a = obj.get("action").and_then(Value::as_str).unwrap_or("");
    let action = match a {
        "click" | "double_click" | "right_click" => {
            let (x, y) = (num(obj.get("x")?)?, num(obj.get("y")?)?);
            ((0.0..=COORD_SCALE).contains(&x) && (0.0..=COORD_SCALE).contains(&y)).then_some(
                AgentAction::Click {
                    x,
                    y,
                    right: a == "right_click",
                    double: a == "double_click",
                },
            )
        }
        "type" => obj
            .get("text")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty() && t.encode_utf16().count() <= MAX_TYPE_CHARS)
            .map(|t| AgentAction::Type { text: t.into() }),
        "key" => obj
            .get("combo")
            .and_then(Value::as_str)
            .and_then(normalize_combo)
            .map(|combo| AgentAction::Key { combo }),
        "scroll" => num(obj.get("amount")?)
            .filter(|n| *n != 0.0 && n.abs() <= 20.0)
            .map(|n| AgentAction::Scroll {
                amount: n.round() as i32,
            }),
        "open_app" => obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| (1..=60).contains(&n.chars().count()) && !n.chars().any(|c| c.is_control()))
            .map(|n| AgentAction::OpenApp { name: n.into() }),
        "open_url" => obj
            .get("url")
            .and_then(Value::as_str)
            .and_then(crate::settings::website)
            .map(|url| AgentAction::OpenUrl { url }),
        "done" => Some(AgentAction::Done {
            summary: if say.is_empty() {
                "Done.".into()
            } else {
                say.clone()
            },
        }),
        "fail" => Some(AgentAction::Fail {
            reason: if say.is_empty() {
                "The task could not be completed.".into()
            } else {
                say.clone()
            },
        }),
        _ => None,
    }?;
    if say.is_empty() && !matches!(action, AgentAction::Done { .. } | AgentAction::Fail { .. }) {
        return None; // every step shown for approval needs a sentence
    }
    Some(Step { action, say, risky })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A point on the 0-1000 grid to physical screen pixels of the captured display. `bounds` is that display in physical pixels.
pub fn grid_to_screen(x: f64, y: f64, bounds: Rect) -> (i32, i32) {
    let round = |v: f64| (v + 0.5).floor();
    (
        (bounds.x + round(x / COORD_SCALE * (bounds.width - 1.0))) as i32,
        (bounds.y + round(y / COORD_SCALE * (bounds.height - 1.0))) as i32,
    )
}

/// Most controls listed for the model; the nearest to the top of the window tree come first.
pub const MAX_CONTROLS: usize = 150;
/// Fewer named controls than this and the list says too little: the model gets a picture instead.
const MIN_CONTROLS: usize = 3;

/// One control of the app in front: what it is, its name, its rectangle in physical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct UiControl {
    pub kind: String,
    pub name: String,
    pub rect: Rect,
}

/// The controls as lines for the model, each with the grid point of its middle on `screen` (the same grid as a
/// screenshot, so a click works the same way). Controls off that screen are left out. None when too few are named.
pub fn controls_text(controls: &[UiControl], screen: Rect) -> Option<String> {
    let grid = |v: f64, start: f64, size: f64| ((v - start) / (size - 1.0) * COORD_SCALE).round();
    let lines: Vec<String> = controls
        .iter()
        .filter_map(|c| {
            let (cx, cy) = (
                c.rect.x + c.rect.width / 2.0,
                c.rect.y + c.rect.height / 2.0,
            );
            let (gx, gy) = (
                grid(cx, screen.x, screen.width),
                grid(cy, screen.y, screen.height),
            );
            if !(0.0..=COORD_SCALE).contains(&gx) || !(0.0..=COORD_SCALE).contains(&gy) {
                return None;
            }
            let name: String = c
                .name
                .chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .take(60)
                .collect::<String>()
                .trim()
                .replace('"', "'");
            Some(format!("- {} \"{name}\" at {gx},{gy}", c.kind))
        })
        .take(MAX_CONTROLS)
        .collect();
    let named = lines.iter().filter(|l| !l.contains(" \"\" at ")).count();
    (named >= MIN_CONTROLS).then(|| lines.join("\n"))
}

fn control_center(c: &UiControl) -> (i32, i32) {
    (
        (c.rect.x + c.rect.width / 2.0).round() as i32,
        (c.rect.y + c.rect.height / 2.0).round() as i32,
    )
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A structured snapshot of the foreground window's accessible controls over a display rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlSnapshot {
    pub controls: Vec<UiControl>,
    pub screen: Rect,
}

impl ControlSnapshot {
    /// Formatted lines for the model, or None when too few controls are named.
    pub fn text(&self) -> Option<String> {
        controls_text(&self.controls, self.screen)
    }

    /// Deterministic hash over control kinds, names and quantized rectangles (no field values).
    pub fn fingerprint(&self) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        for c in self.controls.iter().take(MAX_CONTROLS) {
            h = fnv1a_update(h, c.kind.as_bytes());
            h = fnv1a_update(h, &[0]);
            h = fnv1a_update(h, c.name.as_bytes());
            h = fnv1a_update(h, &[0]);
            let q = |v: f64| ((v / 4.0).round() as i32).to_le_bytes();
            h = fnv1a_update(h, &q(c.rect.x));
            h = fnv1a_update(h, &q(c.rect.y));
            h = fnv1a_update(h, &q(c.rect.width));
            h = fnv1a_update(h, &q(c.rect.height));
            h = fnv1a_update(h, &[0xff]);
        }
        h
    }

    /// Finds the smallest control containing the grid point, or the nearest center within `MOVE_TOLERANCE_PX`.
    pub fn control_at(&self, gx: f64, gy: f64) -> Option<UiControl> {
        let (px, py) = grid_to_screen(gx, gy, self.screen);
        let (pf_x, pf_y) = (px as f64, py as f64);
        let containing = self
            .controls
            .iter()
            .filter(|c| {
                c.rect.width > 0.0
                    && c.rect.height > 0.0
                    && pf_x >= c.rect.x
                    && pf_x <= c.rect.x + c.rect.width
                    && pf_y >= c.rect.y
                    && pf_y <= c.rect.y + c.rect.height
            })
            .min_by(|a, b| {
                let area_a = a.rect.width * a.rect.height;
                let area_b = b.rect.width * b.rect.height;
                area_a.total_cmp(&area_b)
            });
        if let Some(c) = containing {
            return Some(c.clone());
        }
        self.controls
            .iter()
            .filter_map(|c| {
                let (cx, cy) = control_center(c);
                let dist = (f64::from(cx) - f64::from(px)).hypot(f64::from(cy) - f64::from(py));
                (dist <= MOVE_TOLERANCE_PX).then_some((dist, c))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, c)| c.clone())
    }
}

/// Result of reconciling a planned control against a live snapshot before clicking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetMatch {
    Stationary((i32, i32)),
    Moved {
        name: String,
        from: (i32, i32),
        to: (i32, i32),
    },
    Missing {
        name: String,
    },
}

/// Checks whether a planned control is still at the expected position, moved, or missing.
pub fn reconcile_target(
    planned: &UiControl,
    planned_at: (i32, i32),
    live: &ControlSnapshot,
) -> TargetMatch {
    let candidate = live
        .controls
        .iter()
        .filter(|c| c.kind == planned.kind && c.name == planned.name)
        .min_by_key(|c| {
            let (cx, cy) = control_center(c);
            let dx = i128::from(cx) - i128::from(planned_at.0);
            let dy = i128::from(cy) - i128::from(planned_at.1);
            dx * dx + dy * dy
        });
    let Some(found) = candidate else {
        return TargetMatch::Missing {
            name: planned.name.clone(),
        };
    };
    let to = control_center(found);
    if f64::from(to.0.abs_diff(planned_at.0)) <= MOVE_TOLERANCE_PX
        && f64::from(to.1.abs_diff(planned_at.1)) <= MOVE_TOLERANCE_PX
    {
        TargetMatch::Stationary(to)
    } else {
        TargetMatch::Moved {
            name: planned.name.clone(),
            from: planned_at,
            to,
        }
    }
}

/// Size to shrink a capture to before sending: longest side capped, aspect ratio kept. The model never sees more than this.
pub fn shot_size(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let k = (max_side as f64 / width.max(height) as f64).min(1.0);
    (
        ((width as f64 * k).round() as u32).max(1),
        ((height as f64 * k).round() as u32).max(1),
    )
}

/// Compact text for the confirm chip.
pub fn describe(s: &Step) -> String {
    let cut = |t: &str| {
        if t.chars().count() > 60 {
            format!("{}…", t.chars().take(60).collect::<String>())
        } else {
            t.to_string()
        }
    };
    let what = match &s.action {
        AgentAction::Click { right, double, .. } => (if *double {
            "Double-click here"
        } else if *right {
            "Right-click here"
        } else {
            "Click here"
        })
        .to_string(),
        AgentAction::Type { text } => format!("Type \"{}\"", cut(text)),
        AgentAction::Key { combo } => format!("Press {combo}"),
        AgentAction::Scroll { amount } => {
            format!("Scroll {}", if *amount > 0 { "down" } else { "up" })
        }
        AgentAction::OpenApp { name } => format!("Open {}", cut(name)),
        AgentAction::OpenUrl { url } => format!("Open {}", cut(url)),
        AgentAction::Done { summary } => summary.clone(),
        AgentAction::Fail { reason } => reason.clone(),
    };
    format!(
        "{}{}{}",
        if s.risky { "Cannot be undone. " } else { "" },
        if s.say.is_empty() {
            String::new()
        } else {
            format!("{} — ", s.say)
        },
        what
    )
}

/// Whether the last `n` actions are identical, i.e. the loop is going nowhere.
pub fn stuck(history: &[AgentAction], n: usize) -> bool {
    history.len() >= n
        && history[history.len() - n..]
            .iter()
            .all(|a| *a == history[history.len() - 1])
}

/// Which app is in front. `unreadable`: Orbit may not look into it (elevated or protected).
#[derive(Debug, Clone, PartialEq)]
pub struct Foreground {
    pub process: String,
    pub unreadable: bool,
}

/// Decides whether a step may touch the screen now. `password` means the click target or focused field is a password box.
pub fn guard(fg: Option<&Foreground>, password: bool, action: &AgentAction) -> Result<(), String> {
    let Some(fg) = fg else {
        return Err("Could not tell which app is in front.".into());
    };
    if fg.unreadable {
        return Err(
            "That app runs as administrator or is protected; Orbit cannot control it.".into(),
        );
    }
    if password && matches!(action, AgentAction::Click { .. } | AgentAction::Type { .. }) {
        return Err("That is a password field. Orbit never touches those.".into());
    }
    Ok(())
}

/// True when focus moved to a different program.
pub fn foreground_changed(before: &Foreground, after: &Foreground) -> bool {
    !before.process.eq_ignore_ascii_case(&after.process)
}

/// True when the foreground program is listed in Privacy excluded applications.
pub fn foreground_excluded(fg: &Foreground, excluded_apps: &[String]) -> bool {
    crate::privacy::excluded(excluded_apps, &fg.process)
}

/// Applies privacy exclusions on top of the standard foreground, readability and password guard.
pub fn guard_with_exclusions(
    fg: Option<&Foreground>,
    excluded_apps: &[String],
    password: bool,
    action: &AgentAction,
) -> Result<(), String> {
    if let Some(fg) = fg {
        if foreground_excluded(fg, excluded_apps) {
            return Err(
                "That app is excluded in Privacy settings; Orbit cannot control or capture it."
                    .into(),
            );
        }
    }
    guard(fg, password, action)
}

/// Non-sensitive metadata about the currently focused control (never its value).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FocusedInfo {
    pub kind: String,
    pub name: String,
}

/// Lightweight accessibility and responsiveness snapshot captured before or after a step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UiObservation {
    pub foreground: Option<Foreground>,
    pub window_id: isize,
    pub focused: Option<FocusedInfo>,
    pub controls_fingerprint: Option<u64>,
    pub controls_count: usize,
    pub stalled: bool,
    pub typed_verified: Option<bool>,
    pub screen_changed: Option<bool>,
}

/// Result of checking whether a step actually had its intended effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    Confirmed,
    Unverified,
    NoEffect(String),
}

/// Compares pre- and post-step observations to verify whether the action took effect.
pub fn verify_step(
    action: &AgentAction,
    before: &UiObservation,
    after: &UiObservation,
) -> VerifyOutcome {
    if after.stalled {
        return VerifyOutcome::NoEffect("The window did not respond after the step.".into());
    }
    let fg_changed =
        match (&before.foreground, &after.foreground) {
            (Some(b), Some(a)) => foreground_changed(b, a),
            _ => false,
        } || (before.window_id != 0 && after.window_id != 0 && before.window_id != after.window_id);
    let focus_changed =
        (before.focused.is_some() || after.focused.is_some()) && before.focused != after.focused;
    let tree_changed = matches!(
        (before.controls_fingerprint, after.controls_fingerprint),
        (Some(b), Some(a)) if b != a
    );
    let screen_changed = after.screen_changed == Some(true);
    let any_change = fg_changed || focus_changed || tree_changed || screen_changed;
    let any_observable = (before.controls_fingerprint.is_some()
        && after.controls_fingerprint.is_some())
        || before.focused.is_some()
        || after.focused.is_some()
        || after.screen_changed.is_some();

    match action {
        AgentAction::Type { .. } => match after.typed_verified {
            Some(true) => VerifyOutcome::Confirmed,
            Some(false) => VerifyOutcome::NoEffect(
                "The typed text did not appear in the focused field.".into(),
            ),
            // Focus or layout changes alone cannot verify the text.
            None => VerifyOutcome::Unverified,
        },
        AgentAction::Click { .. } => {
            if any_change {
                VerifyOutcome::Confirmed
            } else if any_observable {
                VerifyOutcome::NoEffect("Nothing changed after clicking.".into())
            } else {
                VerifyOutcome::Unverified
            }
        }
        AgentAction::Key { .. } | AgentAction::Scroll { .. } => {
            if any_change {
                VerifyOutcome::Confirmed
            } else if any_observable {
                VerifyOutcome::NoEffect("Nothing changed after the action.".into())
            } else {
                VerifyOutcome::Unverified
            }
        }
        AgentAction::OpenApp { .. } | AgentAction::OpenUrl { .. } => {
            if fg_changed || tree_changed || screen_changed {
                VerifyOutcome::Confirmed
            } else if before.foreground.is_some()
                && after.foreground.is_some()
                && before.controls_fingerprint.is_some()
                && after.controls_fingerprint.is_some()
            {
                VerifyOutcome::NoEffect("The target did not appear to open.".into())
            } else {
                VerifyOutcome::Unverified
            }
        }
        AgentAction::Done { .. } | AgentAction::Fail { .. } => VerifyOutcome::Confirmed,
    }
}

/// Record of the most recent verified step, safe to display (never holds raw typed text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedStep {
    pub step: usize,
    pub kind: String,
    pub summary: String,
}

/// Safe single-line summary for a step; never exposes raw typed text.
pub fn step_summary(step: &Step) -> String {
    if !step.say.is_empty()
        && !matches!(
            step.action,
            AgentAction::Type { .. } | AgentAction::OpenUrl { .. }
        )
    {
        return step.say.clone();
    }
    match &step.action {
        AgentAction::Click { right, double, .. } => {
            if *double {
                "Double-click".into()
            } else if *right {
                "Right-click".into()
            } else {
                "Click".into()
            }
        }
        AgentAction::Type { .. } => "Type text".into(),
        AgentAction::Key { combo } => format!("Press {combo}"),
        AgentAction::Scroll { amount } => {
            format!("Scroll {}", if *amount > 0 { "down" } else { "up" })
        }
        AgentAction::OpenApp { name } => format!("Open {name}"),
        AgentAction::OpenUrl { .. } => "Open website".into(),
        AgentAction::Done { summary } => summary.clone(),
        AgentAction::Fail { reason } => reason.clone(),
    }
}

/// Stable identifier for side-effecting steps that must not be silently repeated once confirmed.
pub fn side_effect_key(action: &AgentAction) -> Option<String> {
    match action {
        AgentAction::OpenApp { name } => Some(format!("open_app:{}", name.to_lowercase())),
        AgentAction::OpenUrl { url } => Some(format!("open_url:{url}")),
        _ => None,
    }
}

/// Appends the last confirmed step to an error, refusal, or stop message.
pub fn format_with_last_confirmed(message: &str, last: Option<&ConfirmedStep>) -> String {
    match last {
        Some(c) => format!(
            "{message} Last confirmed step: Step {} ({}) — {}.",
            c.step, c.kind, c.summary
        ),
        None => message.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPhase {
    Running,
    Paused,
    Rechecking,
    ReviewPlan,
    ConfirmStep,
    RevalidateFocus,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationMode {
    None,
    Accessibility,
    Screen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepProgress {
    pub index: usize,
    pub label: String,
    pub state: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProgress {
    pub phase: RunPhase,
    pub task: String,
    pub current_step: usize,
    pub max_steps: usize,
    pub observation: ObservationMode,
    pub active_app: Option<String>,
    pub detail: Option<String>,
    pub last_confirmed: Option<ConfirmedStep>,
    pub steps: Vec<StepProgress>,
    pub risky: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_open_a_task() {
        assert_eq!(
            agent_task("computer, open Notepad").as_deref(),
            Some("open Notepad")
        );
        assert_eq!(
            agent_task("Computer open Notepad and type Hello").as_deref(),
            Some("open Notepad and type Hello")
        );
        assert_eq!(
            agent_task("  Agent: do the thing").as_deref(),
            Some("do the thing")
        );
        assert_eq!(agent_task("orbit do my task").as_deref(), Some("my task"));
        assert_eq!(
            agent_task("take control - close the tab").as_deref(),
            Some("close the tab")
        );
    }

    #[test]
    fn other_speech_is_not_a_task() {
        assert_eq!(agent_task("computers are great"), None);
        assert_eq!(agent_task("what is an agent"), None);
        assert_eq!(agent_task("computer"), None);
        assert_eq!(agent_task("computer, "), None);
        assert_eq!(agent_task(""), None);
    }

    #[test]
    fn combos_are_checked() {
        assert_eq!(normalize_combo("Ctrl+T").as_deref(), Some("ctrl+t"));
        assert_eq!(normalize_combo("enter").as_deref(), Some("enter"));
        assert_eq!(normalize_combo("win").as_deref(), Some("win"));
        assert_eq!(normalize_combo("WIN+D").as_deref(), Some("win+d"));
        assert_eq!(
            normalize_combo("ctrl+shift+f5").as_deref(),
            Some("ctrl+shift+f5")
        );
        for bad in [
            "alt+f4",
            "win+r",
            "ctrl+win+x",
            "ctrl+ctrl+a",
            "ctrl+",
            "",
            "ctrl+f13",
            "ctrl+ab",
            "super+a",
        ] {
            assert_eq!(normalize_combo(bad), None, "{bad}");
        }
    }

    #[test]
    fn user_combo_allows_windows_key_shortcuts_the_agent_may_not_press() {
        for (raw, want) in [
            ("Ctrl+Shift+T", "ctrl+shift+t"),
            ("Win+D", "win+d"),
            ("win + tab", "win+tab"),
            ("Windows+Shift+S", "win+shift+s"),
            ("Alt+F4", "alt+f4"),
            ("Ctrl+Esc", "ctrl+escape"),
            ("F5", "f5"),
            ("Win", "win"),
        ] {
            assert_eq!(user_combo(raw).as_deref(), Some(want), "{raw}");
        }
        for bad in [
            "",
            "ctrl+",
            "ctrl+ctrl+t",
            "hyper+t",
            "ctrl+f13",
            "ctrl+win",
            "ctrl+é",
            "ctrl+tt",
        ] {
            assert_eq!(user_combo(bad), None, "{bad}");
        }
        assert_eq!(normalize_combo("win+shift+s"), None);
        assert_eq!(normalize_combo("alt+f4"), None);
    }

    #[test]
    fn steps_are_parsed_and_checked() {
        let s =
            parse_step(r#"Here you go: {"action":"click","x":500,"y":250,"say":"Open the menu"}"#)
                .unwrap();
        assert_eq!(
            s.action,
            AgentAction::Click {
                x: 500.0,
                y: 250.0,
                right: false,
                double: false
            }
        );
        assert_eq!(s.say, "Open the menu");
        assert!(!s.risky);
        let r =
            parse_step(r#"{"action":"right_click","x":1,"y":2,"say":"x","risky":true}"#).unwrap();
        assert!(r.risky);
        assert!(matches!(r.action, AgentAction::Click { right: true, .. }));
        assert_eq!(
            parse_step(r#"{"action":"type","text":"hello","say":"Typing"}"#)
                .unwrap()
                .action,
            AgentAction::Type {
                text: "hello".into()
            }
        );
        assert_eq!(
            parse_step(r#"{"action":"scroll","amount":-3,"say":"Up"}"#)
                .unwrap()
                .action,
            AgentAction::Scroll { amount: -3 }
        );
        assert_eq!(
            parse_step(r#"{"action":"done"}"#).unwrap().action,
            AgentAction::Done {
                summary: "Done.".into()
            }
        );
        assert_eq!(
            parse_step(r#"{"action":"fail","say":"No luck"}"#)
                .unwrap()
                .action,
            AgentAction::Fail {
                reason: "No luck".into()
            }
        );
    }

    #[test]
    fn bad_steps_are_refused() {
        for bad in [
            "no json here",
            r#"{"action":"click","x":2000,"y":5,"say":"a"}"#,
            r#"{"action":"click","x":"5","y":5,"say":"a"}"#,
            r#"{"action":"click","x":5,"y":5}"#, // no sentence
            r#"{"action":"type","text":"","say":"a"}"#,
            r#"{"action":"key","combo":"alt+f4","say":"a"}"#,
            r#"{"action":"scroll","amount":0,"say":"a"}"#,
            r#"{"action":"scroll","amount":99,"say":"a"}"#,
            r#"{"action":"fly","say":"a"}"#,
            "{broken json}",
        ] {
            assert!(parse_step(bad).is_none(), "{bad}");
        }
        let long = format!(
            r#"{{"action":"type","text":"{}","say":"a"}}"#,
            "a".repeat(501)
        );
        assert!(parse_step(&long).is_none());
    }

    #[test]
    fn grid_maps_to_the_display() {
        let b = Rect {
            x: 100.0,
            y: 50.0,
            width: 1001.0,
            height: 501.0,
        };
        assert_eq!(grid_to_screen(0.0, 0.0, b), (100, 50));
        assert_eq!(grid_to_screen(1000.0, 1000.0, b), (1100, 550));
        assert_eq!(grid_to_screen(500.0, 500.0, b), (600, 300));
    }

    #[test]
    fn captures_shrink_to_the_longest_side() {
        assert_eq!(shot_size(2560, 1440, 1280), (1280, 720));
        assert_eq!(shot_size(800, 600, 1280), (800, 600));
        assert_eq!(shot_size(1, 5000, 1280), (1, 1280));
    }

    #[test]
    fn descriptions_say_what_will_happen() {
        let s = Step {
            action: AgentAction::Type { text: "hi".into() },
            say: "Typing a greeting".into(),
            risky: true,
        };
        assert_eq!(
            describe(&s),
            "Cannot be undone. Typing a greeting — Type \"hi\""
        );
        let k = Step {
            action: AgentAction::Key {
                combo: "ctrl+t".into(),
            },
            say: String::new(),
            risky: false,
        };
        assert_eq!(describe(&k), "Press ctrl+t");
    }

    #[test]
    fn repeats_are_detected() {
        let a = AgentAction::Key {
            combo: "tab".into(),
        };
        let b = AgentAction::Key {
            combo: "enter".into(),
        };
        assert!(!stuck(&[a.clone(), a.clone()], 3));
        assert!(stuck(&[b.clone(), a.clone(), a.clone(), a.clone()], 3));
        assert!(!stuck(&[a.clone(), a.clone(), b, a], 3));
    }

    #[test]
    fn the_guard_refuses_password_fields_and_protected_apps() {
        let ok = Foreground {
            process: "notepad".into(),
            unreadable: false,
        };
        let click = AgentAction::Click {
            x: 1.0,
            y: 1.0,
            right: false,
            double: false,
        };
        assert!(guard(Some(&ok), false, &click).is_ok());
        assert!(guard(None, false, &click).is_err());
        assert!(guard(
            Some(&Foreground {
                process: "x".into(),
                unreadable: true
            }),
            false,
            &click
        )
        .is_err());
        assert!(guard(Some(&ok), true, &click).is_err());
        assert!(guard(Some(&ok), true, &AgentAction::Type { text: "x".into() }).is_err());
        assert!(guard(
            Some(&ok),
            true,
            &AgentAction::Key {
                combo: "enter".into()
            }
        )
        .is_ok());
    }

    #[test]
    fn answers_hold_one_step_several_or_a_request_to_look() {
        let one = parse_answer(r#"{"action":"key","combo":"win","say":"Open Start"}"#).unwrap();
        assert_eq!((one.steps.len(), one.look), (1, false));
        assert_eq!(
            parse_answer(r#"{"look": true}"#).unwrap(),
            Answer {
                steps: vec![],
                look: true
            }
        );
        let many = parse_answer(
            r#"{"steps":[{"action":"open_app","name":" Notepad ","say":"Open Notepad"},{"action":"type","text":"hi","say":"Type"},{"action":"done","say":"Typed."}]}"#,
        )
        .unwrap();
        assert_eq!(
            many.steps[0].action,
            AgentAction::OpenApp {
                name: "Notepad".into()
            }
        );
        assert_eq!(many.steps.len(), 3);
        let url =
            parse_answer(r#"{"action":"open_url","url":"example.com","say":"Open it"}"#).unwrap();
        assert_eq!(
            url.steps[0].action,
            AgentAction::OpenUrl {
                url: "https://example.com".into()
            }
        );
    }

    #[test]
    fn a_bad_answer_is_refused_whole() {
        for bad in [
            r#"{"steps":[]}"#,
            r#"{"steps":[{"action":"done","say":"x"},{"action":"key","combo":"enter","say":"x"}]}"#,
            r#"{"steps":[{"action":"key","combo":"enter","say":"x"},{"action":"teleport","say":"x"}]}"#,
            r#"{"action":"open_url","url":"http://example.com","say":"x"}"#,
            r#"{"action":"open_url","url":"file:///C:/x.exe","say":"x"}"#,
            r#"{"action":"open_app","name":"","say":"x"}"#,
            r#"{"action":"open_app","name":"Notepad"}"#,
        ] {
            assert_eq!(parse_answer(bad), None, "{bad}");
        }
        let seven = format!(
            r#"{{"steps":[{}]}}"#,
            [r#"{"action":"key","combo":"tab","say":"x"}"#; MAX_BATCH + 1].join(",")
        );
        assert_eq!(parse_answer(&seven), None);
    }

    #[test]
    fn controls_become_lines_on_the_screenshot_grid() {
        let screen = Rect {
            x: 0.0,
            y: 0.0,
            width: 1001.0,
            height: 1001.0,
        };
        let c = |kind: &str, name: &str, x: f64| UiControl {
            kind: kind.into(),
            name: name.into(),
            rect: Rect {
                x,
                y: 100.0,
                width: 20.0,
                height: 10.0,
            },
        };
        let list = [
            c("button", "Save", 0.0),
            c("text box", "Na\"me\n", 100.0),
            c("link", "", 200.0),
            c("button", "Off screen", 5000.0),
            c("tab", "Home", 300.0),
        ];
        let text = controls_text(&list, screen).unwrap();
        assert_eq!(
            text,
            "- button \"Save\" at 10,105\n- text box \"Na'me\" at 110,105\n- link \"\" at 210,105\n- tab \"Home\" at 310,105"
        );
        // The same point clicks the middle of the control.
        assert_eq!(grid_to_screen(10.0, 105.0, screen), (10, 105));
        assert_eq!(
            controls_text(&list[..2], screen),
            None,
            "too few named controls"
        );
    }

    #[test]
    fn snapshot_finds_smallest_control_and_reconciles_moved_or_missing_targets() {
        let screen = Rect {
            x: 0.0,
            y: 0.0,
            width: 1001.0,
            height: 1001.0,
        };
        let outer = UiControl {
            kind: "group".into(),
            name: "Panel".into(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 300.0,
            },
        };
        let save = UiControl {
            kind: "button".into(),
            name: "Save".into(),
            rect: Rect {
                x: 100.0,
                y: 100.0,
                width: 80.0,
                height: 40.0,
            },
        };
        let cancel = UiControl {
            kind: "button".into(),
            name: "Cancel".into(),
            rect: Rect {
                x: 220.0,
                y: 100.0,
                width: 80.0,
                height: 40.0,
            },
        };
        let snap = ControlSnapshot {
            controls: vec![outer.clone(), save.clone(), cancel.clone()],
            screen,
        };
        assert_eq!(snap.control_at(140.0, 120.0), Some(save.clone()));
        assert_eq!(snap.control_at(900.0, 900.0), None);
        assert_eq!(
            reconcile_target(&save, (140, 120), &snap),
            TargetMatch::Stationary((140, 120))
        );

        let moved_save = UiControl {
            rect: Rect {
                x: 260.0,
                y: 220.0,
                width: 80.0,
                height: 40.0,
            },
            ..save.clone()
        };
        let moved_snap = ControlSnapshot {
            controls: vec![outer.clone(), moved_save.clone(), cancel],
            screen,
        };
        assert_ne!(snap.fingerprint(), moved_snap.fingerprint());
        assert_eq!(
            reconcile_target(&save, (140, 120), &moved_snap),
            TargetMatch::Moved {
                name: "Save".into(),
                from: (140, 120),
                to: (300, 240),
            }
        );

        // Duplicate controls disambiguate by nearest center.
        let near = UiControl {
            rect: Rect {
                x: 104.0,
                y: 102.0,
                width: 80.0,
                height: 40.0,
            },
            ..save.clone()
        };
        let dup_snap = ControlSnapshot {
            controls: vec![moved_save, near],
            screen,
        };
        assert_eq!(
            reconcile_target(&save, (140, 120), &dup_snap),
            TargetMatch::Stationary((144, 122))
        );

        let missing_snap = ControlSnapshot {
            controls: vec![outer],
            screen,
        };
        assert_eq!(
            reconcile_target(&save, (140, 120), &missing_snap),
            TargetMatch::Missing {
                name: "Save".into()
            }
        );
    }

    #[test]
    fn exclusion_guard_and_foreground_change_work() {
        let a = Foreground {
            process: "Notepad".into(),
            unreadable: false,
        };
        let a_lower = Foreground {
            process: "notepad".into(),
            unreadable: false,
        };
        let b = Foreground {
            process: "calc".into(),
            unreadable: false,
        };
        assert!(!foreground_changed(&a, &a_lower));
        assert!(foreground_changed(&a, &b));
        let excluded = vec!["notepad".into()];
        let click = AgentAction::Click {
            x: 1.0,
            y: 1.0,
            right: false,
            double: false,
        };
        assert!(guard_with_exclusions(Some(&a), &excluded, false, &click)
            .unwrap_err()
            .contains("excluded"));
        assert!(guard_with_exclusions(Some(&b), &excluded, false, &click).is_ok());
    }

    #[test]
    fn verify_step_checks_stalled_typed_click_and_open_app() {
        let fg_a = Some(Foreground {
            process: "notepad".into(),
            unreadable: false,
        });
        let fg_b = Some(Foreground {
            process: "calc".into(),
            unreadable: false,
        });
        let before = UiObservation {
            foreground: fg_a.clone(),
            window_id: 1,
            controls_fingerprint: Some(10),
            ..Default::default()
        };
        let stalled = UiObservation {
            stalled: true,
            ..before.clone()
        };
        let typ = AgentAction::Type {
            text: "secret-marker".into(),
        };
        assert!(matches!(
            verify_step(&typ, &before, &stalled),
            VerifyOutcome::NoEffect(_)
        ));
        assert_eq!(
            verify_step(
                &typ,
                &before,
                &UiObservation {
                    typed_verified: Some(true),
                    ..before.clone()
                }
            ),
            VerifyOutcome::Confirmed
        );
        assert!(matches!(
            verify_step(
                &typ,
                &before,
                &UiObservation {
                    typed_verified: Some(false),
                    ..before.clone()
                }
            ),
            VerifyOutcome::NoEffect(_)
        ));
        assert_eq!(
            verify_step(&typ, &before, &before),
            VerifyOutcome::Unverified
        );

        let click = AgentAction::Click {
            x: 10.0,
            y: 10.0,
            right: false,
            double: false,
        };
        assert!(matches!(
            verify_step(&click, &before, &before),
            VerifyOutcome::NoEffect(_)
        ));
        assert_eq!(
            verify_step(
                &click,
                &before,
                &UiObservation {
                    controls_fingerprint: Some(11),
                    ..before.clone()
                }
            ),
            VerifyOutcome::Confirmed
        );
        assert_eq!(
            verify_step(&click, &UiObservation::default(), &UiObservation::default()),
            VerifyOutcome::Unverified
        );

        let open = AgentAction::OpenApp {
            name: "Calculator".into(),
        };
        assert_eq!(
            verify_step(&open, &UiObservation::default(), &UiObservation::default()),
            VerifyOutcome::Unverified
        );
        assert_eq!(
            verify_step(
                &typ,
                &before,
                &UiObservation {
                    window_id: 2,
                    ..before.clone()
                }
            ),
            VerifyOutcome::Unverified
        );
        assert!(matches!(
            verify_step(&open, &before, &before),
            VerifyOutcome::NoEffect(_)
        ));
        assert_eq!(
            verify_step(
                &open,
                &before,
                &UiObservation {
                    foreground: fg_b,
                    window_id: 2,
                    controls_fingerprint: Some(20),
                    ..Default::default()
                }
            ),
            VerifyOutcome::Confirmed
        );
    }

    #[test]
    fn summaries_and_side_effect_keys_hide_typed_text() {
        let typ_step = Step {
            action: AgentAction::Type {
                text: "TOP_SECRET_VALUE".into(),
            },
            say: "Typing TOP_SECRET_VALUE".into(),
            risky: false,
        };
        assert_eq!(step_summary(&typ_step), "Type text");
        assert!(!step_summary(&typ_step).contains("TOP_SECRET_VALUE"));
        assert_eq!(side_effect_key(&typ_step.action), None);
        assert_eq!(
            side_effect_key(&AgentAction::OpenApp {
                name: "Notepad".into()
            })
            .as_deref(),
            Some("open_app:notepad")
        );
        let c = ConfirmedStep {
            step: 2,
            kind: "open app".into(),
            summary: "Opening Notepad".into(),
        };
        assert_eq!(
            format_with_last_confirmed("Stopped.", Some(&c)),
            "Stopped. Last confirmed step: Step 2 (open app) — Opening Notepad."
        );
        assert_eq!(format_with_last_confirmed("Stopped.", None), "Stopped.");
    }
}

/// Only an explicit, single quoted line. The literal is never parsed as a command.
pub fn notepad_plan(task: &str) -> Option<Answer> {
    static REQUEST: OnceLock<Regex> = OnceLock::new();
    if task.chars().any(char::is_control) {
        return None;
    }
    let captures = REQUEST.get_or_init(|| Regex::new(
        r#"(?i)^(?:(?:hãy |vui lòng )?mở (?:ứng dụng )?notepad,? (?:rồi |và |sau đó )?(?:nhập|gõ|viết)|(?:please )?open notepad,? (?:and then |and |then )?type) (?:"([^"]{1,500})"|“([^”]{1,500})”)[.!]?$"#
    ).unwrap()).captures(task.trim())?;
    let text = captures.get(1).or_else(|| captures.get(2))?.as_str();
    let steps = [
        AgentAction::OpenApp {
            name: "Notepad".into(),
        },
        AgentAction::Type { text: text.into() },
        AgentAction::Done {
            summary: "Done.".into(),
        },
    ]
    .into_iter()
    .map(|action| Step {
        action,
        say: String::new(),
        risky: false,
    })
    .collect();
    Some(Answer { steps, look: false })
}

/// Fork: a typed or spoken task that only opens one app ("open Notepad", "mở Notepad") runs without the model: Start, the
/// name, Enter. Anything longer ("open Notepad and type...") goes to the full computer-control loop. Returns the app name.
pub fn quick_open(task: &str) -> Option<String> {
    if notepad_plan(task).is_some() {
        return None;
    }
    const VERBS: [&str; 9] = [
        "open ",
        "launch ",
        "start ",
        "run ",
        "mở ",
        "chạy ",
        "bật ",
        "khởi động ",
        "mo ",
    ];
    const FILLER: [&str; 6] = [
        "the app ",
        "app ",
        "ứng dụng ",
        "phần mềm ",
        "chương trình ",
        "ung dung ",
    ];
    const MORE: [&str; 8] = [
        " and ",
        " then ",
        " rồi ",
        " và ",
        " sau đó ",
        ",",
        ";",
        "\n",
    ];
    let t = task.trim().trim_end_matches(['.', '!']).trim();
    let lower = t.to_lowercase();
    let verb = VERBS.iter().find(|v| lower.starts_with(*v))?;
    if MORE.iter().any(|m| lower.contains(m)) {
        return None;
    }
    // Same number of characters off the original, so the name keeps its casing.
    let mut name: String = t.chars().skip(verb.chars().count()).collect();
    if let Some(f) = FILLER.iter().find(|f| name.to_lowercase().starts_with(*f)) {
        name = name.chars().skip(f.chars().count()).collect();
    }
    let name = name.trim().trim_matches('"').trim().to_string();
    let words = name.split_whitespace().count();
    if name.is_empty() || words > 4 || name.chars().count() > 40 {
        return None;
    }
    if name
        .chars()
        .any(|c| c.is_control() || "<>|&^%$`".contains(c))
    {
        return None;
    }
    Some(name)
}

/// Only the latest typed user turn is eligible. Neither history nor model output is a task.
#[derive(Debug, PartialEq)]
pub enum CompanionIntent {
    Answer,
    Guide,
    Open(String),
    Control,
}

pub fn companion_intent(text: &str) -> CompanionIntent {
    use CompanionIntent::*;
    if notepad_plan(text).is_some() {
        return Control;
    }
    let lower = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    let mut s = lower.trim();
    if s.is_empty() || s.chars().any(char::is_control) {
        return Answer;
    }
    for group in [
        &["orbit, ", "orbit ", "hey orbit, "][..],
        &[
            "bạn có thể ",
            "tôi muốn bạn ",
            "mình muốn bạn ",
            "i want you to ",
            "bạn ",
            "could you ",
            "can you ",
            "would you ",
        ],
        &[
            "hãy ",
            "vui lòng ",
            "làm ơn ",
            "giúp mình ",
            "giúp tôi ",
            "please ",
        ],
    ] {
        if let Some(rest) = group.iter().find_map(|p| s.strip_prefix(p)) {
            s = rest.trim_start();
        }
    }
    static GUIDE: OnceLock<Regex> = OnceLock::new();
    if GUIDE.get_or_init(|| Regex::new(
        r"\b(ở đâu|chỗ nào|nút nào|bấm đâu|click đâu|chỉ (cho )?(tôi|mình|chỗ|vị trí)|hướng dẫn|where (is|are|do|can|should|to)|which (button|menu)|show me where|point (to|at)|how (do|can|to))\b"
    ).unwrap()).is_match(s) {
        return Guide;
    }
    static QUESTION: OnceLock<Regex> = OnceLock::new();
    if s.contains(['?', '？']) || QUESTION.get_or_init(|| Regex::new(
        r"\b(thế nào|như nào|làm sao|ra sao|tại sao|vì sao|là gì|là sao|được không|có nên|có phải|không được|bị lỗi|không lên|không chạy|để làm gì|nghĩa là|what|why|how|doesn't|not working|failed|error)\b"
    ).unwrap()).is_match(s) {
        return Answer;
    }
    for suffix in [
        " nhé",
        " nha",
        " please",
        " giúp mình",
        " giúp tôi",
        " cho mình",
        " cho tôi",
        " for me",
    ] {
        s = s.strip_suffix(suffix).unwrap_or(s).trim_end();
    }
    static OPEN: OnceLock<Regex> = OnceLock::new();
    if let Some(prefix) = OPEN.get_or_init(|| Regex::new(
        r"^(?:mở|mo|bật|khởi động|chạy|open|launch|start|run)\s+(?:(?:giúp|cho) (?:tôi|mình)\s+)?(?:(?:ứng dụng|phần mềm|chương trình|ung dung|the app|app)\s+)?"
    ).unwrap()).find(s) {
        let name = s[prefix.end()..].trim().trim_matches('"').trim();
        if name.is_empty() {
            return Answer;
        }
        if name == "file explorer" {
            return Open(name.to_owned());
        }
        // A category or a pronoun is not an installed app name. Let the chat model
        // resolve the reference or ask for a specific application.
        static UNSPECIFIED: OnceLock<Regex> = OnceLock::new();
        if UNSPECIFIED.get_or_init(|| Regex::new(
            r"^(?:(?:để )?(?:nghe nhạc|xem phim|xem video|đọc pdf|soạn thảo văn bản)|nó|đó|cái đó|ứng dụng|phần mềm|it|that app|(?:a |an |the )?(?:music player|media player|video player|text editor|pdf reader|app))$"
        ).unwrap()).is_match(name) {
            return Answer;
        }
        static PURPOSE: OnceLock<Regex> = OnceLock::new();
        if name.contains(" để ") || PURPOSE.get_or_init(|| Regex::new(
            r"\bto (?:search|find|look up|check|open|go|visit|type|write|play|watch|read|create|edit|send|save|download)\b"
        ).unwrap()).is_match(name) {
            return Control;
        }
        static STEPS: OnceLock<Regex> = OnceLock::new();
        if STEPS.get_or_init(|| Regex::new(
            r"\b(rồi|và|sau đó|and then|then|tìm kiếm|trang web|thư mục|tệp|website|tab mới|new tab|settings page)\b|\band (type|click|search|write|open|go|press|enter|create|find|send|paste|save|visit|close|navigate)\b|^(file |folder )|\.[a-z]{2,}(?:/|$)"
        ).unwrap()).is_match(name) || name.contains(['/', '\\', ':', ',', ';', '=', '&', '|', '>', '<']) || name.starts_with("www.") || name.ends_with(".exe") {
            return Control;
        }
        if name.chars().count() <= 100 && name.chars().all(|c| c.is_alphanumeric() || " .-+()_'".contains(c)) {
            return Open(name.to_owned());
        }
        return Control;
    }
    static ACTION: OnceLock<Regex> = OnceLock::new();
    if ACTION.get_or_init(|| Regex::new(
        r"^(?:nhấn|bấm|click|nhấp|gõ|nhập|dán|cuộn|kéo|đóng|thu nhỏ|phóng to|chuyển sang|truy cập|vào trang|vào web|tìm (?:trên|kiếm trên) (?:google|web|youtube)|tạo (?:thư mục|file|tệp|tab)|lưu (?:file|tệp|tài liệu)|chụp màn hình|tắt (?:ứng dụng|cửa sổ|máy)|press|type|paste|scroll|drag|close|minimize|maximize|switch to|navigate to|go to|search (?:google|youtube|the web)|create (?:a )?(?:file|folder)|save (?:the )?file|take a screenshot)(?:\s|$)"
    ).unwrap()).is_match(s) {
        Control
    } else {
        Answer
    }
}

/// Match only a unique installed app. An alias never breaks a tie.
pub fn installed_app_index<'a>(query: &str, names: impl Iterator<Item = &'a str>) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    let alias = match query {
        "vs code" | "vscode" => "visual studio code",
        "chrome" => "google chrome",
        "edge" => "microsoft edge",
        "word" => "microsoft word",
        "excel" => "microsoft excel",
        "firefox" => "mozilla firefox",
        other => other,
    };
    let mut matches = names.enumerate().filter_map(|(i, name)| {
        let name = name.trim().to_lowercase();
        (name == query || name == alias).then_some(i)
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

#[cfg(test)]
mod quick_open_tests {
    use super::*;

    #[test]
    fn quoted_notepad_task_is_one_literal_insertion() {
        let task = r#"mở notepad rồi nhập "hello""#;
        assert_eq!(companion_intent(task), CompanionIntent::Control);
        assert_eq!(quick_open(task), None);
        let plan = notepad_plan(task).unwrap();
        assert!(!plan.look);
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            plan.steps[1].action,
            AgentAction::Type {
                text: "hello".into()
            }
        );
        assert_eq!(
            notepad_plan("Open Notepad and type “Hello!”")
                .unwrap()
                .steps[1]
                .action,
            AgentAction::Type {
                text: "Hello!".into()
            }
        );
        for invalid in [
            "mở notepad rồi nhập \"hi\" rồi lưu",
            "open notepad and type \"x\ny\"",
            "how to open notepad and type \"hi\"",
            "open word and type \"hi\"",
        ] {
            assert!(notepad_plan(invalid).is_none());
        }
    }

    #[test]
    fn enter_distinguishes_requests_from_guidance_and_questions() {
        use CompanionIntent::*;
        for (text, intent) in [
            ("mở notepad", Open("notepad".into())),
            (
                "Orbit, mở giúp mình Google Chrome nhé!",
                Open("google chrome".into()),
            ),
            (
                "Please launch Visual Studio Code",
                Open("visual studio code".into()),
            ),
            ("mở ứng dụng Zalo", Open("zalo".into())),
            ("Mở File Explorer", Open("file explorer".into())),
            ("Mở youtube.com", Control),
            ("Open Chrome and search for books", Control),
            ("Mở Notepad thế nào?", Answer),
            ("mở Chrome bị lỗi", Answer),
            ("nút mở ở đâu?", Guide),
            ("Bấm nút nào để lưu?", Guide),
            ("Show me where to click", Guide),
            ("Mở Chrome rồi tìm thời tiết", Control),
            ("Mở Chrome để tìm giá iPhone", Control),
            ("Open Chrome to search for weather", Control),
            ("Open Microsoft To Do", Open("microsoft to do".into())),
            ("Mở ứng dụng nghe nhạc giúp tôi", Answer),
            ("Mở ứng dụng đó", Answer),
            ("Open a music player", Answer),
            ("Mở Google Chrome", Open("google chrome".into())),
            ("Bấm vào nút Lưu", Control),
            ("click Save", Control),
            ("gõ xin chào", Control),
            ("open https://example.org", Control),
            ("open cmd /c echo hi", Control),
            ("Giải thích cách mở ứng dụng", Answer),
            ("Đừng mở Chrome", Answer),
            ("What does this error mean?", Answer),
        ] {
            assert_eq!(companion_intent(text), intent, "{text}");
        }
    }

    #[test]
    fn launch_needs_one_installed_match() {
        let apps = ["Visual Studio Code", "Google Chrome", "Zalo", "Zalo"];
        assert_eq!(installed_app_index("vs code", apps.into_iter()), Some(0));
        assert_eq!(installed_app_index("chrome", apps.into_iter()), Some(1));
        assert_eq!(installed_app_index("zalo", apps.into_iter()), None);
        assert_eq!(installed_app_index("studio", apps.into_iter()), None);
    }

    #[test]
    fn one_app_opens_directly() {
        assert_eq!(quick_open("open Notepad").as_deref(), Some("Notepad"));
        assert_eq!(quick_open("Mở Notepad").as_deref(), Some("Notepad"));
        assert_eq!(
            quick_open("mở ứng dụng Máy tính").as_deref(),
            Some("Máy tính")
        );
        assert_eq!(
            quick_open("chạy Visual Studio Code.").as_deref(),
            Some("Visual Studio Code")
        );
        assert_eq!(quick_open("launch \"Spotify\"").as_deref(), Some("Spotify"));
    }

    #[test]
    fn anything_more_goes_to_the_full_loop() {
        assert_eq!(quick_open("open Notepad and type hello"), None);
        assert_eq!(quick_open("mở Notepad rồi gõ xin chào"), None);
        assert_eq!(
            quick_open("open the settings page in chrome for wifi passwords now"),
            None
        );
        assert_eq!(quick_open("write a mail"), None);
        assert_eq!(quick_open("open "), None);
        assert_eq!(quick_open("open calc & del"), None);
    }
}
