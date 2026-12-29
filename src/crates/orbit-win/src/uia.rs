//! Selection read through UI Automation, no clipboard. Runs on one dedicated COM thread.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

/// Some apps (Notepad on Windows 11) report the desktop window as focused.
const DESKTOP_CLASS: &str = "#32769";
const SEARCH_NODES: usize = 600;
const SEARCH_BUDGET: Duration = Duration::from_millis(300);

enum Req {
    Field(crate::capture::FocusOwner, Instant, Sender<Option<Field>>),
    Selection(Sender<String>),
    SelectionAt(i32, i32, Sender<String>),
    PasswordAt(i32, i32, Sender<bool>),
    PasswordFocus(Sender<bool>),
    Controls(Sender<Vec<Control>>),
    WindowText(isize, Sender<Vec<Control>>),
    FocusedInfo(Sender<Option<(String, String)>>),
    VerifyTyped(String, Sender<Option<bool>>),
}

/// One control of the front window: what it is, its name, its rectangle in physical pixels. Never its value.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub kind: &'static str,
    pub name: String,
    pub rect: (i32, i32, i32, i32),
}

const CONTROL_NODES: usize = 1500;
const CONTROL_BUDGET: Duration = Duration::from_millis(700);
/// FK-10: a whole window's text (a chat's messages too) is read within a larger node and time budget.
const TEXT_NODES: usize = 4000;
const TEXT_BUDGET: Duration = Duration::from_millis(1500);

pub struct Uia {
    tx: Sender<Req>,
    field_busy: Arc<AtomicBool>,
}

impl Default for Uia {
    fn default() -> Self {
        Self::new()
    }
}

