//! Selection capture and replace. UI Automation first (clipboard untouched), else Ctrl+C with the clipboard restored.
use crate::{
    clipboard, keys,
    uia::{Field, Uia},
};
use std::sync::{mpsc::Receiver, Arc, OnceLock};
use std::time::{Duration, Instant};

/// Apps that answer slower than this are read through the clipboard instead.
const UIA_TIMEOUT: Duration = Duration::from_millis(400);
/// Let the target app read the clipboard before it is restored.
const PASTE_SETTLE: Duration = Duration::from_millis(150);

pub(crate) type FocusOwner = (isize, u32, isize);

#[derive(Clone, PartialEq, Eq)]
pub struct SelectionSource {
    owner: FocusOwner,
    field: Arc<Field>,
}

pub(crate) fn focus_owner() -> Option<FocusOwner> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut pid = 0;
    // SAFETY: query the foreground thread only. Both output buffers live through the calls.
    unsafe {
        let root = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(root, Some(&mut pid));
        if thread == 0 || pid == 0 || pid == std::process::id() {
            return None;
        }
        GetGUIThreadInfo(thread, &mut info).ok()?;
        if info.hwndActive != root || info.hwndFocus.0.is_null() {
            return None;
        }
        Some((root.0 as isize, pid, info.hwndFocus.0 as isize))
    }
}

fn field_worker() -> &'static Uia {
    static WORKER: OnceLock<Uia> = OnceLock::new();
    WORKER.get_or_init(Uia::new)
}

pub struct PendingSource {
    owner: FocusOwner,
    deadline: Instant,
    reply: Receiver<Option<Field>>,
}

/// Pin the native focus and queue the UIA read at activation. No provider or
/// automation reply is awaited on the path to showing the Ring.
pub fn begin_selection() -> Option<PendingSource> {
    PendingSource::start(focus_owner()?, |owner, deadline| {
        field_worker().request_field(owner, deadline)
    })
}

impl PendingSource {
    fn start(
        owner: FocusOwner,
        submit: impl FnOnce(FocusOwner, Instant) -> Option<Receiver<Option<Field>>>,
    ) -> Option<Self> {
        let deadline = Instant::now() + Duration::from_millis(100);
        Some(Self {
            owner,
            deadline,
            reply: submit(owner, deadline)?,
        })
    }

    pub fn hwnd(&self) -> isize {
        self.owner.0
    }

    fn observed(self, current: impl Fn() -> Option<FocusOwner>) -> Option<SelectionSource> {
        if current()? != self.owner {
            return None;
        }
        let field = self
            .reply
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .ok()??;
        (current()? == self.owner).then(|| SelectionSource {
            owner: self.owner,
            field: Arc::new(field),
        })
    }

    /// Worker only. Recheck UIA identity and exact range against the original
    /// reply, including when the native HWND hosts multiple virtual fields.
    pub fn finish(self) -> Option<SelectionSource> {
        self.observed(focus_owner).filter(SelectionSource::current)
    }
}

pub fn selection_source() -> Option<SelectionSource> {
    begin_selection()?.observed(focus_owner)
}

