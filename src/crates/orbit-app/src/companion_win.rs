//! Fork: the companion window, a character in a corner of the screen (see `orbit_core::companion`). It shows moods, says a
//! few words in a speech bubble, and a click opens a small chat panel over it.
use crate::overlay::{Overlay, Win};
use crate::pipeline::{self, ChatTo};
use crate::{clipboard, context_now, platform, sys, App, Ev, RingSource};
use orbit_core::chat::{Attachment, AttachmentKind};
use orbit_core::companion::{
    app_label, command_to_type, frame, is_browser, link_to_open, panel_height, place,
    risky_command, valid_command, valid_image, valid_link, valid_saying, Rect, AUTO, BUBBLE_H,
    BUBBLE_W, PANEL_MAX_MESSAGES, PANEL_W, SEE_MAX_SIDE,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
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
    pub ctx: Option<String>,
    /// That app's window, for a command or a link from the panel.
    pub target: Option<Target>,
    /// FK-10: no password box had focus in that window when the panel opened, so its picture may go with a question.
    /// False until checked, and while unknown.
    pub see_ok: Arc<AtomicBool>,
    /// FK-10: the last question carried the window, so a `Point:` line in its answer is drawn.
    pub seen: bool,
    /// FK-10: where the last answer pointed (name, and percent of the window), for "Show me where".
    pub point: Option<(String, Option<(f64, f64)>)>,
    /// FK-10 step 4: the chat reply the last answer suggested, for "Insert into <app>".
    pub reply: Option<String>,
}

/// FK-10: the picture of the window the panel opened over, as base64 PNG for the model. Orbit's own windows (`hide`) are
/// painted grey. Never saved or logged.
fn window_png(hwnd: isize, hide: &[(i32, i32, i32, i32)]) -> Option<String> {
    use base64::Engine;
    let shots = sys::shots::capture_all();
    let shot =
        orbit_core::shot::window_shot(&shots, sys::keys::window_rect(hwnd), hide, SEE_MAX_SIDE)?;
    shot.to_png()
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
}

/// FK-10: the buttons and text UI Automation reads in that window, as lines for the model. None when it reads too little
/// (Linux, or an app that tells assistive programs nothing). Never saved or logged.
fn window_words(shared: &pipeline::Shared, hwnd: isize) -> Option<String> {
    let rect = sys::keys::window_rect(hwnd)?;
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
    /// Its friendly name, the only part the page sees.
    pub app: String,
    /// Windows keeps Orbit from typing into it (run as administrator).
    pub blocked: bool,
    /// A browser: a link opens in a new tab of this window.
    pub browser: bool,
}