/// A password box, or anything we cannot read, counts as a password box: the caller then refuses to touch it.
/// Browsers build their accessibility tree only once something asks for it, so the first answers can be empty:
/// ask again a few times before giving up.
fn settled(get: impl Fn() -> Option<bool>) -> bool {
    for _ in 0..5 {
        if let Some(v) = get() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

fn element_is_password(el: windows::core::Result<IUIAutomationElement>) -> Option<bool> {
    // SAFETY: UIA property read on this thread's own object.
    el.ok()
        .and_then(|e| unsafe { e.CurrentIsPassword() }.ok())
        .map(|b| b.as_bool())
}

impl Uia {
    /// Starts the COM thread. The first request pays for creating the automation engine; call `read` once early to warm it.
    pub fn new() -> Uia {
        let (tx, rx): (Sender<Req>, Receiver<Req>) = channel();
        let field_busy = Arc::new(AtomicBool::new(false));
        let busy = field_busy.clone();
        std::thread::Builder::new()
            .name("orbit-uia".into())
            .spawn(move || {
                // SAFETY: COM is initialised on this thread only and every UIA object stays on it.
                let auto: Option<IUIAutomation> = unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
                };
                for req in rx {
                    match req {
                        Req::Field(owner, deadline, reply) => {
                            // A queued read must never be rebound to the next focused control.
                            let valid = || {
                                Instant::now() <= deadline
                                    && crate::capture::focus_owner() == Some(owner)
                            };
                            let field = auto
                                .as_ref()
                                .filter(|_| valid())
                                .and_then(|a| field_of(a, owner.0))
                                .filter(|_| valid());
                            busy.store(false, Ordering::Release);
                            let _ = reply.send(field);
                        }
                        Req::Selection(reply) => {
                            let _ = reply.send(
                                auto.as_ref()
                                    .map(|a| read_selection(a, None))
                                    .unwrap_or_default(),
                            );
                        }
                        Req::SelectionAt(x, y, reply) => {
                            let _ = reply.send(
                                auto.as_ref()
                                    .map(|a| read_selection(a, Some((x, y))))
                                    .unwrap_or_default(),
                            );
                        }
                        Req::PasswordAt(x, y, reply) => {
                            // SAFETY: UIA calls on this thread's own objects.
                            let r =
                                auto.as_ref()
                                    .map(|a| {
                                        settled(|| {
                                            element_is_password(unsafe {
                                                a.ElementFromPoint(
                                                    windows::Win32::Foundation::POINT { x, y },
                                                )
                                            })
                                        })
                                    })
                                    .unwrap_or(true);
                            let _ = reply.send(r);
                        }
                        Req::PasswordFocus(reply) => {
                            // SAFETY: UIA calls on this thread's own objects.
                            let r = auto
                                .as_ref()
                                .map(|a| {
                                    settled(|| {
                                        element_is_password(unsafe { a.GetFocusedElement() })
                                    })
                                })
                                .unwrap_or(true);
                            let _ = reply.send(r);
                        }
                        Req::Controls(reply) => {
                            let _ = reply.send(auto.as_ref().map(controls).unwrap_or_default());
                        }
                        Req::WindowText(hwnd, reply) => {
                            let _ = reply.send(
                                auto.as_ref()
                                    .map(|a| window_text(a, hwnd))
                                    .unwrap_or_default(),
                            );
                        }
                        Req::FocusedInfo(reply) => {
                            let _ = reply.send(auto.as_ref().and_then(focused_info_of));
                        }
                        Req::VerifyTyped(expected, reply) => {
                            let _ = reply
                                .send(auto.as_ref().and_then(|a| verify_typed_of(a, &expected)));
                        }
                    }
                }
            })
            .expect("uia thread");
        Uia { tx, field_busy }
    }

    pub(crate) fn request_field(
        &self,
        owner: crate::capture::FocusOwner,
        deadline: Instant,
    ) -> Option<Receiver<Option<Field>>> {
        // Never allow a blocked COM provider to turn the next activation into
        // a delayed read of a different virtual field sharing the same HWND.
        if self.field_busy.swap(true, Ordering::AcqRel) {
            return None;
        }
        let (tx, rx) = channel();
        if self.tx.send(Req::Field(owner, deadline, tx)).is_err() {
            self.field_busy.store(false, Ordering::Release);
            return None;
        }
        Some(rx)
    }

    /// The controls of the front window that a person could click or type in, or empty when slower than `timeout`.
    pub fn controls(&self, timeout: Duration) -> Vec<Control> {
        let (rtx, rrx) = channel();
        if self.tx.send(Req::Controls(rtx)).is_err() {
            return vec![];
        }
        rrx.recv_timeout(timeout).unwrap_or_default()
    }

    /// FK-10: the controls and the text a window shows (labels, messages), for the companion panel. Never a value typed in a
    /// box, never a password box. Empty when slower than `timeout`.
    pub fn window_text(&self, hwnd: isize, timeout: Duration) -> Vec<Control> {
        let (rtx, rrx) = channel();
        if self.tx.send(Req::WindowText(hwnd, rtx)).is_err() {
            return vec![];
        }
        rrx.recv_timeout(timeout).unwrap_or_default()
    }

    /// The selected text of the focused control, or "" when unsupported, empty, a password box, or slower than `timeout`.
    pub fn read(&self, timeout: Duration) -> String {
        let (rtx, rrx) = channel();
        if self.tx.send(Req::Selection(rtx)).is_err() {
            return String::new();
        }
        rrx.recv_timeout(timeout).unwrap_or_default()
    }

    /// Reads selection near `(x, y)` (checking focused element, ancestor chain from `(x, y)`, and foreground BFS).
    /// Retries once quickly if the first probe wakes up a browser's accessibility tree.
    pub fn read_at(&self, x: i32, y: i32, timeout: Duration) -> String {
        let started = Instant::now();
        let once = |wait: Duration| -> String {
            let (rtx, rrx) = channel();
            if self.tx.send(Req::SelectionAt(x, y, rtx)).is_err() {
                return String::new();
            }
            rrx.recv_timeout(wait).unwrap_or_default()
        };
        let first = once(timeout);
        if !first.trim().is_empty() {
            return first;
        }
        let elapsed = started.elapsed();
        if elapsed + Duration::from_millis(80) < timeout {
            std::thread::sleep(Duration::from_millis(70));
            return once(timeout.saturating_sub(started.elapsed()));
        }
        String::new()
    }

    /// Whether the element under the physical-pixel point is a password box (true also when unknown).
    pub fn password_at(&self, x: i32, y: i32) -> bool {
        let (rtx, rrx) = channel();
        if self.tx.send(Req::PasswordAt(x, y, rtx)).is_err() {
            return true;
        }
        rrx.recv_timeout(Duration::from_secs(8)).unwrap_or(true)
    }

    /// Whether the element with keyboard focus is a password box (true also when unknown).
    pub fn password_focused(&self) -> bool {
        let (rtx, rrx) = channel();
        if self.tx.send(Req::PasswordFocus(rtx)).is_err() {
            return true;
        }
        rrx.recv_timeout(Duration::from_secs(8)).unwrap_or(true)
    }

    /// Non-sensitive `(kind, name)` of the focused control. Returns None for password fields or the desktop.
    pub fn focused_info(&self, timeout: Duration) -> Option<(String, String)> {
        let (rtx, rrx) = channel();
        if self.tx.send(Req::FocusedInfo(rtx)).is_err() {
            return None;
        }
        rrx.recv_timeout(timeout).ok().flatten()
    }

    /// Checks locally on the COM thread whether the focused non-password control contains `expected`.
    /// Field contents never leave the COM thread; returns None if password status is true or unknown.
    pub fn verify_typed(&self, expected: &str, timeout: Duration) -> Option<bool> {
        let (rtx, rrx) = channel();
        if self
            .tx
            .send(Req::VerifyTyped(expected.to_string(), rtx))
            .is_err()
        {
            return None;
        }
        rrx.recv_timeout(timeout).ok().flatten()
    }
}

/// Only immutable values leave the COM worker. A live UIA range can move when text is edited.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Field {
    pub pid: i32,
    pub runtime: Vec<i32>,
    pub start: i32,
    pub text: String,
    pub editable: bool,
}

