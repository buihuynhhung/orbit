//! Fork: the chat's Screen button. The chat steps aside, the display it was on is captured, shrunk, and offered to the chat
//! as an image the user can still remove before sending. Nothing is sent until the user sends the message.
use crate::{App, Ev};
use base64::Engine;
use serde_json::json;
use std::time::Duration;

/// Longest side of the picture sent to the model: enough to read text, small enough for every provider's limit.
const MAX_SIDE: u32 = 1600;

fn display_allowed(excluded: &[String], confirm: impl FnOnce() -> bool) -> bool {
    excluded.is_empty() || confirm()
}

#[test]
fn pc03_display_share_needs_explicit_confirmation_with_exclusions() {
    assert!(display_allowed(&[], || panic!("unexpected prompt")));
    let excluded = vec!["editor".to_owned()];
    assert!(!display_allowed(&excluded, || false));
    assert!(display_allowed(&excluded, || true));
}

impl App {
    pub(crate) fn chat_screen(&mut self, id: u64) {
        let Some(c) = self.chat.as_ref() else { return };
        let cfg = self.shared.store.load_settings();
        if !display_allowed(&cfg.excluded_apps, || {
            let tr = |s: &str| orbit_core::i18n::tr(self.ui_lang, s, &[]);
            crate::sys::dialog::ask_yes_no(
                &tr("Show my screen"),
                &tr("Capture the entire display?"),
                &tr("The picture may include excluded applications. Hide sensitive windows before continuing."),
            )
        }) {
            return;
        }
        let p = c.window.outer_position().unwrap_or_default();
        let s = c.window.inner_size();
        let (cx, cy) = (p.x + s.width as i32 / 2, p.y + s.height as i32 / 2);
        self.hide_chat();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(350)); // the chat window must be gone from the picture
            let shots = crate::sys::shots::capture_all();
            let pick = shots
                .iter()
                .find(|s| {
                    cx >= s.x
                        && cy >= s.y
                        && cx < s.x + s.width as i32
                        && cy < s.y + s.height as i32
                })
                .or(shots.first());
            let png = pick
                .and_then(|s| s.shrink(MAX_SIDE).to_png())
                .map(|b| base64::engine::general_purpose::STANDARD.encode(b));
            let _ = proxy.send_event(Ev::ChatScreen(id, png));
        });
    }

    pub(crate) fn chat_screen_done(&mut self, id: u64, png: Option<String>) {
        let Some(c) = self.chat.as_mut() else { return };
        c.show();
        match png {
            Some(data) => c.emit(
                "chat-attach",
                &json!({"requestId": id, "kind": "image", "name": "screen.png", "mime": "image/png", "data": data}),
            ),
            None => c.emit(
                "chat-attach",
                &json!({"requestId": id, "error": "Could not capture the screen."}),
            ),
        }
    }
}