impl App {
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
        let mut cfg = self.shared.store.load_settings();
        let shown = cfg.companion && !self.companion.hidden;
        if shown {
            self.companion.hidden = true;
        } else {
            self.companion.hidden = false;
            if !cfg.companion {
                cfg.companion = true;
                let _ = self.shared.store.save_settings(&cfg);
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
        match v["ch"].as_str().unwrap_or("") {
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
            "companion-ask" => self.companion_ask(a),
            "companion-show-me" => self.companion_show_point(),
            "companion-insert" => self.companion_insert(),
            "companion-open-link" => {
                if let Some(u) = a[0].as_str() {
                    self.companion_open_link(u);
                }
            }
            "companion-type-into" => {
                if let Some(t) = a[0].as_str() {
                    self.companion_type_into(t, false);
                }
            }
            "companion-stop" => self.shared.stop_chat_in(ChatTo::Companion),
            "companion-copy" => {
                if let Some(t) = a[0].as_str().filter(|t| t.len() <= 200_000) {
                    clipboard::set_text(t);
                }
            }
            "companion-continue" => {
                // Carries the panel's conversation over to the chat window, where it goes on.
                if let Some(messages) = orbit_core::chat::parse_chat(&a[0]) {
                    let list: Vec<Value> = messages
                        .iter()
                        .map(|m| json!({"role": m.role, "content": m.content}))
                        .collect();
                    self.companion_panel_close();
                    if self.chat.as_ref().is_none_or(|c| !c.is_open()) {
                        self.toggle_chat(target);
                    }
                    if let Some(c) = self.chat.as_mut() {
                        c.emit("chat-load", &json!(list));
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
        let share = self.shared.store.load_settings().share_context;
        // Read now: the companion never takes focus, so this is still the app the user is in.
        self.companion.ctx = if share { context_now() } else { None };
        // The window a command from the panel is typed into. Kept on this machine: only its name goes to the page.
        self.companion.target = if sys::keys::foreground_is_self() {
            None
        } else {
            sys::input::foreground()
                .filter(|(exe, _)| !exe.is_empty())
                .map(|(exe, blocked)| Target {
                    hwnd: sys::keys::grab_foreground(),
                    app: app_label(&exe),
                    blocked,
                    browser: is_browser(&exe),
                })
        };
        // FK-10: the window's picture goes with a question only if no password box has focus there. UI Automation can
        // take a moment, so it is asked off this thread; until it answers, nothing is sent.
        let see = self.shared.store.load_settings().companion_see_window
            && self.companion.target.is_some();
        let ok = Arc::new(AtomicBool::new(false));
        self.companion.see_ok = ok.clone();
        let proxy = self.proxy.clone();
        let take_keys = move || {
            let body = json!({"ch": "companion-type", "a": []}).to_string();
            let _ = proxy.send_event(Ev::Ipc(Win::Companion, body));
        };
        if see {
            let shared = self.shared.clone();
            self.rt.spawn_blocking(move || {
                ok.store(!shared.capture.uia.password_focused(), Ordering::SeqCst);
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
            w.emit("companion-set", &json!({"target": target}));
        }
        self.companion_layout();
    }

    /// The panel's "Type into" button, or "Run commands without asking" (`enter`): the command goes into the app the user
    /// was in, as keystrokes, then Enter only when `enter`. It is typed only if that window is in front again, so it can
    /// never land in another app.
    fn companion_type_into(&mut self, text: &str, enter: bool) {
        let Some(Target { hwnd, blocked, .. }) = self.companion.target.clone() else {
            return;
        };
        if blocked || !valid_command(text) || (enter && risky_command(text)) {
            return;
        }
        self.companion_type(false);
        sys::keys::restore_foreground(hwnd);
        let text = text.to_string();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let ok = sys::keys::grab_foreground() == hwnd;
            if ok {
                sys::input::type_text(&text);
                if enter {
                    sys::input::type_text("\n");
                }
            }
            let _ = proxy.send_event(Ev::Chat(
                "companion-typed",
                json!({"ok": ok, "ran": ok && enter}),
            ));
        });
    }

    /// A link from the panel: in a new tab of the browser the panel opened over (Ctrl+T, the link, Enter), only if that
    /// window is in front again; with no browser there (or one run as administrator), in the default browser.
    fn companion_open_link(&mut self, url: &str) {
        if !valid_link(url) {
            return;
        }
        let tab = self
            .companion
            .target
            .clone()
            .filter(|t| t.browser && !t.blocked);
        self.companion_type(false);
        let url = url.to_string();
        let proxy = self.proxy.clone();
        let Some(t) = tab else {
            let ok = sys::shell::open_url(&url);
            let _ = proxy.send_event(Ev::Chat("companion-typed", json!({"ok": ok, "ran": ok})));
            return;
        };
        sys::keys::restore_foreground(t.hwnd);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let ok =
                sys::keys::grab_foreground() == t.hwnd && sys::input::press_key("ctrl+t").is_ok();
            if ok {
                std::thread::sleep(std::time::Duration::from_millis(250));
                sys::input::type_text(&url);
                sys::input::type_text("\n");
            }
            let _ = proxy.send_event(Ev::Chat("companion-typed", json!({"ok": ok, "ran": ok})));
        });
    }

    pub(crate) fn companion_panel_close(&mut self) {
        if self.companion.panel.is_none() {
            return;
        }
        self.companion_type(false);
        self.shared.stop_chat_in(ChatTo::Companion);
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

    /// A question typed in the panel: the panel's short conversation goes to the model, the reply streams back into it.
    fn companion_ask(&mut self, a: &Value) {
        let Some(id) = a[0].as_u64() else { return };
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
                let ctx = self.companion.ctx.clone();
                // FK-10: the page's chip says the window goes with the question (the user can take it off).
                let see = (a[2].as_bool() == Some(true)
                    && self.shared.store.load_settings().companion_see_window
                    && self.companion.see_ok.load(Ordering::SeqCst))
                .then(|| self.companion.target.as_ref().map(|t| t.hwnd))
                .flatten();
                self.companion.seen = see.is_some();
                self.companion.point = None;
                self.companion.reply = None;
                let hide: Vec<(i32, i32, i32, i32)> = self
                    .companion
                    .win
                    .as_ref()
                    .map(|w| {
                        let (x, y, w, h) = w.bounds();
                        (x, y, x + w as i32, y + h as i32)
                    })
                    .into_iter()
                    .collect();
                self.companion_thinking(true);
                self.rt.spawn(async move {
                    if let Some(hwnd) = see {
                        let s = shared.clone();
                        let (png, text) = tokio::task::spawn_blocking(move || {
                            (window_png(hwnd, &hide), window_words(&s, hwnd))
                        })
                        .await
                        .unwrap_or_default();
                        if let Some(last) = messages.last_mut() {
                            let mut files = vec![];
                            if let Some(data) = png {
                                files.push(Attachment {
                                    kind: AttachmentKind::Image,
                                    name: "window.png".into(),
                                    mime: "image/png".into(),
                                    data,
                                });
                            }
                            if let Some(data) = text {
                                files.push(Attachment {
                                    kind: AttachmentKind::Text,
                                    name: "window.txt".into(),
                                    mime: "text/plain".into(),
                                    data,
                                });
                            }
                            if !files.is_empty() {
                                last.attachments.get_or_insert_with(Vec::new).extend(files);
                            }
                        }
                    }
                    pipeline::run_chat(shared, id, messages, ctx, ChatTo::Companion).await;
                });
            }
        }
    }

    /// A step of the panel's chat turn, from the pipeline.
    pub(crate) fn companion_chat_event(&mut self, ch: &str, payload: &Value) {
        if ch != "companion-delta" && ch != "companion-typed" {
            self.companion_thinking(false);
        }
        let mut payload = payload.clone();
        let mut run = None;
        let mut open = None;
        let mut point = false;
        if ch == "companion-done" {
            let text = payload["text"].as_str().unwrap_or("").to_string();
            if self.companion.seen {
                self.companion.point = orbit_core::companion::point_of(&text);
                if let Some((name, _)) = &self.companion.point {
                    payload["point"] = json!(name);
                    point = true;
                }
                self.companion.reply = orbit_core::companion::reply_of(&text);
                if self.companion.reply.is_some() && self.companion.target.is_some() {
                    payload["reply"] = json!(true);
                }
            }
            let auto = self.shared.store.load_settings().companion_auto_run;
            let cmd = self
                .companion
                .target
                .as_ref()
                .and_then(|t| command_to_type(&text).map(|c| (c, t.blocked)));
            if let Some(url) = link_to_open(&text) {
                // Opening a page in a new tab changes nothing on the machine, so it is never held back as risky.
                payload["link"] = json!(url);
                payload["auto"] = json!(auto);
                if auto {
                    open = Some(url);
                }
            } else if let Some((cmd, blocked)) = cmd {
                let risky = risky_command(&cmd);
                let auto_run = auto && !risky && !blocked;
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
            self.companion_type_into(&cmd, true);
        }
        if let Some(url) = open {
            self.companion_open_link(&url);
        }
        if point {
            self.companion_show_point();
        }
    }

    /// FK-10 step 4: "Insert into <app>": the suggested reply goes into the box with the keyboard in the window the panel
    /// opened over, through the clipboard (which is put back), never with Enter: the user reads it and sends it. Only if
    /// that window is in front again, and never into an app run as administrator.
    fn companion_insert(&mut self) {
        let (Some(text), Some(t)) = (self.companion.reply.clone(), self.companion.target.clone())
        else {
            return;
        };
        if t.blocked {
            return;
        }
        self.companion_type(false);
        sys::keys::restore_foreground(t.hwnd);
        let shared = self.shared.clone();
        self.rt.spawn_blocking(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let ok = sys::keys::grab_foreground() == t.hwnd;
            if ok {
                shared.capture.replace_selection(&text);
            }
            shared.send(Ev::Chat("companion-typed", json!({"ok": ok, "ran": false})));
        });
    }

    /// FK-10: draws a frame around the spot the last answer pointed at, in the window the panel opened over: the item of
    /// that name UI Automation finds there, else the percent point the model read from the picture. Never clicks.
    fn companion_show_point(&mut self) {
        let (Some((name, pct)), Some(t)) =
            (self.companion.point.clone(), self.companion.target.clone())
        else {
            return;
        };
        let shared = self.shared.clone();
        self.rt.spawn_blocking(move || {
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
            shared.send(Ev::CompanionSpot(area));
        });
    }

    /// FK-10: the frame itself, a click-through window around `area` for 4.4 s; the panel hears whether it showed.
    pub(crate) fn companion_spot(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        area: Option<(i32, i32, i32, i32)>,
    ) {
        if let Some(w) = self.companion.win.as_mut() {
            w.emit("companion-spot", &json!({"ok": area.is_some()}));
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