fn runtime_id(element: &IUIAutomationElement) -> Option<Vec<i32>> {
    use windows::Win32::System::Ole::*;
    // SAFETY: GetRuntimeId returns a caller-owned SAFEARRAY of signed 32-bit integers.
    // Validate type, width and bounds before reading. Destroy the array on every path.
    unsafe {
        let array = element.GetRuntimeId().ok()?;
        if array.is_null() {
            return None;
        }
        let value = (|| {
            if SafeArrayGetDim(array) != 1
                || SafeArrayGetElemsize(array) != 4
                || SafeArrayGetVartype(array).ok()? != windows::Win32::System::Variant::VT_I4
            {
                return None;
            }
            let lo = SafeArrayGetLBound(array, 1).ok()?;
            let hi = SafeArrayGetUBound(array, 1).ok()?;
            if !(0..128).contains(&hi.checked_sub(lo)?) {
                return None;
            }
            (lo..=hi)
                .map(|i| {
                    let mut v = 0i32;
                    SafeArrayGetElement(array, &i, (&mut v as *mut i32).cast()).ok()?;
                    Some(v)
                })
                .collect()
        })();
        let _ = SafeArrayDestroy(array);
        value
    }
}

fn field_of(auto: &IUIAutomation, hwnd: isize) -> Option<Field> {
    // SAFETY: all objects remain on this worker. Walk parents to the requested window,
    // never search siblings or read the surrounding document to determine an offset.
    unsafe {
        let root = auto.ElementFromHandle(HWND(hwnd as _)).ok()?;
        let e = auto.GetFocusedElement().ok()?;
        if e.CurrentIsPassword().ok()?.as_bool() || !e.CurrentHasKeyboardFocus().ok()?.as_bool() {
            return None;
        }
        let walker = auto.RawViewWalker().ok()?;
        let mut node = e.clone();
        for _ in 0..48 {
            if auto.CompareElements(&node, &root).ok()?.as_bool() {
                break;
            }
            node = walker.GetParentElement(&node).ok()?;
        }
        if !auto.CompareElements(&node, &root).ok()?.as_bool() {
            return None;
        }
        let pid = e.CurrentProcessId().ok()?;
        if pid <= 0 {
            return None;
        }
        let runtime = runtime_id(&e)?;
        let tp = e
            .GetCurrentPattern(UIA_TextPatternId)
            .ok()?
            .cast::<IUIAutomationTextPattern>()
            .ok()?;
        let selection = tp.GetSelection().ok()?;
        if selection.Length().ok()? != 1 {
            return None;
        }
        let range = selection.GetElement(0).ok()?;
        let text = range.GetText(100_001).ok()?.to_string();
        if text.encode_utf16().count() > 100_000 {
            return None;
        }
        let start_endpoint = TextPatternRangeEndpoint_Start;
        let copy = range.Clone().ok()?;
        let moved = copy
            .MoveEndpointByUnit(start_endpoint, TextUnit_Character, -1_000_000)
            .ok()?;
        if moved > 0
            || copy
                .CompareEndpoints(start_endpoint, &tp.DocumentRange().ok()?, start_endpoint)
                .ok()?
                != 0
        {
            return None;
        }
        let readonly = range
            .GetAttributeValue(UIA_IsReadOnlyAttributeId)
            .ok()
            .and_then(|v| bool::try_from(&v).ok());
        let value_readonly = e
            .GetCurrentPattern(UIA_ValuePatternId)
            .ok()
            .and_then(|p| p.cast::<IUIAutomationValuePattern>().ok())
            .and_then(|v| v.CurrentIsReadOnly().ok())
            .map(|b| b.as_bool());
        let editable = !text.trim().is_empty()
            && e.CurrentIsEnabled().ok()?.as_bool()
            && matches!(
                (readonly, value_readonly),
                (Some(false), Some(false) | None) | (None, Some(false))
            );
        if e.CurrentIsPassword().ok()?.as_bool()
            || !auto
                .CompareElements(&e, &auto.GetFocusedElement().ok()?)
                .ok()?
                .as_bool()
        {
            return None;
        }
        Some(Field {
            pid,
            runtime,
            start: moved.checked_neg()?,
            text,
            editable,
        })
    }
}

