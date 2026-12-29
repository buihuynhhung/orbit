//! Fork: the companion window, a character in a corner of the screen (see `orbit_core::companion`). It shows moods, says a
//! few words in a speech bubble, and a click opens a small chat panel over it.
use crate::overlay::{Overlay, Win};
use crate::pipeline::{self, ChatTo};
use crate::{clipboard, context_now, platform, sys, App, Ev, RingSource};
use base64::Engine;
use orbit_core::agent::{companion_intent, CompanionIntent};
use orbit_core::chat::{Attachment, AttachmentKind};
use orbit_core::companion::router::Action as PanelAction;
use orbit_core::companion::{
    app_label, command_to_type, frame, is_browser, link_to_open, panel_height, place,
    risky_command, valid_command, valid_image, valid_link, valid_saying, Rect, AUTO, BUBBLE_H,
    BUBBLE_W, PANEL_MAX_MESSAGES, PANEL_W, SEE_MAX_SIDE,
};
use orbit_core::settings::Settings;
use orbit_core::shot::{Area, Shot};
use orbit_providers::CancellationToken;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use tao::event_loop::EventLoopWindowTarget;

const HTML: &str = include_str!("../../../ui/companion/companion.html");
const IMAGE_FILE: &str = "companion-image.txt";

#[derive(Default)]
pub struct CompanionState {
    pub win: Option<Overlay>,
    /// Hidden with a right-click; the tray shows it again. Not saved: the next start shows it.
    pub hidden: bool,
    pub thinking: bool,
    /// The character's top-left and size, physical pixels: the window is bigger while the speech bubble shows.
    pub spot: (i32, i32, f64),
    /// The work area and scale of the monitor it sits on.
    pub work: Option<(Rect, f64)>,
    /// What the bubble is saying now (one of `SAYINGS`).
    pub saying: Option<&'static str>,
    /// The chat panel is open, this tall (logical pixels). It hides the speech bubble.
    pub panel: Option<f64>,
    /// The panel's box has the keyboard; the app that had it gets it back when the panel lets go.
    pub typing: bool,
    pub fg: isize,
    /// The app the user was in when the panel opened, for the model (only with Share context on).
    pub ctx: Option<orbit_core::context::WindowContext>,
    origin: Option<String>,
    origin_meta: Option<(orbit_core::settings::ProviderId, String, Option<u16>, bool)>,
    /// That app's window, for a command or a link from the panel.
    pub target: Option<Target>,
    serial: u64,
    pub(super) session: u64,
    turn: Option<Turn>,
    guiding: bool,
    may_propose: bool,
    command: Option<String>,
    link: Option<String>,
    /// FK-10: permission for this panel session. A password at open vetoes sharing.
    /// Closing or dismissing the chip revokes access even while a read is pending.
    pub see_ok: Arc<AtomicU8>,
    /// FK-10: the last question carried the window, so a `Point:` line in its answer is drawn.
    pub seen: Arc<AtomicBool>,
    /// FK-10: where the last answer pointed (name, and percent of the window), for "Show me where".
    pub point: Option<(String, Option<(f64, f64)>)>,
    /// FK-10 step 4: the chat reply the last answer suggested, for "Insert into <app>".
    pub reply: Option<String>,
}

// Each panel opening seeds the page counter above every previously issued turn ID.
#[derive(Clone)]
struct Turn {
    serial: u64,
    target: Option<Target>,
    cancel: CancellationToken,
}

impl CompanionState {
    fn invalidate(&mut self) {
        if let Some(turn) = self.turn.take() {
            turn.cancel.cancel();
        }
        self.guiding = false;
        self.may_propose = false;
        self.point = None;
        self.reply = None;
        self.command = None;
        self.link = None;
    }

    fn current(&self, id: Option<u64>) -> Option<&Turn> {
        self.turn
            .as_ref()
            .filter(|t| Some(t.serial) == id && !t.cancel.is_cancelled())
    }

    fn accept_question(&mut self, session: Option<u64>, id: u64) -> bool {
        if self.panel.is_none()
            || session != Some(self.session)
            || self.serial.checked_add(1) != Some(id)
        {
            return false;
        }
        self.serial = id;
        true
    }
}

fn panel_intent(messages: &[orbit_core::chat::ChatMessage], review: &Value) -> CompanionIntent {
    let Some(last) = messages.last() else {
        return CompanionIntent::Answer;
    };
    if review.as_bool() != Some(false)
        || last.role != orbit_core::chat::Role::User
        || last.attachments.is_some()
    {
        return CompanionIntent::Answer;
    }
    companion_intent(&last.content)
}

enum Action {
    Command(String, bool),
    Link(String),
    Insert(String),
}

