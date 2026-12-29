//! Key sending and key state. Ported from the key helper script of Orbit 0.0.18.
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorInfo, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, LoadCursorW, SetForegroundWindow, CURSORINFO, CURSOR_SHOWING, IDC_IBEAM,
};

fn input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    }
}

fn send(events: &[INPUT]) {
    // SAFETY: slice of fully initialised INPUT structs.
    unsafe { SendInput(events, std::mem::size_of::<INPUT>() as i32) };
}

pub fn is_down(vk: u16) -> bool {
    // SAFETY: reads key state only.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

const VK_ALT: u16 = 0x12;
const VK_SHIFT_: u16 = 0x10;
const VK_CTRL: u16 = 0x11;

/// Sends Ctrl+`vk`. Alt and Shift are released first, but only if still held: an Alt key-up with no
/// key-down opens KeyTips and swallows Ctrl+C (Notepad), so a dummy key (0xE8) is sent around it.
fn send_ctrl(vk: u16) {
    if is_down(VK_ALT) {
        send(&[input(0xE8, false), input(0xE8, true), input(VK_ALT, true)]);
    }
    if is_down(VK_SHIFT_) {
        send(&[input(VK_SHIFT_, true)]);
    }
    send(&[
        input(VK_CTRL, false),
        input(vk, false),
        input(vk, true),
        input(VK_CTRL, true),
    ]);
}

pub fn send_copy() {
    send_ctrl(0x43);
}

pub fn send_paste() {
    send_ctrl(0x56);
}

pub(crate) fn paste_keys_released() -> bool {
    [VK_CTRL, VK_SHIFT_, VK_ALT, 0x56, 0x5b, 0x5c]
        .into_iter()
        .all(|vk| !is_down(vk))
}

/// The shortcut may still be physically depressed. Never release user modifiers
/// to force a paste or retry an ambiguous partial Ctrl+V.
pub(crate) fn checked_paste() -> bool {
    if !paste_keys_released() {
        return false;
    }
    let chord = [
        input(VK_CTRL, false),
        input(0x56, false),
        input(0x56, true),
        input(VK_CTRL, true),
    ];
    // SAFETY: four initialized keyboard events, each valid for this synchronous call.
    let count = unsafe { SendInput(&chord, std::mem::size_of::<INPUT>() as i32) };
    match count {
        4 => return true,
        1 | 3 => send(&chord[3..]),
        2 => send(&chord[2..]),
        _ => {}
    }
    false
}

/// True only if every key group has at least one key down. A group is a list of alternatives
/// (for example left or right Ctrl). An empty spec reads as "not held", so a push-to-talk recording ends.
pub fn held(groups: &[&[u16]]) -> bool {
    !groups.is_empty() && groups.iter().all(|g| g.iter().any(|k| is_down(*k)))
}

/// The window that has focus now, so it can be given focus back later.
pub fn grab_foreground() -> isize {
    // SAFETY: returns a window handle; it is only compared or passed back to the OS.
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn restore_foreground(hwnd: isize) {
    if hwnd != 0 {
        // SAFETY: the handle came from GetForegroundWindow; a stale handle just makes the call fail.
        let _ = unsafe { SetForegroundWindow(HWND(hwnd as _)) };
    }
}

/// Fork (FK-10): where a window is on the virtual screen, physical pixels (left, top, right, bottom), without the invisible
/// resize border. None when the window is gone, hidden or minimized.
pub fn window_rect(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
    if hwnd == 0 {
        return None;
    }
    let h = HWND(hwnd as _);
    let mut r = RECT::default();
    // SAFETY: plain queries on a window handle (a stale one makes them fail); `r` is a RECT of the size passed.
    let ok = unsafe {
        IsWindowVisible(h).as_bool()
            && !IsIconic(h).as_bool()
            && (DwmGetWindowAttribute(
                h,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut r as *mut RECT as *mut std::ffi::c_void,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok()
                || GetWindowRect(h, &mut r).is_ok())
    };
    (ok && r.right > r.left && r.bottom > r.top).then_some((r.left, r.top, r.right, r.bottom))
}

/// Require an unobstructed target. The companion is masked separately.
pub fn visible_target(hwnd: isize, panel: isize) -> Option<orbit_core::shot::Area> {
    use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, GW_HWNDNEXT};
    let r = window_rect(hwnd)?;
    // SAFETY: read-only window queries. Bound the walk if Z order changes underneath us.
    unsafe {
        let mut h = GetTopWindow(None).ok()?;
        for _ in 0..1024 {
            let id = h.0 as isize;
            if id == hwnd {
                return Some(r);
            }
            if id != panel && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                let mut b = RECT::default();
                GetWindowRect(h, &mut b).ok()?;
                if b.left < r.2 && b.right > r.0 && b.top < r.3 && b.bottom > r.1 {
                    return None;
                }
            }
            h = GetWindow(h, GW_HWNDNEXT).ok()?;
        }
    }
    None
}

/// True when the active foreground window belongs to this Orbit process.
pub fn foreground_is_self() -> bool {
    // SAFETY: reads foreground HWND and its owning PID; no memory is modified.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid != 0 && pid == GetCurrentProcessId()
    }
}

/// Sends a harmless dummy key while Alt is held so releasing Alt does not activate the app's menu bar / KeyTips.
pub fn cancel_alt_menu() {
    if is_down(VK_ALT) {
        send(&[input(0xE8, false), input(0xE8, true)]);
    }
}

/// True when the active mouse cursor is the system text-selection I-beam (`IDC_IBEAM`).
pub fn cursor_is_ibeam() -> bool {
    // SAFETY: reads global cursor handle and system I-beam handle without modifying memory.
    unsafe {
        let Ok(ibeam) = LoadCursorW(None, IDC_IBEAM) else {
            return false;
        };
        let mut info = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        GetCursorInfo(&mut info).is_ok()
            && (info.flags.0 & CURSOR_SHOWING.0) != 0
            && info.hCursor == ibeam
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_spec_is_not_held() {
        assert!(!held(&[]));
    }

    #[test]
    fn an_unused_virtual_key_is_up() {
        assert!(!held(&[&[0xFE]]));
    }
}