fn focused_info_of(auto: &IUIAutomation) -> Option<(String, String)> {
    // SAFETY: UIA calls on this thread's own objects.
    unsafe {
        let e = auto.GetFocusedElement().ok()?;
        let class = e
            .CurrentClassName()
            .map(|c| c.to_string())
            .unwrap_or_default();
        if class == DESKTOP_CLASS {
            return None;
        }
        let secret = e.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true);
        if secret {
            return None;
        }
        let kind = e
            .CurrentControlType()
            .ok()
            .and_then(kind_of)
            .unwrap_or("control")
            .to_string();
        let name = e.CurrentName().map(|n| n.to_string()).unwrap_or_default();
        Some((kind, name))
    }
}

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n")
}

fn verify_typed_of(auto: &IUIAutomation, expected: &str) -> Option<bool> {
    if expected.is_empty() {
        return None;
    }
    // SAFETY: UIA calls on this thread's own objects. Password status is checked before any text read.
    unsafe {
        let e = auto.GetFocusedElement().ok()?;
        let is_pw = e.CurrentIsPassword().ok()?.as_bool();
        if is_pw {
            return None;
        }
        let needle = normalize_newlines(expected);
        if let Ok(p) = e.GetCurrentPattern(UIA_ValuePatternId) {
            if let Ok(vp) = p.cast::<IUIAutomationValuePattern>() {
                if let Ok(val) = vp.CurrentValue() {
                    let hay = normalize_newlines(&val.to_string());
                    return Some(hay.contains(&needle));
                }
            }
        }
        if let Ok(p) = e.GetCurrentPattern(UIA_TextPatternId) {
            if let Ok(tp) = p.cast::<IUIAutomationTextPattern>() {
                if let Ok(range) = tp.DocumentRange() {
                    if let Ok(val) = range.GetText(4096) {
                        let hay = normalize_newlines(&val.to_string());
                        return Some(hay.contains(&needle));
                    }
                }
            }
        }
        None
    }
}

