//! Selection capture and replace. UI Automation first (clipboard untouched), else Ctrl+C with the clipboard restored.
use crate::{clipboard, keys, uia::Uia};
use std::time::Duration;

/// Apps that answer slower than this are read through the clipboard instead.
const UIA_TIMEOUT: Duration = Duration::from_millis(400);
/// Let the target app read the clipboard before it is restored.
const PASTE_SETTLE: Duration = Duration::from_millis(150);

/// Outcome of checking the pointer location for selected text via UIA only (never sends keys).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionProbe {
    Password,
    Text(String),
    Empty,
}

#[derive(Default)]
pub struct Capture {
    pub uia: Uia,
}

impl Capture {
    pub fn new() -> Capture {
        Capture::default()
    }

    /// Starts the automation engine now so the first capture does not pay for it.
    pub fn warm_up(&self) {
        let _ = self.uia.read(Duration::from_secs(2));
    }

    /// Probes selection near `(x, y)` using UIA only (no clipboard or simulated key presses).
    /// Treats unknown password state as protected via `Uia::password_at`.
    pub fn probe_selection_at(&self, x: i32, y: i32) -> SelectionProbe {
        if self.uia.password_at(x, y) {
            return SelectionProbe::Password;
        }
        let read = self.uia.read_at(x, y, Duration::from_millis(260));
        if read.trim().is_empty() {
            SelectionProbe::Empty
        } else {
            SelectionProbe::Text(read)
        }
    }

    /// Returns the selected text, or "" if nothing could be captured.
    pub fn capture_selection(&self) -> String {
        self.capture_selection_for(keys::grab_foreground())
    }

    pub fn capture_selection_for(&self, source: isize) -> String {
        read_selection(
            source,
            keys::grab_foreground,
            || self.uia.read(UIA_TIMEOUT),
            |target| {
                clipboard::snapshot()
                    .and_then(|saved| clipboard::copied_text(&saved, target))
                    .unwrap_or_default()
            },
        )
    }

    /// Pastes `text` over the still-selected text in the focused app, then restores the clipboard.
    pub fn replace_selection(&self, text: &str) {
        self.replace_selection_if(text, || true);
    }

    /// Recheck the destination after the potentially blocking clipboard operations.
    pub fn replace_selection_if(&self, text: &str, current: impl Fn() -> bool) -> bool {
        let Some(saved) = clipboard::snapshot() else {
            return false;
        };
        if !current() {
            return false;
        }
        let Some(version) = clipboard::temporary_text(&saved, text) else {
            return false;
        };
        if !current() || !clipboard::unchanged(version) {
            clipboard::restore(&saved, version);
            return false;
        }
        keys::send_paste();
        std::thread::sleep(PASTE_SETTLE);
        clipboard::restore(&saved, version);
        true
    }
}

fn read_selection(
    source: isize,
    foreground: impl Fn() -> isize,
    read: impl FnOnce() -> String,
    copy: impl FnOnce(isize) -> String,
) -> String {
    if source == 0 || foreground() != source {
        return String::new();
    }
    let text = read();
    if foreground() != source {
        return String::new();
    }
    if !text.trim().is_empty() {
        return text;
    }
    let copied = copy(source);
    if foreground() == source {
        copied
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn ring_capture_prefers_uia_and_checks_again_after_copy() {
        let focus = Cell::new(10);
        assert_eq!(
            read_selection(10, || 10, || "selected".into(), |_| panic!()),
            "selected"
        );
        assert_eq!(
            read_selection(
                10,
                || 10,
                String::new,
                |id| {
                    assert_eq!(id, 10);
                    "copied".into()
                }
            ),
            "copied"
        );
        assert!(read_selection(
            10,
            || focus.get(),
            String::new,
            |_| {
                focus.set(20);
                "late".into()
            }
        )
        .is_empty());
    }

    #[test]
    fn ring_capture_never_follows_focus_to_another_window() {
        let focus = Cell::new(10);
        for text in ["synthetic", ""] {
            focus.set(10);
            let selected = read_selection(
                10,
                || focus.get(),
                || {
                    focus.set(20);
                    text.into()
                },
                |_| panic!("copy reached decoy"),
            );
            assert!(selected.is_empty());
        }
        assert!(read_selection(10, || 20, || panic!("read stale window"), |_| panic!()).is_empty());
        assert!(read_selection(0, || 0, || panic!(), |_| panic!()).is_empty());
    }
}
