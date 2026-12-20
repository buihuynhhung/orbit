//! Fork: the companion window, a character in a corner of the screen (see `orbit_core::companion`).
use crate::overlay::{Overlay, Win};
use crate::{sys, App, Ev, RingSource};
use orbit_core::companion::{place, valid_image, Rect, AUTO};
use serde_json::{json, Value};
use tao::event_loop::EventLoopWindowTarget;

const HTML: &str = include_str!("../../../ui/companion/companion.html");
const IMAGE_FILE: &str = "companion-image.txt";

#[derive(Default)]
pub struct CompanionState {
    pub win: Option<Overlay>,
    /// Hidden with a right-click; the tray shows it again. Not saved: the next start shows it.
    pub hidden: bool,
    pub thinking: bool,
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
        let payload =
            json!({"skin": cfg.companion_skin, "image": image, "state": state, "pop": true});
        if let Some(w) = self.companion.win.as_mut() {
            w.set_bounds(x, y, px as u32, px as u32);
            w.emit("companion-set", &payload);
            if !w.visible {
                w.show();
            }
        }
        self.refresh_tray_companion_text(true);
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
                // The companion never takes focus, so the app the user is in keeps its selection for the capture.
                self.badge_hide();
                self.stop_speaking();
                self.ring_show(target, RingSource::Capture);
            }
            "companion-chat" => self.toggle_chat(target),
            "companion-hide" => {
                self.companion.hidden = true;
                self.companion_sync(target);
            }
            "companion-move" => {
                let dx = a[0].as_i64().unwrap_or(0).clamp(-4000, 4000) as i32;
                let dy = a[1].as_i64().unwrap_or(0).clamp(-4000, 4000) as i32;
                if let Some(w) = self.companion.win.as_ref() {
                    let (x, y, ww, hh) = w.bounds();
                    w.set_bounds(x + dx, y + dy, ww, hh);
                }
            }
            "companion-drop" => {
                let Some((x, y, _, _)) = self.companion.win.as_ref().map(|w| w.bounds()) else {
                    return;
                };
                let mut cfg = self.shared.store.load_settings();
                cfg.companion_x = x;
                cfg.companion_y = y;
                let _ = self.shared.store.save_settings(&cfg);
                self.companion_sync(target); // pulls it back on screen if it was dropped past an edge
            }
            _ => {}
        }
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