fn selection_of(el: &IUIAutomationElement) -> String {
    // SAFETY: UIA calls on this thread's own objects.
    unsafe {
        if el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true) {
            return String::new();
        }
        let Ok(p) = el.GetCurrentPattern(UIA_TextPatternId) else {
            return String::new();
        };
        let Ok(tp) = p.cast::<IUIAutomationTextPattern>() else {
            return String::new();
        };
        let Ok(ranges) = tp.GetSelection() else {
            return String::new();
        };
        let n = ranges.Length().unwrap_or(0);
        let mut parts = Vec::new();
        for i in 0..n {
            if let Ok(r) = ranges.GetElement(i) {
                if let Ok(t) = r.GetText(100_000) {
                    parts.push(t.to_string());
                }
            }
        }
        let text = parts.join("\n");
        if text.trim().is_empty() {
            String::new()
        } else {
            text
        }
    }
}

fn has_text_pattern(el: &IUIAutomationElement) -> bool {
    // SAFETY: UIA property read on this thread's own object.
    unsafe {
        el.GetCurrentPropertyValue(UIA_IsTextPatternAvailablePropertyId)
            .ok()
            .and_then(|v| bool::try_from(&v).ok())
            .unwrap_or(false)
    }
}

/// The focused control's selection, or None when nothing is focused or the focus reports the desktop.
fn selection_from_focus(auto: &IUIAutomation) -> Option<String> {
    // SAFETY: UIA calls on this thread's own objects.
    unsafe {
        let e = auto.GetFocusedElement().ok()?;
        let class = e
            .CurrentClassName()
            .map(|c| c.to_string())
            .unwrap_or_default();
        (class != DESKTOP_CLASS).then(|| selection_of(&e))
    }
}

fn selection_from_point(
    auto: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    x: i32,
    y: i32,
) -> String {
    // SAFETY: UIA calls on this thread's own objects.
    unsafe {
        let Ok(mut cur) = auto.ElementFromPoint(windows::Win32::Foundation::POINT { x, y }) else {
            return String::new();
        };
        // Walk up from the element under the mouse pointer: in browsers, Document/TextPattern sits above the clicked span.
        for _ in 0..14 {
            if has_text_pattern(&cur) {
                let r = selection_of(&cur);
                if !r.is_empty() {
                    return r;
                }
            }
            let Ok(parent) = walker.GetParentElement(&cur) else {
                break;
            };
            cur = parent;
        }
        String::new()
    }
}

fn selection_from_foreground(auto: &IUIAutomation, walker: &IUIAutomationTreeWalker) -> String {
    // SAFETY: UIA calls on this thread's own objects; the foreground handle is only passed back to UIA.
    unsafe {
        let h = GetForegroundWindow();
        if h == HWND::default() {
            return String::new();
        }
        let Ok(root) = auto.ElementFromHandle(h) else {
            return String::new();
        };
        let started = Instant::now();
        let mut q = VecDeque::from([root]);
        let mut seen = 0;
        while let Some(x) = q.pop_front() {
            if seen >= SEARCH_NODES || started.elapsed() >= SEARCH_BUDGET {
                break;
            }
            seen += 1;
            if has_text_pattern(&x) {
                let r = selection_of(&x);
                if !r.is_empty() {
                    return r;
                }
            }
            let mut c = walker.GetFirstChildElement(&x).ok();
            while let Some(child) = c {
                c = walker.GetNextSiblingElement(&child).ok();
                q.push_back(child);
            }
        }
        String::new()
    }
}

#[allow(non_upper_case_globals)] // the windows crate names these constants after the SDK
fn kind_of(id: UIA_CONTROLTYPE_ID) -> Option<&'static str> {
    Some(match id {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "button",
        UIA_CheckBoxControlTypeId => "checkbox",
        UIA_RadioButtonControlTypeId => "radio button",
        UIA_ComboBoxControlTypeId => "dropdown",
        UIA_EditControlTypeId => "text box",
        UIA_DocumentControlTypeId => "document",
        UIA_HyperlinkControlTypeId => "link",
        UIA_ListItemControlTypeId | UIA_DataItemControlTypeId => "list item",
        UIA_MenuItemControlTypeId => "menu item",
        UIA_TabItemControlTypeId => "tab",
        UIA_TreeItemControlTypeId => "tree item",
        UIA_SliderControlTypeId => "slider",
        _ => return None,
    })
}

/// Breadth first through the front window, nearest controls first, within a node and time budget.
fn controls(auto: &IUIAutomation) -> Vec<Control> {
    // SAFETY: the foreground handle is only passed back to UIA.
    let h = unsafe { GetForegroundWindow() };
    walk(auto, h, false)
}