#[derive(Debug, PartialEq)]
enum Step<'a> {
    NewTab,
    Text(&'a str),
    Enter,
    Open(&'a str),
    Paste(&'a str),
}

impl Target {
    fn can_capture(&self, cfg: &Settings) -> bool {
        !self.blocked
            && self.hwnd != 0
            && capture_allowed(
                cfg,
                self.program.as_deref(),
                crate::profile_lookup::verified_program(self.hwnd).as_deref(),
            )
    }

    fn focused(&self) -> bool {
        self.hwnd != 0
            && !self.blocked
            && sys::keys::grab_foreground() == self.hwnd
            && sys::input::foreground().is_some_and(|(exe, blocked)| !blocked && exe == self.exe)
            && sys::keys::grab_foreground() == self.hwnd
    }
}

impl Turn {
    // Dispatch only after capture has joined, using the token registered before it began.
    fn after_capture<R>(self, send: impl FnOnce(Self) -> R) -> Option<R> {
        (!self.cancel.is_cancelled()).then(|| send(self))
    }

    // The panel may temporarily hold the keyboard while a question is pending.
    fn still_here(&self, panel: isize) -> bool {
        self.target.as_ref().is_none_or(|t| {
            t.hwnd == 0
                || t.blocked
                || (panel != 0 && sys::keys::grab_foreground() == panel)
                || t.focused()
        })
    }

    fn perform<'a>(
        &self,
        action: &'a Action,
        mut focused: impl FnMut(&Target) -> bool,
        mut send: impl FnMut(Step<'a>) -> bool,
    ) -> bool {
        let Some(t) = self.target.as_ref().filter(|t| t.hwnd != 0 && !t.blocked) else {
            return false;
        };
        let mut step =
            |s| !self.cancel.is_cancelled() && focused(t) && !self.cancel.is_cancelled() && send(s);
        match action {
            Action::Command(text, enter) => {
                valid_command(text)
                    && (!enter || !risky_command(text))
                    && step(Step::Text(text))
                    && (!enter || step(Step::Enter))
            }
            Action::Link(url) if valid_link(url) => {
                if t.browser {
                    step(Step::NewTab) && step(Step::Text(url)) && step(Step::Enter)
                } else {
                    step(Step::Open(url))
                }
            }
            Action::Link(_) => false,
            Action::Insert(text) => step(Step::Paste(text)),
        }
    }
}

const PENDING: u8 = 0;
const ALLOWED: u8 = 1;
const REVOKED: u8 = 2;

fn capture_allowed(cfg: &Settings, program: Option<&str>, live: Option<&str>) -> bool {
    cfg.companion_see_window
        && program.is_some_and(|name| !name.is_empty() && Some(name) == live && !cfg.excludes(name))
}

fn sharing_allowed(permission: &AtomicU8, enabled: bool, chip: bool) -> bool {
    enabled && chip && permission.load(Ordering::SeqCst) == ALLOWED
}

pub(super) fn window_revoked(permission: &AtomicU8) -> bool {
    permission.load(Ordering::SeqCst) != ALLOWED
}

/// A masked companion is the only permitted overlap.
#[derive(Clone, Copy)]
struct WindowCheck {
    foreground: isize,
    password: bool,
    visible: Option<Area>,
    mask: Area,
}

impl WindowCheck {
    fn authorized(self, hwnd: isize) -> Option<(Area, Area)> {
        if hwnd == 0 || self.foreground != hwnd || self.password {
            return None;
        }
        let r = self.visible?;
        let m = self.mask;
        if m.0 <= r.0 && m.1 <= r.1 && m.2 >= r.2 && m.3 >= r.3 {
            return None;
        }
        Some((r, m))
    }
}

/// Both attachments share one authorization decision. Recheck after slow native reads.
fn window_files(
    hwnd: isize,
    inspect: impl Fn() -> Option<WindowCheck>,
    capture: impl FnOnce() -> Option<Shot>,
    words: impl FnOnce(Area) -> Option<String>,
) -> Option<Vec<Attachment>> {
    let (rect, mask) = inspect()?.authorized(hwnd)?;
    let shot = capture()?;
    let cropped = orbit_core::shot::window_shot(&[shot], Some(rect), &[mask], SEE_MAX_SIDE)?;
    let mut files = vec![Attachment {
        kind: AttachmentKind::Image,
        name: "window.png".into(),
        mime: "image/png".into(),
        data: base64::engine::general_purpose::STANDARD.encode(cropped.to_png()?),
    }];
    if inspect()?.authorized(hwnd)? != (rect, mask) {
        return None;
    }
    if let Some(data) = words(rect) {
        files.push(Attachment {
            kind: AttachmentKind::Text,
            name: "window.txt".into(),
            mime: "text/plain".into(),
            data,
        });
    }
    (inspect()?.authorized(hwnd)? == (rect, mask)).then_some(files)
}

/// FK-10: the buttons and text UI Automation reads in that window, as lines for the model. None when it reads too little
/// (Linux, or an app that tells assistive programs nothing). Never saved or logged.
fn window_words(shared: &pipeline::Shared, hwnd: isize, rect: Area) -> Option<String> {
    let items: Vec<orbit_core::companion::SeenItem> = shared
        .capture
        .uia
        .window_text(hwnd, std::time::Duration::from_millis(2000))
        .into_iter()
        .map(|c| (c.kind, c.name, c.rect))
        .collect();
    orbit_core::companion::window_text(&items, rect)
}

/// The app the panel opened over.
#[derive(Clone)]
pub struct Target {
    pub hwnd: isize,
    /// Full executable identifier used for privacy, independent of the command label.
    program: Option<String>,
    exe: String,
    /// Its friendly name, the only part the page sees.
    pub app: String,
    /// Windows keeps Orbit from typing into it (run as administrator).
    pub blocked: bool,
    /// A browser: a link opens in a new tab of this window.
    pub browser: bool,
}

impl App {
    pub(crate) fn apply_companion_privacy(&mut self, cfg: &Settings) {
        if self
            .companion
            .ctx
            .as_ref()
            .is_some_and(|c| !cfg.permits_context(c))
        {
            self.companion.ctx = None;
        }
        let program = self
            .companion
            .target
            .as_ref()
            .and_then(|t| t.program.as_deref());
        if !cfg.companion_see_window || program.is_none_or(|name| cfg.excludes(name)) {
            self.companion.see_ok.store(REVOKED, Ordering::SeqCst);
            self.companion.seen.store(false, Ordering::SeqCst);
            self.companion.point = None;
            if let Some(w) = self.companion.win.as_mut() {
                w.emit("companion-set", &json!({"stopSharing": true}));
            }
        }
    }

    fn companion_image(&self) -> String {
        std::fs::read_to_string(self.shared.store.dir.join(IMAGE_FILE))
            .ok()
            .filter(|s| valid_image(s.trim()).is_ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    /// Shows, moves or hides the companion to match the settings. Called after start-up, a settings save and the tray item.
    pub(crate) fn companion_sync(&mut self, target: &EventLoopWindowTarget<Ev>) {
        let cfg = self.shared.store.load_settings();
        if !cfg.companion {
            // A later explicit opt-in should also undo an earlier session-only hide.
            self.companion.hidden = false;
        }
        if !cfg.companion || self.companion.hidden {
            self.companion_panel_close();
            self.companion.saying = None;
            if let Some(w) = self.companion.win.as_mut() {
                w.hide();
            }
            self.refresh_tray_companion_text(cfg.companion);
            return;
        }
        let side = f64::from(cfg.companion_size);
        if self.companion.win.is_none() {
            let w = Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Companion,
                HTML,
                (side, side),
            );
            self.companion.win = Some(w);
            if let Some(w) = self.companion.win.as_ref() {
                platform::set_view_theme(&w.view, &w.window, self.theme);
            }
        }
        let saved = (cfg.companion_x != AUTO || cfg.companion_y != AUTO)
            .then_some((cfg.companion_x, cfg.companion_y));
        let (ax, ay) = match saved {
            Some((x, y)) => (f64::from(x), f64::from(y)),
            None => {
                let (p, _) = sys::screen::primary();
                (p.x + p.w / 2.0, p.y + p.h / 2.0)
            }
        };
        let m = sys::screen::monitor_at(ax, ay);
        let px = (side * m.scale).round();
        let work = Rect {
            x: m.work.x,
            y: m.work.y,
            w: m.work.w,
            h: m.work.h,
        };
        let (x, y) = place(work, m.scale, px, saved);
        let image = if cfg.companion_skin == "custom" {
            self.companion_image()
        } else {
            String::new()
        };
        let state = if self.companion.thinking {
            "thinking"
        } else {
            "idle"
        };
        self.companion.spot = (x, y, px);
        self.companion.work = Some((work, m.scale));
        let payload =
            json!({"skin": cfg.companion_skin, "image": image, "state": state, "pop": true});
        if let Some(w) = self.companion.win.as_mut() {
            w.emit("companion-set", &payload);
        }
        self.companion_layout();
        if let Some(w) = self.companion.win.as_mut() {
            if !w.visible {
                w.show();
            }
        }
        self.refresh_tray_companion_text(true);
    }

    /// Sizes the window for the character and, while it talks, its bubble, and tells the page where each goes.
    fn companion_layout(&mut self) {
        let Some((work, scale)) = self.companion.work else {
            return;
        };
        let (x, y, side) = self.companion.spot;
        let bubble = match (self.companion.panel, self.companion.saying) {
            (Some(h), _) => Some((PANEL_W, h)),
            (None, Some(_)) => Some((BUBBLE_W, BUBBLE_H)),
            (None, None) => None,
        };
        let f = frame(work, scale, x, y, side, bubble);
        let (bw, bh) = bubble.unwrap_or_default();
        let layout = json!({
            "size": side / scale, "cx": f.char_x, "cy": f.char_y,
            "bx": f.bubble_x, "by": f.bubble_y, "bw": bw, "bh": bh, "tail": f.tail_x, "below": f.below,
        });
        if let Some(w) = self.companion.win.as_mut() {
            // Grow before the page lays out (the bubble has room), shrink after it hid the bubble (nothing is cut off).
            let (_, _, ow, oh) = w.bounds();
            let grow = f.w >= ow && f.h >= oh;
            if grow {
                w.set_bounds(f.x, f.y, f.w, f.h);
            }
            let say = self
                .companion
                .panel
                .is_none()
                .then_some(self.companion.saying)
                .flatten();
            w.emit(
                "companion-set",
                &json!({"layout": layout, "say": say, "panel": self.companion.panel.is_some()}),
            );
            if !grow {
                w.set_bounds(f.x, f.y, f.w, f.h);
            }
        }
    }

    /// Shows the speech bubble (`greet`, `done`, `error`, `hello`). The page hides it again after a few seconds.
    pub(crate) fn companion_say(&mut self, what: &str) {
        let Some(s) = orbit_core::companion::SAYINGS
            .iter()
            .copied()
            .find(|s| *s == what)
        else {
            return;
        };
        if self.companion.panel.is_some() || self.companion.win.as_ref().is_none_or(|w| !w.visible)
        {
            return;
        }
        self.companion.saying = Some(s);
        self.companion_layout();
    }

    fn companion_quiet(&mut self) {
        if self.companion.saying.take().is_some() {
            self.companion_layout();
        }
    }

    pub(crate) fn refresh_tray_companion_text(&self, enabled: bool) {
        let ui = self.ui_lang;
        let shown = enabled && !self.companion.hidden;
        let text = if shown {
            "Hide companion"
        } else {
            "Show companion"
        };
        self.tray_companion
            .set_text(orbit_core::i18n::tr(ui, text, &[]));
    }

    /// The tray item: shows a hidden companion (turning it on if Settings had it off), or hides it.
    pub(crate) fn companion_toggle(&mut self, target: &EventLoopWindowTarget<Ev>) {
        let cfg = self.shared.store.load_settings();
        let shown = cfg.companion && !self.companion.hidden;
        if shown {
            self.companion.hidden = true;
        } else {
            self.companion.hidden = false;
            if !cfg.companion {
                if let Err(message) = self.enable_companion_from_tray(cfg) {
                    self.show_popup(
                        target,
                        crate::pipeline::Popup::Notice {
                            action: "Companion".into(),
                            message,
                        },
                        None,
                    );
                    return;
                }
            }
        }
        self.companion_sync(target);
    }

    /// FK-10 step 5: the companion shortcut. Opens the panel over the app in front (showing the character first if it was
    /// hidden with a right-click), or closes it when it is open. Nothing when the companion is off in Settings.
    pub(crate) fn companion_panel_key(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if !self.shared.store.load_settings().companion {
            return;
        }
        if self.companion.panel.is_some() {
            return self.companion_panel_close();
        }
        if self.companion.hidden {
            self.companion.hidden = false;
            self.companion_sync(target);
        }
        self.companion_panel_open_then(true);
    }

    /// The answer card changed: the companion thinks while it loads, then is pleased with a result or sorry about an error.
    pub(crate) fn companion_card(&mut self, kind: &str) {
        let was = self.companion.thinking;
        self.companion_thinking(kind == "loading");
        if was {
            match kind {
                "result" => self.companion_say("done"),
                "error" => self.companion_say("error"),
                _ => {}
            }
        }
    }

    /// The answer card is working (`true`) or done: the companion shows it is thinking.
    pub(crate) fn companion_thinking(&mut self, on: bool) {
        if self.companion.thinking == on {
            return;
        }
        self.companion.thinking = on;
        if let Some(w) = self.companion.win.as_mut() {
            let state = if on { "thinking" } else { "idle" };
            w.emit("companion-set", &json!({"state": state}));
        }
    }

    pub(crate) fn companion_ipc(&mut self, target: &EventLoopWindowTarget<Ev>, v: &Value) {
        let a = &v["a"];
        let current = self.companion.current(a[0].as_u64()).is_some();
        match v["ch"].as_str().unwrap_or("") {
            "companion-voice" => self.vc_command(target, a),
            "companion-ask"
            | "companion-continue"
            | "companion-insert"
            | "companion-open-link"
            | "companion-type-into"
            | "companion-new"
                if self.vc.busy() => {}
            "companion-open" => {
                // The companion never takes focus, so the app the user is in keeps its selection for the capture. From the
                // panel, the panel lets go of the keyboard first, so the capture reads that app.
                self.companion_panel_close();
                self.badge_hide();
                self.stop_speaking();
                self.ring_show(target, RingSource::Capture);
            }
            "companion-chat" => {
                self.companion_panel_close();
                self.toggle_chat(target);
            }
            "companion-panel" => {
                if self.companion.panel.is_some() {
                    self.companion_panel_close();
                } else {
                    self.companion_panel_open();
                }
            }
            "companion-panel-close" => self.companion_panel_close(),
            "companion-panel-size" => {
                if self.companion.panel.is_some() {
                    let h = panel_height(a[0].as_f64().unwrap_or(0.0));
                    if self.companion.panel != Some(h) {
                        self.companion.panel = Some(h);
                        self.companion_layout();
                    }
                }
            }
            "companion-type" => self.companion_type(true),
            "companion-focus" if a[0].as_u64() == Some(self.companion.serial) => {
                self.companion_type(true)
            }
            "companion-unshare" => {
                self.companion.see_ok.store(REVOKED, Ordering::SeqCst);
                if self
                    .cs
                    .review
                    .as_ref()
                    .is_some_and(|r| r.flow == orbit_core::privacy::Flow::Companion)
                {
                    self.dismiss();
                }
            }
            "companion-ask" => self.companion_ask(target, a),
            "companion-new" if a[0].as_u64() == Some(self.companion.session) => {
                self.cancel_companion()
            }
            "companion-stop" if current => {
                self.cancel_companion();
                if let Some(w) = self.companion.win.as_mut() {
                    w.emit("companion-stopped", &json!({"id": a[0]}));
                }
            }
            "companion-show-me" if current => self.companion_show_point(),
            "companion-insert" if current => {
                if let Some(text) = self.companion.reply.clone() {
                    self.companion_action(Action::Insert(text));
                }
            }
            "companion-open-link" if current => {
                if let Some(url) = self.companion.link.clone() {
                    self.companion_action(Action::Link(url));
                }
            }
            "companion-type-into" if current => {
                if let Some(cmd) = self.companion.command.clone() {
                    self.companion_action(Action::Command(cmd, false));
                }
            }
            "companion-copy" => {
                if let Some(t) = a[0].as_str().filter(|t| t.len() <= 200_000) {
                    clipboard::set_text(t);
                }
            }
            "companion-continue" => {
                // Carries the panel's conversation over to the chat window, where it goes on.
                if let Some(messages) = orbit_core::chat::parse_history(&a[0]) {
                    let Some(origin) = self.companion.origin.clone() else {
                        return;
                    };
                    let list: Vec<Value> = messages
                        .iter()
                        .map(|m| json!({"role": m.role, "content": m.content}))
                        .collect();
                    self.companion_panel_close();
                    if self.chat.as_ref().is_none_or(|c| !c.is_open()) {
                        self.toggle_chat(target);
                    }
                    if self.chat.is_some() {
                        self.shared.stop_chat();
                        self.chat_state.reset_new_chat();
                        self.chat_transfer = None;
                        self.chat_origin_meta = self.companion.origin_meta.clone();
                        self.chat_turn = None;
                        self.chat_stopped_turn = None;
                        self.chat_busy = false;
                        self.chat_ctx = None;
                        self.chat_saves = crate::chat_saves::ChatSaves::fresh(false);
                        self.chat_origin = Some(origin.clone());
                        let cfg = self.shared.store.load_settings();
                        self.chat_saves.eligible = cfg.chat_history;
                        if cfg.chat_history {
                            self.chat_saves.completed =
                                orbit_core::chat_history::sanitize_messages(&messages)
                                    .unwrap_or_default();
                        }
                        let info = self.chat_info_payload(&cfg);
                        if let Some(c) = self.chat.as_mut() {
                            c.emit("chat-info", &info);
                            c.emit("chat-load", &json!({"messages":list,"route":origin}));
                        }
                    }
                }
            }
            "companion-hide" => {
                self.companion.hidden = true;
                self.companion_sync(target);
            }
            "companion-say" => {
                if let Some(s) = a[0].as_str().filter(|s| valid_saying(s)) {
                    self.companion_say(s);
                }
            }
            "companion-quiet" => self.companion_quiet(),
            "companion-move" => {
                let dx = a[0].as_i64().unwrap_or(0).clamp(-4000, 4000) as i32;
                let dy = a[1].as_i64().unwrap_or(0).clamp(-4000, 4000) as i32;
                self.companion_quiet();
                self.companion_panel_close();
                let (x, y, side) = self.companion.spot;
                self.companion.spot = (x + dx, y + dy, side);
                if let Some(w) = self.companion.win.as_ref() {
                    let (_, _, ww, hh) = w.bounds();
                    w.set_bounds(x + dx, y + dy, ww, hh);
                }
            }
            "companion-drop" => {
                if self.companion.win.is_none() {
                    return;
                }
                let (x, y, _) = self.companion.spot;
                let mut cfg = self.shared.store.load_settings();
                cfg.companion_x = x;
                cfg.companion_y = y;
                let _ = self.shared.store.save_settings(&cfg);
                self.companion_sync(target); // pulls it back on screen if it was dropped past an edge
            }
            _ => {}
        }
    }

    /// A click on the character: the chat panel opens over it, without taking the keyboard (a click in its box does).
    fn companion_panel_open(&mut self) {
        self.companion_panel_open_then(false);
    }

    /// Opens the panel; with `typing` (the shortcut) its box then takes the keyboard, but only after the password check
    /// below has read the app the user was in, so that check never sees the panel's own box.
    fn companion_panel_open_then(&mut self, typing: bool) {
        if self.companion.win.as_ref().is_none_or(|w| !w.visible) {
            return;
        }
        let cfg = self.shared.store.load_settings();
        self.vc_end(false);
        self.cancel_companion();
        // The window a command from the panel is typed into. Kept on this machine: only its name goes to the page.
        let hwnd = sys::keys::grab_foreground();
        self.companion.target = if sys::keys::foreground_is_self() {
            None
        } else {
            sys::input::foreground()
                .filter(|(exe, _)| !exe.is_empty() && hwnd == sys::keys::grab_foreground())
                .map(|(exe, blocked)| Target {
                    hwnd,
                    program: crate::profile_lookup::verified_program(hwnd),
                    app: app_label(&exe),
                    blocked,
                    browser: is_browser(&exe),
                    exe,
                })
        };
        self.companion.ctx = self
            .companion
            .target
            .as_ref()
            .filter(|t| !t.blocked && t.program.as_ref().is_some_and(|p| !cfg.excludes(p)))
            .and_then(|t| context_now(&cfg, t.hwnd));
        // FK-10: the window's picture goes with a question only if no password box has focus there. UI Automation can
        // take a moment. Each request also checks focus before and after capturing.
        let see = cfg.companion_see_window
            && self
                .companion
                .target
                .as_ref()
                .is_some_and(|t| t.can_capture(&cfg));
        #[cfg(target_os = "linux")]
        let see = see && !sys::wayland::active();
        let ok = Arc::new(AtomicU8::new(if see { PENDING } else { REVOKED }));
        self.companion.see_ok.store(REVOKED, Ordering::SeqCst);
        self.companion.see_ok = ok.clone();
        let proxy = self.proxy.clone();
        self.companion.serial += 1;
        let session = self.companion.serial;
        self.companion.session = session;
        let take_keys = move || {
            let body = json!({"ch": "companion-focus", "a": [session]}).to_string();
            let _ = proxy.send_event(Ev::Ipc(Win::Companion, body));
        };
        if see {
            let shared = self.shared.clone();
            let target = self.companion.target.clone();
            self.rt.spawn_blocking(move || {
                if ok.load(Ordering::SeqCst) == PENDING
                    && target.is_some_and(|t| t.can_capture(&shared.store.load_settings()))
                    && !shared.capture.uia.password_focused()
                {
                    let _ =
                        ok.compare_exchange(PENDING, ALLOWED, Ordering::SeqCst, Ordering::SeqCst);
                }
                if typing {
                    take_keys();
                }
            });
        } else if typing {
            take_keys();
        }
        let target =
            self.companion.target.as_ref().map(
                |t| json!({"app": t.app, "blocked": t.blocked, "browser": t.browser, "see": see}),
            );
        self.companion.saying = None;
        self.companion.panel = Some(orbit_core::companion::PANEL_MIN_H);
        if let Some(w) = self.companion.win.as_mut() {
            w.emit(
                "companion-set",
                &json!({"target": target, "session": session}),
            );
        }
        self.companion_layout();
    }

    fn cancel_companion(&mut self) {
        self.companion.invalidate();
        self.companion_thinking(false);
    }

    fn companion_action(&mut self, action: Action) {
        let Some(turn) = self.companion.turn.clone() else {
            return;
        };
        let Some(t) = turn.target.as_ref().filter(|t| !t.blocked && t.hwnd != 0) else {
            return;
        };
        let panel = self.companion.win.as_ref().map_or(0, Overlay::native_id);
        if !turn.still_here(panel) {
            self.cancel_companion();
            return;
        }
        // Only release our own focus. Never pull the target in front of a third app.
        if self.companion.fg == t.hwnd {
            self.companion_type(false);
        }
        let shared = self.shared.clone();
        self.rt.spawn_blocking(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let current =
                || turn.target.as_ref().is_some_and(Target::focused) && !turn.cancel.is_cancelled();
            let ok = turn.perform(&action, Target::focused, |step| {
                match step {
                    Step::NewTab => {
                        if sys::input::press_key("ctrl+t").is_err() {
                            return false;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    Step::Text(text) => return sys::input::type_text_if(text, current),
                    Step::Enter => sys::input::type_text("\n"),
                    Step::Open(url) => return sys::shell::open_url(url),
                    Step::Paste(text) => return shared.capture.replace_selection_if(text, current),
                }
                true
            });
            let ran = ok && matches!(action, Action::Link(_) | Action::Command(_, true));
            shared.send(Ev::Chat(
                "companion-typed",
                json!({"id": turn.serial, "ok": ok, "ran": ran}),
            ));
        });
    }

    pub(crate) fn companion_panel_close(&mut self) {
        if self.companion.panel.is_none() {
            return;
        }
        self.vc_end(false);
        self.cancel_companion();
        self.companion.see_ok.store(REVOKED, Ordering::SeqCst);
        self.companion_type(false);
        self.companion.panel = None;
        self.companion_layout();
    }

    /// The panel's box takes the keyboard (`true`) or gives it back to the app the user was in.
    fn companion_type(&mut self, on: bool) {
        if self.companion.typing == on || (on && self.companion.panel.is_none()) {
            return;
        }
        self.companion.typing = on;
        if on {
            self.companion.fg = sys::keys::grab_foreground();
        }
        let mut had_focus = false;
        if let Some(w) = self.companion.win.as_mut() {
            had_focus = !on && w.is_focused();
            w.set_focusable(on);
            w.emit("companion-typing", &json!(on));
        }
        if had_focus {
            sys::keys::restore_foreground(self.companion.fg);
        }
    }

    fn consume_panel_task(&mut self, id: u64) {
        if let Some(w) = self.companion.win.as_mut() {
            w.emit("companion-stopped", &json!({"id": id, "launched": true}));
        }
        self.companion_panel_close();
    }

    fn launch_panel_app(&mut self, id: u64, name: String) {
        let turn = Turn {
            serial: id,
            target: self.companion.target.clone(),
            cancel: CancellationToken::new(),
        };
        self.companion.turn = Some(turn.clone());
        self.companion_thinking(true);
        let shared = self.shared.clone();
        let panel = self.companion.win.as_ref().map_or(0, Overlay::native_id);
        self.rt.spawn_blocking(move || {
            let launched = sys::shell::launch_installed(&name, || {
                !turn.cancel.is_cancelled() && turn.still_here(panel)
            });
            if !turn.cancel.is_cancelled() {
                shared.send(Ev::Chat(
                    "companion-launch",
                    json!({"id": id, "ok": launched}),
                ));
            }
        });
    }

    pub(crate) fn review_companion_action(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        id: u64,
        action: PanelAction,
    ) {
        if self.companion.current(Some(id)).is_none() {
            return;
        }
        if !std::mem::take(&mut self.companion.may_propose) {
            self.companion_chat_event("companion-stopped", &json!({"id":id}));
            return;
        }
        self.dispatch_panel_action(target, id, action, true);
    }

    fn dispatch_panel_action(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        id: u64,
        action: PanelAction,
        proposed: bool,
    ) {
        use orbit_core::control_model::{control_route, route_label};
        let cfg = self.shared.store.load_settings();
        let error = if self.agent_busy() {
            Some("Computer control is already running. Press Esc to stop it.")
        } else if matches!(action, PanelAction::Plan(_)) && !cfg.agent_control {
            Some("Turn on Computer control in Settings > Voice to run this task.")
        } else {
            None
        };
        if let Some(message) = error {
            self.cancel_companion();
            if let Some(w) = self.companion.win.as_mut() {
                w.emit("companion-error", &json!({"id":id,"message":message}));
            }
            return;
        }
        if proposed {
            let panel = self.companion.win.as_ref().map_or(0, Overlay::native_id);
            let valid = || {
                self.companion.panel.is_some()
                    && !self.vc.busy()
                    && self
                        .companion
                        .current(Some(id))
                        .is_some_and(|t| t.still_here(panel))
                    && (!self.companion.seen.load(Ordering::SeqCst)
                        || !window_revoked(&self.companion.see_ok))
            };
            let tr = |s: &str| orbit_core::i18n::tr(self.ui_lang, s, &[]);
            let (prompt, detail) = match &action {
                PanelAction::Open(name) => (tr("Open this installed app?"), name.clone()),
                PanelAction::Plan(task) => {
                    let route = match control_route(&cfg) {
                        Ok(route) => route_label(&route),
                        Err(message) => {
                            self.companion_chat_event(
                                "companion-error",
                                &json!({"id":id,"message":message}),
                            );
                            return;
                        }
                    };
                    (
                        tr("Send this request to the control model for a plan?"),
                        format!("{route}\n\n{task}"),
                    )
                }
            };
            if !valid()
                || !sys::dialog::ask_yes_no("Orbit", &prompt, &detail)
                || !valid()
                || self.shared.store.load_settings() != cfg
            {
                self.companion_chat_event("companion-stopped", &json!({"id":id}));
                return;
            }
            self.cancel_companion();
        }
        match action {
            PanelAction::Open(name) => self.launch_panel_app(id, name),
            PanelAction::Plan(task) => {
                self.consume_panel_task(id);
                self.start_agent(target, task);
            }
        }
    }

    /// Route the validated user turn before any window capture or provider request.
    fn companion_ask(&mut self, target: &EventLoopWindowTarget<Ev>, a: &Value) {
        let manual = a[4].as_bool() != Some(false);
        let Some(id) = a[0].as_u64() else { return };
        if !self.companion.accept_question(a[3].as_u64(), id) {
            return;
        }
        self.cancel_companion();
        let fits = a[1]
            .as_array()
            .is_some_and(|l| l.len() <= PANEL_MAX_MESSAGES);
        match orbit_core::chat::parse_chat(&a[1]).filter(|_| fits) {
            None => {
                if let Some(w) = self.companion.win.as_mut() {
                    w.emit(
                        "companion-error",
                        &json!({"id": id, "message": "That message cannot be sent."}),
                    );
                }
            }
            Some(mut messages) => {
                let shared = self.shared.clone();
                let cfg = shared.store.load_settings();
                let intent = panel_intent(&messages, &a[4]);
                match intent {
                    CompanionIntent::Open(name) => {
                        return self.dispatch_panel_action(
                            target,
                            id,
                            PanelAction::Open(name),
                            false,
                        )
                    }
                    CompanionIntent::Control => {
                        if let Some(last) = messages.last() {
                            self.dispatch_panel_action(
                                target,
                                id,
                                PanelAction::Plan(last.content.clone()),
                                false,
                            );
                        }
                        return;
                    }
                    CompanionIntent::Guide => self.companion.guiding = true,
                    CompanionIntent::Answer => {
                        self.companion.may_propose =
                            !manual && messages.last().is_some_and(|m| m.attachments.is_none())
                    }
                }
                let info = pipeline::chat_info(&cfg);
                if let Err(message) =
                    pipeline::accept_chat(&mut self.companion.origin, messages.len(), &info, &info)
                {
                    if let Some(w) = self.companion.win.as_mut() {
                        w.emit("companion-error", &json!({"id":id,"message":message}));
                    }
                    return;
                }
                let route = orbit_core::privacy::Route::resolve(&cfg, None);
                self.companion.origin_meta = Some((
                    route.provider,
                    route.destination.host,
                    route.port,
                    route.destination.local,
                ));
                let mut ctx = self
                    .companion
                    .ctx
                    .clone()
                    .filter(|c| cfg.permits_context(c));
                // FK-10: the page's chip says the window goes with the question (the user can take it off).
                // The panel accepts typed history only. Never trust page-supplied attachments.
                for message in &mut messages {
                    message.attachments = None;
                }
                let allowed = self.companion.see_ok.clone();
                let requested = self.companion.panel.is_some()
                    && sharing_allowed(
                        &allowed,
                        shared.store.load_settings().companion_see_window,
                        a[2].as_bool() == Some(true),
                    );
                let target = self
                    .companion
                    .target
                    .clone()
                    .filter(|t| requested && !t.blocked && t.hwnd != 0);
                let panel = self.companion.win.as_ref().map_or(0, Overlay::native_id);
                // UIA/AT-SPI must inspect the target's focus, never the panel's input.
                if target.as_ref().is_some_and(|t| t.hwnd == self.companion.fg)
                    && self.companion.typing
                    && sys::keys::grab_foreground() == panel
                {
                    self.companion_type(false);
                }
                let seen = Arc::new(AtomicBool::new(false));
                self.companion.seen = seen.clone();
                let turn = Turn {
                    serial: self.companion.serial,
                    target: self.companion.target.clone(),
                    cancel: shared.begin_chat(ChatTo::Companion),
                };
                self.companion.turn = Some(turn.clone());
                self.companion_thinking(true);
                self.rt.spawn(async move {
                    if let Some(t) = target {
                        let s = shared.clone();
                        let permission = allowed.clone();
                        let cancel = turn.cancel.clone();
                        let files = tokio::task::spawn_blocking(move || {
                            let hwnd = t.hwnd;
                            // X11 focus restoration is asynchronous. Stop waiting on any third app.
                            #[cfg(target_os = "linux")]
                            for _ in 0..10 {
                                if sys::keys::grab_foreground() != panel {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_millis(10));
                            }
                            window_files(
                                hwnd,
                                || {
                                    if cancel.is_cancelled()
                                        || panel == 0
                                        || sys::keys::grab_foreground() != hwnd
                                        || sys::input::foreground()? != (t.exe.clone(), false)
                                        || permission.load(Ordering::SeqCst) != ALLOWED
                                        || !t.can_capture(&s.store.load_settings())
                                    {
                                        return None;
                                    }
                                    Some(WindowCheck {
                                        password: s.capture.uia.password_focused(),
                                        visible: sys::keys::visible_target(hwnd, panel),
                                        mask: sys::keys::window_rect(panel)?,
                                        foreground: sys::keys::grab_foreground(),
                                    })
                                },
                                || sys::shots::capture_window(hwnd),
                                |rect| window_words(&s, hwnd, rect),
                            )
                        })
                        .await
                        .unwrap_or_default();
                        if let (Some(last), Some(files)) = (messages.last_mut(), files) {
                            if allowed.load(Ordering::SeqCst) == ALLOWED
                                && turn.target.as_ref().is_some_and(|target| {
                                    target.can_capture(&shared.store.load_settings())
                                })
                            {
                                last.attachments = Some(files);
                                seen.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                    // A failed capture can indicate a focus change even if focus has since returned.
                    if requested && !seen.load(Ordering::SeqCst) {
                        ctx = None;
                    }
                    if let Some(request) = turn.after_capture(|turn| async move {
                        if !turn.still_here(panel) {
                            shared.send(Ev::Chat("companion-stopped", json!({"id": turn.serial})));
                            return;
                        }
                        pipeline::run_chat(
                            shared,
                            turn.serial,
                            pipeline::ChatDraft {
                                messages,
                                context: ctx,
                                window_program: turn.target.and_then(|t| t.program),
                                window_permission: Some(allowed),
                                selection: orbit_core::chat_route::ChatSelection::FollowSettings,
                                transfer: None,
                            },
                            info,
                            ChatTo::Companion,
                            turn.cancel,
                            manual,
                            None,
                        )
                        .await;
                    }) {
                        request.await;
                    }
                });
            }
        }
    }

    /// A step of the panel's chat turn, from the pipeline.
    pub(crate) fn companion_chat_event(&mut self, ch: &str, payload: &Value) {
        let Some(turn) = self.companion.current(payload["id"].as_u64()).cloned() else {
            return;
        };
        let panel = self.companion.win.as_ref().map_or(0, Overlay::native_id);
        if ch == "companion-launch" {
            if payload["ok"] == true {
                self.consume_panel_task(turn.serial);
            } else {
                self.cancel_companion();
                if let Some(w) = self.companion.win.as_mut() {
                    w.emit("companion-error", &json!({"id": turn.serial, "message": "Could not open the app. Try its full installed name."}));
                }
            }
            return;
        }
        if ch != "companion-typed" && (ch == "companion-stopped" || !turn.still_here(panel)) {
            self.cancel_companion();
            if let Some(w) = self.companion.win.as_mut() {
                w.emit("companion-stopped", &json!({"id": turn.serial}));
            }
            return;
        }
        if ch != "companion-delta" && ch != "companion-typed" {
            self.companion.may_propose = false;
            self.companion_thinking(false);
        }
        let mut payload = payload.clone();
        let mut run = None;
        let mut open = None;
        let mut point = false;
        if ch == "companion-done" {
            self.companion.guiding |= payload["guidance"] == true;
            if payload["windowIncluded"] != true {
                self.companion.seen.store(false, Ordering::SeqCst);
            }
            let text = payload["text"].as_str().unwrap_or("").to_string();
            let eligible = turn
                .target
                .as_ref()
                .is_some_and(|t| !t.blocked && t.hwnd != 0);
            if eligible && self.companion.seen.load(Ordering::SeqCst) {
                self.companion.point = orbit_core::companion::point_of(&text);
                if let Some((name, _)) = &self.companion.point {
                    payload["point"] = json!(name);
                    point = true;
                }
                self.companion.reply = orbit_core::companion::reply_of(&text);
                if self.companion.reply.is_some() {
                    payload["reply"] = json!(true);
                }
            }
            let auto = self.shared.store.load_settings().companion_auto_run;
            // A suggested reply is always click-only, even if it contains a URL or fenced code.
            let actionable =
                eligible && !self.companion.guiding && !point && self.companion.reply.is_none();
            if let Some(url) = link_to_open(&text).filter(|_| actionable) {
                self.companion.link = Some(url.clone());
                payload["link"] = json!(url);
                payload["auto"] = json!(auto);
                if auto {
                    open = Some(url);
                }
            } else if let Some(cmd) = command_to_type(&text).filter(|_| actionable) {
                self.companion.command = Some(cmd.clone());
                let risky = risky_command(&cmd);
                let auto_run = auto && !risky;
                payload["command"] = json!(cmd);
                payload["auto"] = json!(auto_run);
                payload["held"] = json!(auto && risky);
                if auto_run {
                    run = Some(cmd);
                }
            }
        }
        if let Some(w) = self.companion.win.as_mut() {
            w.emit(ch, &payload);
            let mood = match ch {
                "companion-done" => "happy",
                "companion-error" => "sad",
                _ => return,
            };
            w.emit("companion-set", &json!({"mood": mood}));
        }
        if let Some(cmd) = run {
            self.companion_action(Action::Command(cmd, true));
        }
        if let Some(url) = open {
            self.companion_action(Action::Link(url));
        }
        if point {
            self.companion_show_point();
        }
    }

    /// FK-10: draws a frame around the spot the last answer pointed at, in the window the panel opened over: the item of
    /// that name UI Automation finds there, else the percent point the model read from the picture. Never clicks.
    fn companion_show_point(&mut self) {
        let (Some((name, pct)), Some(turn)) =
            (self.companion.point.clone(), self.companion.turn.clone())
        else {
            return;
        };
        let shared = self.shared.clone();
        self.rt.spawn_blocking(move || {
            let Some(t) = turn.target.as_ref() else {
                return;
            };
            if turn.cancel.is_cancelled()
                || !t.focused()
                || !t.can_capture(&shared.store.load_settings())
            {
                return;
            }
            let area = sys::keys::window_rect(t.hwnd).and_then(|rect| {
                let items: Vec<orbit_core::companion::SeenItem> = shared
                    .capture
                    .uia
                    .window_text(t.hwnd, std::time::Duration::from_millis(2000))
                    .into_iter()
                    .map(|c| (c.kind, c.name, c.rect))
                    .collect();
                orbit_core::companion::find_item(&items, &name)
                    .or_else(|| pct.map(|p| orbit_core::companion::spot_at(rect, p, (36, 18))))
            });
            shared.send(Ev::CompanionSpot(turn.serial, area));
        });
    }

    /// FK-10: the frame itself, a click-through window around `area` for 4.4 s; the panel hears whether it showed.
    pub(crate) fn companion_spot(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        serial: u64,
        area: Option<(i32, i32, i32, i32)>,
    ) {
        let Some(turn) = self.companion.current(Some(serial)) else {
            return;
        };
        if !turn.target.as_ref().is_some_and(Target::focused) {
            return;
        }
        if let Some(w) = self.companion.win.as_mut() {
            w.emit(
                "companion-spot",
                &json!({"id": serial, "ok": area.is_some()}),
            );
        }
        let Some((l, t, r, b)) = area else { return };
        const PAD: i32 = 12;
        if self.spot.is_none() {
            let html = include_str!("../../../ui/spotlight/spotlight.html");
            let f = Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Spot,
                html,
                (96.0, 96.0),
            );
            f.click_through();
            self.spot = Some(f);
        }
        if let Some(f) = self.spot.as_mut() {
            f.set_bounds(
                l - PAD,
                t - PAD,
                (r - l + 2 * PAD) as u32,
                (b - t + 2 * PAD) as u32,
            );
            f.show();
            f.eval("play()"); // after show: a hidden page does not run animations
        }
        self.spot_hide = Some(std::time::Instant::now() + std::time::Duration::from_millis(4500));
        self.update_ticking();
    }

    /// From Settings: stores the picture for the custom character. Returns the page's answer.
    pub(crate) fn companion_set_image(&mut self, data_url: &Value) -> Value {
        let s = data_url.as_str().unwrap_or("");
        if s.is_empty() {
            let _ = std::fs::remove_file(self.shared.store.dir.join(IMAGE_FILE));
            let _ = self.proxy.send_event(Ev::CompanionSync);
            return json!({"ok": true});
        }
        if let Err(e) = valid_image(s) {
            return json!({"ok": false, "error": e});
        }
        let saved = std::fs::create_dir_all(&self.shared.store.dir)
            .and_then(|_| std::fs::write(self.shared.store.dir.join(IMAGE_FILE), s));
        match saved {
            Ok(()) => {
                let _ = self.proxy.send_event(Ev::CompanionSync);
                json!({"ok": true})
            }
            Err(e) => json!({"ok": false, "error": e.to_string()}),
        }
    }

    pub(crate) fn companion_has_image(&self) -> bool {
        !self.companion_image().is_empty()
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    use orbit_core::chat::{ChatMessage, Role};

    #[test]
    fn only_send_can_launch_the_latest_validated_request() {
        let messages = orbit_core::chat::parse_chat(&json!([
            {"role":"user", "content":"mở notepad"},
            {"role":"assistant", "content":"open Paint"},
            {"role":"user", "content":"where is Save?"}
        ]))
        .unwrap();
        let first = &messages[..1];
        use CompanionIntent::*;
        assert_eq!(panel_intent(first, &json!(false)), Open("notepad".into()));
        assert_eq!(panel_intent(first, &json!(true)), Answer);
        assert_eq!(panel_intent(first, &Value::Null), Answer);
        assert_eq!(panel_intent(&messages[..2], &json!(false)), Answer);
        assert_eq!(panel_intent(&messages, &json!(false)), Guide);
    }

    const CLEAR: WindowCheck = WindowCheck {
        foreground: 42,
        password: false,
        visible: Some((1, 0, 4, 2)),
        mask: (3, 1, 5, 2),
    };

    fn synthetic() -> Option<Shot> {
        Some(Shot {
            x: 0,
            y: 0,
            width: 5,
            height: 2,
            scale: 1.0,
            rgba: vec![255; 40],
        })
    }

    fn mock_request(files: Option<Vec<Attachment>>) -> Value {
        let message = ChatMessage {
            role: Role::User,
            content: "question".into(),
            attachments: files,
        };
        let request = orbit_core::chat::build_chat_request(&[message]);
        orbit_providers::openai::message(&request.messages.unwrap()[0])
    }

    #[test]
    fn pc03_unverified_or_excluded_targets_never_start_native_reads() {
        let cfg = orbit_core::settings::Settings {
            share_context: true,
            companion_see_window: true,
            excluded_apps: vec!["Secret".into()],
            ..Default::default()
        };
        for (program, live) in [
            (Some("Secret"), Some("Secret")),
            (Some("Safe"), Some("Secret")),
            (Some("Safe"), None),
            (None, None),
        ] {
            let reads = std::cell::Cell::new(0);
            let files = window_files(
                42,
                || {
                    if !capture_allowed(&cfg, program, live) {
                        return None;
                    }
                    reads.set(reads.get() + 1);
                    Some(CLEAR)
                },
                || panic!("capture"),
                |_| panic!("accessibility"),
            );
            assert_eq!(reads.get(), 0);
            assert_eq!(mock_request(files)["content"], "question");
        }
        assert!(capture_allowed(&cfg, Some("Safe"), Some("Safe")));
    }

    #[test]
    fn pc03_switch_after_screenshot_skips_accessibility_read() {
        let switched = std::cell::Cell::new(false);
        let reads = std::cell::Cell::new(0);
        let files = window_files(
            42,
            || (!switched.get()).then_some(CLEAR),
            || {
                switched.set(true);
                synthetic()
            },
            |_| {
                reads.set(reads.get() + 1);
                Some("private".into())
            },
        );
        assert!(files.is_none());
        assert_eq!(
            reads.get(),
            0,
            "accessibility must not run after losing the target"
        );
    }

    #[test]
    fn missing_minimized_obscured_or_switched_targets_send_text_only() {
        for state in [
            None,
            Some(WindowCheck {
                visible: None,
                ..CLEAR
            }),
            Some(WindowCheck {
                mask: (0, 0, 6, 3),
                ..CLEAR
            }),
            Some(WindowCheck {
                foreground: 77,
                ..CLEAR
            }),
            Some(WindowCheck {
                password: true,
                ..CLEAR
            }),
        ] {
            let files = window_files(
                42,
                || state,
                || panic!("unexpected capture"),
                |_| panic!("unexpected UIA"),
            );
            assert_eq!(
                mock_request(files),
                json!({"role":"user","content":"question"})
            );
        }
        assert!(WindowCheck {
            foreground: 0,
            ..CLEAR
        }
        .authorized(0)
        .is_none());
    }

    #[test]
    fn password_focus_switch_or_geometry_change_discards_both_files() {
        for after in [
            WindowCheck {
                password: true,
                ..CLEAR
            },
            WindowCheck {
                foreground: 7,
                ..CLEAR
            },
            WindowCheck {
                visible: None,
                ..CLEAR
            },
            WindowCheck {
                visible: Some((0, 0, 4, 2)),
                ..CLEAR
            },
            WindowCheck {
                mask: (0, 0, 1, 1),
                ..CLEAR
            },
        ] {
            let first = std::cell::Cell::new(true);
            let files = window_files(
                42,
                || Some(if first.replace(false) { CLEAR } else { after }),
                synthetic,
                |_| Some("private".into()),
            );
            assert_eq!(mock_request(files)["content"], "question");
        }
    }

    #[test]
    fn disabled_sharing_or_dismissed_chip_vetoes_capture() {
        let permission = AtomicU8::new(ALLOWED);
        assert!(sharing_allowed(&permission, true, true));
        assert!(!sharing_allowed(&permission, false, true));
        assert!(!sharing_allowed(&permission, true, false));
        for state in [PENDING, REVOKED] {
            permission.store(state, Ordering::SeqCst);
            assert!(!sharing_allowed(&permission, true, true));
        }
    }

    #[test]
    fn approved_window_is_cropped_and_companion_masked() {
        let files =
            window_files(42, || Some(CLEAR), synthetic, |_| Some("safe label".into())).unwrap();
        assert_eq!(files.len(), 2);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&files[0].data)
            .unwrap();
        let image = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (3, 2));
        assert_eq!(image.get_pixel(0, 0).0, [255; 4]);
        assert_eq!(image.get_pixel(2, 1).0, [128, 128, 128, 255]);
        let body = mock_request(Some(files));
        assert!(body["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("safe label"));
        assert_eq!(body["content"][1]["type"], "image_url");
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;

    fn turn(hwnd: isize) -> Turn {
        Turn {
            serial: 1,
            cancel: CancellationToken::new(),
            target: Some(Target {
                hwnd,
                program: Some("app".into()),
                exe: "app".into(),
                app: "App".into(),
                blocked: false,
                browser: true,
            }),
        }
    }

    #[test]
    fn queued_question_cannot_use_a_reopened_panel_or_replay_an_id() {
        let mut state = CompanionState {
            panel: Some(120.0),
            session: 4,
            serial: 4,
            ..Default::default()
        };
        assert!(!state.accept_question(Some(1), 5));
        assert!(state.accept_question(Some(4), 5));
        assert!(!state.accept_question(Some(4), 5));
        state.panel = None;
        assert!(!state.accept_question(Some(4), 6));
    }

    #[test]
    fn stop_during_capture_prevents_send() {
        let mut state = CompanionState {
            turn: Some(turn(42)),
            ..Default::default()
        };
        let pending = state.turn.clone().unwrap();
        let (release, wait) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            wait.recv().unwrap();
            let mut requests = 0;
            pending.after_capture(|_| requests += 1);
            requests
        });
        state.invalidate();
        release.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), 0);
    }

    #[test]
    fn delayed_reply_spot_and_workers_cannot_cross_reopen() {
        let old = turn(42);
        let mut state = CompanionState {
            turn: Some(old.clone()),
            ..Default::default()
        };
        state.invalidate();
        state.turn = Some(Turn {
            serial: 2,
            ..turn(43)
        });
        assert!(state.current(Some(1)).is_none());
        assert!(state.current(None).is_none());
        assert!(state.current(Some(2)).is_some());
        for action in [
            Action::Command("dir".into(), true),
            Action::Link("https://example.org".into()),
            Action::Insert("hello".into()),
        ] {
            assert!(!old.perform(&action, |_| true, |_| panic!("stale input")));
        }
    }

    #[test]
    fn reject_unknown_blocked_and_changed_focus_between_steps() {
        let mut blocked = turn(42);
        blocked.target.as_mut().unwrap().blocked = true;
        for t in [
            turn(0),
            blocked,
            Turn {
                target: None,
                ..turn(42)
            },
        ] {
            assert!(!t.perform(
                &Action::Insert("hello".into()),
                |_| true,
                |_| panic!("unsafe paste")
            ));
        }
        let mut sent = vec![];
        let mut checks = 0;
        let action = Action::Link("https://example.org".into());
        assert!(!turn(42).perform(
            &action,
            |_| {
                checks += 1;
                checks == 1
            },
            |step| {
                sent.push(step);
                true
            }
        ));
        assert_eq!(sent, [Step::NewTab]);
    }

    #[test]
    fn risky_commands_wait_and_cancellation_prevents_enter() {
        let t = turn(42);
        let risky = Action::Command("shutdown /s".into(), true);
        assert!(!t.perform(&risky, |_| true, |_| panic!("auto-run")));
        let manual = Action::Command("shutdown /s".into(), false);
        let mut sent = vec![];
        assert!(t.perform(
            &manual,
            |_| true,
            |s| {
                sent.push(s);
                true
            }
        ));
        assert_eq!(sent, [Step::Text("shutdown /s")]);
        let auto = Action::Command("dir".into(), true);
        assert!(!t.perform(
            &auto,
            |_| true,
            |s| {
                assert_eq!(s, Step::Text("dir"));
                t.cancel.cancel();
                true
            }
        ));
    }

    #[test]
    fn explicit_insert_is_one_paste_without_enter() {
        let mut sent = vec![];
        let action = Action::Insert("hello".into());
        assert!(turn(42).perform(
            &action,
            |_| true,
            |step| {
                sent.push(step);
                true
            }
        ));
        assert_eq!(sent, [Step::Paste("hello")]);
    }
}