impl SelectionSource {
    pub fn hwnd(&self) -> isize {
        self.owner.0
    }
    pub fn editable(&self) -> bool {
        self.field.editable
    }
    pub fn matches_text(&self, text: &str) -> bool {
        self.field.text == text
    }
    pub fn current(&self) -> bool {
        focus_owner() == Some(self.owner) && selection_source().as_ref() == Some(self)
    }
}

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
        let _ = field_worker();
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

    /// No Ctrl+C or background search for an unverified Ring source.
    pub fn capture_bound(
        &self,
        source: &SelectionSource,
        current: impl Fn() -> bool,
    ) -> Option<String> {
        (current() && source.current() && current()).then(|| source.field.text.clone())
    }

    /// Returns the selected text, or "" if nothing could be captured.
    pub fn capture_selection(&self) -> String {
        self.capture_selection_for(keys::grab_foreground())
    }

    pub fn capture_selection_for(&self, source: isize) -> String {
        read_selection(
            source,
            keys::grab_foreground,
            || (!self.uia.password_focused()).then(|| self.uia.read(UIA_TIMEOUT)),
            |target| {
                clipboard::snapshot()
                    .filter(|_| !self.uia.password_focused())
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
        let until = std::time::Instant::now() + Duration::from_millis(500);
        while !keys::paste_keys_released() {
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if text.is_empty() || text.contains('\0') || !current() {
            return false;
        }
        let Some(saved) = clipboard::snapshot() else {
            return false;
        };
        guarded_paste(
            current,
            || clipboard::temporary_text(&saved, text),
            clipboard::unchanged,
            || {
                let sent = keys::checked_paste();
                // A partial batch may already have delivered the paste. Do not retry.
                std::thread::sleep(PASTE_SETTLE);
                sent
            },
            |version| {
                clipboard::restore(&saved, version);
            },
        )
    }
}

fn guarded_paste(
    current: impl Fn() -> bool,
    stage: impl FnOnce() -> Option<u32>,
    unchanged: impl FnOnce(u32) -> bool,
    paste: impl FnOnce() -> bool,
    restore: impl FnOnce(u32),
) -> bool {
    if !current() {
        return false;
    }
    let Some(version) = stage() else {
        return false;
    };
    let sent = current() && unchanged(version) && paste();
    restore(version);
    sent
}

fn read_selection(
    source: isize,
    foreground: impl Fn() -> isize,
    read: impl FnOnce() -> Option<String>,
    copy: impl FnOnce(isize) -> String,
) -> String {
    if source == 0 || foreground() != source {
        return String::new();
    }
    let Some(text) = read() else {
        return String::new();
    };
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
    fn pending_observation_is_submitted_before_the_reply_and_cannot_retarget() {
        let owner = (12, 34, 56);
        let (tx, rx) = std::sync::mpsc::channel();
        let pending = PendingSource::start(owner, |requested, _| {
            assert_eq!(requested, owner);
            Some(rx)
        })
        .unwrap();
        // The hotkey path has returned before the mock worker can answer.
        assert_eq!(pending.hwnd(), owner.0);
        tx.send(Some(Field {
            pid: 34,
            runtime: vec![9],
            start: 1,
            text: "sample".into(),
            editable: true,
        }))
        .unwrap();
        let calls = Cell::new(0);
        assert!(pending
            .observed(|| {
                calls.set(calls.get() + 1);
                Some(if calls.get() == 1 {
                    owner
                } else {
                    (12, 34, 57)
                })
            })
            .is_none());
    }

    #[test]
    fn pending_observation_rejects_expired_or_protected_field_without_retry() {
        let owner = (12, 34, 56);
        for protected in [true, false] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut pending = PendingSource::start(owner, |_, _| Some(rx)).unwrap();
            if protected {
                tx.send(None).unwrap();
            } else {
                pending.deadline = Instant::now();
            }
            assert!(pending.observed(|| Some(owner)).is_none());
        }
    }

    #[test]
    fn field_requires_same_window_process_control_and_selection() {
        let source = SelectionSource {
            owner: (10, 11, 12),
            field: Arc::new(Field {
                pid: 11,
                runtime: vec![1, 2],
                start: 9,
                text: "synthetic".into(),
                editable: true,
            }),
        };
        let mut changed = source.clone();
        for change in 0..8 {
            changed.clone_from(&source);
            let field = Arc::make_mut(&mut changed.field);
            match change {
                0 => changed.owner.0 += 1,
                1 => changed.owner.1 += 1,
                2 => changed.owner.2 += 1,
                3 => field.pid += 1,
                4 => field.runtime[1] += 1,
                5 => field.start += 1,
                6 => field.text.push('x'),
                _ => field.editable = false,
            }
            assert!(!guarded_paste(
                || changed == source,
                || panic!("staged stale selection"),
                |_| true,
                || panic!(),
                |_| panic!()
            ));
        }
    }

    #[test]
    fn clipboard_borrow_is_released_once_after_drift_cancel_contention_or_partial_input() {
        assert!(!guarded_paste(
            || true,
            || None,
            |_| panic!(),
            || panic!(),
            |_| panic!()
        ));
        for (drift, newer, partial) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (false, false, false),
        ] {
            let active = Cell::new(true);
            let clipboard = Cell::new(1);
            let attempts = Cell::new(0);
            let restored = Cell::new(0);
            let sent = guarded_paste(
                || active.get(),
                || {
                    active.set(!drift);
                    clipboard.set(if newer { 3 } else { 2 });
                    Some(2)
                },
                |v| clipboard.get() == v,
                || {
                    attempts.set(attempts.get() + 1);
                    !partial
                },
                |v| {
                    restored.set(restored.get() + 1);
                    if clipboard.get() == v {
                        clipboard.set(1);
                    }
                },
            );
            assert_eq!(sent, !drift && !newer && !partial);
            assert_eq!(attempts.get(), i32::from(!drift && !newer));
            assert_eq!(restored.get(), 1);
            assert_eq!(clipboard.get(), if newer { 3 } else { 1 });
        }
    }

    #[test]
    fn protected_or_unknown_uia_read_does_not_copy() {
        let text = read_selection(10, || 10, || None, |_| panic!("copied protected field"));
        assert!(text.is_empty());
    }

    #[test]
    fn ring_capture_prefers_uia_and_checks_again_after_copy() {
        let focus = Cell::new(10);
        assert_eq!(
            read_selection(10, || 10, || Some("selected".into()), |_| panic!()),
            "selected"
        );
        assert_eq!(
            read_selection(
                10,
                || 10,
                || Some(String::new()),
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
            || Some(String::new()),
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
                    Some(text.into())
                },
                |_| panic!("copy reached decoy"),
            );
            assert!(selected.is_empty());
        }
        assert!(read_selection(10, || 20, || panic!("read stale window"), |_| panic!()).is_empty());
        assert!(read_selection(0, || 0, || panic!(), |_| panic!()).is_empty());
    }
}