/// FK-10: the same walk through one window, with its plain text too.
fn window_text(auto: &IUIAutomation, hwnd: isize) -> Vec<Control> {
    walk(auto, HWND(hwnd as _), true)
}

/// Breadth first through a window within a node and time budget: the controls a person could click or type in, and with
/// `text` also text, list items and groups that carry a name (a chat's messages). Password boxes are left out.
fn walk(auto: &IUIAutomation, h: HWND, text: bool) -> Vec<Control> {
    let (nodes, budget) = if text {
        (TEXT_NODES, TEXT_BUDGET)
    } else {
        (CONTROL_NODES, CONTROL_BUDGET)
    };
    // SAFETY: UIA calls on this thread's own objects; the window handle is only passed to UIA.
    unsafe {
        let (Ok(walker), Ok(root)) = (auto.ControlViewWalker(), auto.ElementFromHandle(h)) else {
            return vec![];
        };
        let started = Instant::now();
        let mut out = vec![];
        let mut q = VecDeque::from([root]);
        let mut seen = 0;
        while let Some(x) = q.pop_front() {
            if seen >= nodes || started.elapsed() >= budget {
                break;
            }
            seen += 1;
            let shown = !x.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(true);
            if x.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true) {
                continue;
            }
            if shown {
                let kind = x.CurrentControlType().ok().and_then(|id| {
                    kind_of(id).or_else(|| text.then(|| text_kind_of(id)).flatten())
                });
                if let (Some(kind), Ok(r)) = (kind, x.CurrentBoundingRectangle()) {
                    let name = x.CurrentName().map(|n| n.to_string()).unwrap_or_default();
                    if r.right > r.left && r.bottom > r.top && (!text || !name.trim().is_empty()) {
                        out.push(Control {
                            kind,
                            name,
                            rect: (r.left, r.top, r.right, r.bottom),
                        });
                    }
                }
            }
            let mut c = walker.GetFirstChildElement(&x).ok();
            while let Some(child) = c {
                c = walker.GetNextSiblingElement(&child).ok();
                q.push_back(child);
            }
        }
        out
    }
}

#[allow(non_upper_case_globals)] // the windows crate names these constants after the SDK
fn text_kind_of(id: UIA_CONTROLTYPE_ID) -> Option<&'static str> {
    Some(match id {
        UIA_TextControlTypeId => "text",
        UIA_GroupControlTypeId => "group",
        UIA_HeaderItemControlTypeId => "header",
        UIA_ImageControlTypeId => "image",
        UIA_MenuBarControlTypeId | UIA_ToolBarControlTypeId => "bar",
        _ => return None,
    })
}

fn read_selection(auto: &IUIAutomation, pt: Option<(i32, i32)>) -> String {
    match (selection_from_focus(auto), pt) {
        // The shortcut (no point) reads the focused control only, as before: empty there goes to the copy fallback,
        // never to an old selection in another pane.
        (Some(focused), None) => return focused,
        (Some(focused), Some(_)) if !focused.is_empty() => return focused,
        _ => {}
    }
    // SAFETY: UIA call on this thread's own object.
    let Ok(walker) = (unsafe { auto.ControlViewWalker() }) else {
        return String::new();
    };
    if let Some((x, y)) = pt {
        let at_pt = selection_from_point(auto, &walker, x, y);
        if !at_pt.is_empty() {
            return at_pt;
        }
    }
    selection_from_foreground(auto, &walker)
}

#[test]
fn stalled_field_read_never_queues_a_later_capture() {
    let (tx, rx) = channel();
    let worker = Uia {
        tx,
        field_busy: Default::default(),
    };
    let owner = (11, 12, 13);
    let deadline = Instant::now() + Duration::from_secs(1);
    let first = worker.request_field(owner, deadline).unwrap();
    drop(first); // Cancelling the caller does not interrupt a blocked provider.
    assert!(worker.request_field(owner, deadline).is_none());
    assert!(matches!(rx.try_recv(), Ok(Req::Field(..))));
    assert!(rx.try_recv().is_err());
}
