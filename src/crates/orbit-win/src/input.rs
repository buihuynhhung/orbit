//! Real mouse and keyboard for computer control, in physical pixels. Ported from the agent's PowerShell input helper.
//! Every command validates its input again here; the model's words never reach a shell.
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetCursorPos, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    IsHungAppWindow, IsWindowVisible, SetCursorPos,
};

/// Windows may restore a nonempty document on first launch. Ask for a fresh
/// window once in that case, without sending shortcuts into the old document.
pub fn open_blank_notepad(
    active: impl Fn() -> bool,
    foreground: impl Fn() -> isize,
) -> Option<(isize, isize)> {
    let previous = foreground();
    let mut restored = None;
    for _ in 0..2 {
        if !active() || !crate::shell::launch_installed("notepad", &active) {
            return None;
        }
        let start = Instant::now();
        let mut stable = None;
        while active() {
            if start.elapsed() >= Duration::from_secs(6) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(80));
            let root = foreground();
            let Some((edit, len)) = document(root) else {
                stable = None;
                continue;
            };
            let target = (root, edit.0 as isize);
            if root == previous || restored == Some(target) || foreground() != root {
                continue;
            }
            if stable != Some((target, len)) {
                stable = Some((target, len));
                continue;
            }
            if len == 0 {
                return Some(target);
            }
            restored = Some(target);
            break;
        }
    }
    None
}

fn document(window: isize) -> Option<(HWND, usize)> {
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetGUIThreadInfo, GetWindowLongW, IsChild, SendMessageTimeoutW,
        GUITHREADINFO, GWL_STYLE, SMTO_ABORTIFHUNG, WM_GETTEXTLENGTH,
    };
    let root = HWND(window as _);
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: query handles owned by Windows. Each output buffer lives through the call.
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(root, Some(&mut pid));
        if thread == 0
            || !matches!(program_for_pid(pid), Some((name, false)) if name.eq_ignore_ascii_case("notepad"))
        {
            return None;
        }
        GetGUIThreadInfo(thread, &mut info).ok()?;
        let edit = info.hwndFocus;
        let mut editor_pid = 0;
        GetWindowThreadProcessId(edit, Some(&mut editor_pid));
        if info.hwndActive != root
            || !IsChild(root, edit).as_bool()
            || editor_pid != pid
            || !IsWindowVisible(edit).as_bool()
        {
            return None;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(edit, &mut buf);
        let class = String::from_utf16_lossy(&buf[..n as usize]).to_ascii_lowercase();
        let style = GetWindowLongW(edit, GWL_STYLE);
        // ES_MULTILINE, without ES_PASSWORD or ES_READONLY.
        if !matches!(class.as_str(), "edit" | "richeditd2dpt" | "richeditd2d")
            || style & (4 | 0x20 | 0x800) != 4
        {
            return None;
        }
        let mut len = 0;
        let ok = SendMessageTimeoutW(
            edit,
            WM_GETTEXTLENGTH,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            300,
            Some(&mut len),
        );
        (ok.0 != 0).then_some((edit, len))
    }
}

/// Match only the active, writable Notepad document and its exact expected contents.
pub fn notepad_matches(target: (isize, isize), expected: &str) -> bool {
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_GETTEXT,
    };
    let Some((edit, len)) = document(target.0) else {
        return false;
    };
    if edit.0 as isize != target.1 || len != expected.encode_utf16().count() {
        return false;
    }
    if len == 0 {
        return true;
    }
    // SAFETY: the output buffer includes space for the terminator and stays live through the synchronous read.
    unsafe {
        let mut actual = vec![0u16; len + 1];
        let mut copied = 0;
        let read = SendMessageTimeoutW(
            edit,
            WM_GETTEXT,
            WPARAM(actual.len()),
            LPARAM(actual.as_mut_ptr() as isize),
            SMTO_ABORTIFHUNG,
            300,
            Some(&mut copied),
        );
        read.0 != 0 && copied == len && expected.encode_utf16().eq(actual[..len].iter().copied())
    }
}

/// Target the approved control directly so focus changes cannot redirect keystrokes.
pub fn insert_notepad(target: (isize, isize), text: &str, active: impl Fn() -> bool) -> bool {
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG};
    if text.is_empty()
        || text.chars().any(char::is_control)
        || !active()
        || !notepad_matches(target, "")
        || !active()
    {
        return false;
    }
    let line: Vec<u16> = text.encode_utf16().chain([0]).collect();
    const EM_REPLACESEL: u32 = 0xc2;
    // SAFETY: Windows marshals this synchronous system message. The terminated line
    // stays alive for the call. WPARAM(1) keeps the insertion undoable.
    unsafe {
        SendMessageTimeoutW(
            HWND(target.1 as _),
            EM_REPLACESEL,
            WPARAM(1),
            LPARAM(line.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        )
        .0 != 0
    }
}

fn key_event(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn mouse_event(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                mouseData: data as u32,
                ..Default::default()
            },
        },
    }
}

fn send(events: &[INPUT]) {
    if events.is_empty() {
        return;
    }
    // SAFETY: slice of fully initialised INPUT structs.
    unsafe { SendInput(events, std::mem::size_of::<INPUT>() as i32) };
}

/// Moves the real pointer in an eased glide the user can watch: 350-900 ms by distance.
pub fn glide(x: i32, y: i32, current: impl Fn() -> bool) {
    let mut p = POINT::default();
    // SAFETY: writes into a local POINT.
    let _ = unsafe { GetCursorPos(&mut p) };
    let (dx, dy) = (f64::from(x) - f64::from(p.x), f64::from(y) - f64::from(p.y));
    let ms = (120.0 + (dx * dx + dy * dy).sqrt() * 0.2).clamp(150.0, 350.0); // seen, not slow (#77)
    let start = Instant::now();
    while (start.elapsed().as_millis() as f64) < ms {
        if !current() {
            return;
        }
        let t = start.elapsed().as_millis() as f64 / ms;
        let e = if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
        };
        // SAFETY: moves the pointer; no memory is touched.
        let _ = unsafe { SetCursorPos((p.x as f64 + dx * e) as i32, (p.y as f64 + dy * e) as i32) };
        std::thread::sleep(Duration::from_millis(8));
    }
    if !current() {
        return;
    }
    // SAFETY: as above.
    let _ = unsafe { SetCursorPos(x, y) };
}

pub fn click(x: i32, y: i32, right: bool, count: u32, current: impl Fn() -> bool) -> bool {
    if !current() {
        return false;
    }
    // SAFETY: moves the pointer; no memory is touched.
    if unsafe { SetCursorPos(x, y) }.is_err() {
        return false;
    }
    std::thread::sleep(Duration::from_millis(40));
    let (down, up) = if right {
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
    } else {
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
    };
    for i in 0..count {
        if !current() {
            return false;
        }
        send(&[mouse_event(down, 0), mouse_event(up, 0)]);
        if i + 1 < count {
            std::thread::sleep(Duration::from_millis(60));
        }
    }
    true
}

/// Mouse wheel; positive scrolls down.
pub fn scroll(n: i32) {
    send(&[mouse_event(MOUSEEVENTF_WHEEL, -120 * n)]);
}

/// Unicode text, one key-down and key-up per UTF-16 unit; a newline is the Enter key, a carriage return is dropped.
pub fn type_text(text: &str) {
    type_text_if(text, || true);
}

/// A focus change or cancellation can occur between native input batches.
pub fn type_text_if(text: &str, current: impl Fn() -> bool) -> bool {
    let mut events = vec![];
    for u in text.encode_utf16() {
        if u == 0x0d {
            continue;
        }
        if u == 0x0a {
            events.push(key_event(VK_RETURN.0, 0, KEYBD_EVENT_FLAGS(0)));
            events.push(key_event(VK_RETURN.0, 0, KEYEVENTF_KEYUP));
        } else {
            events.push(key_event(0, u, KEYEVENTF_UNICODE));
            events.push(key_event(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
    }
    for chunk in events.chunks(200) {
        if !current() {
            return false;
        }
        send(chunk);
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

fn vk_of(key: &str) -> Option<u16> {
    Some(match key {
        "enter" => 0x0d,
        "tab" => 0x09,
        "escape" => 0x1b,
        "backspace" => 0x08,
        "delete" => 0x2e,
        "space" => 0x20,
        "win" => 0x5b,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        k if k.len() == 1
            && (k.as_bytes()[0].is_ascii_lowercase() || k.as_bytes()[0].is_ascii_digit()) =>
        {
            k.to_ascii_uppercase().as_bytes()[0] as u16
        }
        k => {
            let n: u16 = k
                .strip_prefix('f')?
                .parse()
                .ok()
                .filter(|n| (1..=12).contains(n))?;
            0x6f + n
        }
    })
}

/// Presses a combo that `orbit_core::agent::normalize_combo` accepted, e.g. "ctrl+t". Returns the reason when it will not.
pub fn press_key(combo: &str) -> Result<(), String> {
    if combo.contains("win") && combo != "win" && combo != "win+d" {
        return Err("That Windows-key shortcut is not allowed.".into());
    }
    if combo == "alt+f4" {
        return Err("Closing windows is not allowed.".into());
    }
    press_combo(combo)
}

/// Presses a shortcut the user set up for a ring action (`orbit_core::agent::user_combo` form), Windows-key ones included.
pub fn press_combo(combo: &str) -> Result<(), String> {
    let parts: Vec<&str> = combo.split('+').collect();
    let key = parts.last().copied().unwrap_or("");
    let mods = &parts[..parts.len().saturating_sub(1)];
    let vk = vk_of(key).ok_or("Not a key combination Orbit presses.")?;
    let mod_vk = |m: &str| match m {
        "ctrl" => Some(0x11u16),
        "alt" => Some(0x12),
        "shift" => Some(0x10),
        "win" => Some(0x5b),
        _ => None,
    };
    let mvks: Option<Vec<u16>> = mods.iter().map(|m| mod_vk(m)).collect();
    let mvks = mvks.ok_or("Not a key combination Orbit presses.")?;
    let extended = matches!(
        key,
        "up" | "down"
            | "left"
            | "right"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "delete"
            | "win"
    );
    let flags = if extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let mflags = |m: u16| {
        if m == 0x5b {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        }
    };
    let down: Vec<INPUT> = mvks.iter().map(|m| key_event(*m, 0, mflags(*m))).collect();
    let up: Vec<INPUT> = mvks
        .iter()
        .rev()
        .map(|m| key_event(*m, 0, mflags(*m) | KEYEVENTF_KEYUP))
        .collect();
    // The Windows key needs a moment held before its letter counts.
    let pause = || {
        if mvks.contains(&0x5b) {
            std::thread::sleep(Duration::from_millis(40));
        }
    };
    send(&down);
    pause();
    send(&[
        key_event(vk, 0, flags),
        key_event(vk, 0, flags | KEYEVENTF_KEYUP),
    ]);
    pause();
    send(&up);
    Ok(())
}

/// The app in front: its process name, and whether Orbit may not look into it (elevated or protected).
pub fn foreground() -> Option<(String, bool)> {
    // SAFETY: these calls only query the foreground window and its process ID.
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() {
            return Some((String::new(), true));
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        program_for_pid(pid)
    }
}

/// Only visible top-level windows, never titles, command lines or document paths.
pub fn profile_apps() -> Vec<String> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: EnumWindows calls synchronously with our live, exclusively borrowed set.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid != 0 && pid != std::process::id() {
                    (*(data.0 as *mut std::collections::BTreeSet<u32>)).insert(pid);
                }
            }
        }
        true.into()
    }
    let mut pids = std::collections::BTreeSet::<u32>::new();
    // SAFETY: the set stays alive and is only accessed by collect until enumeration returns.
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut pids) as isize),
        );
    }
    pids.into_iter()
        .filter_map(program_for_pid)
        .filter_map(|(name, blocked)| (!blocked).then_some(name))
        .collect()
}

fn program_for_pid(pid: u32) -> Option<(String, bool)> {
    // SAFETY: handles come from OpenProcess and are closed before returning.
    unsafe {
        let unreadable = match OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid)
        {
            Ok(p) => {
                let _ = CloseHandle(p);
                false
            }
            Err(_) => true,
        };
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Some((String::new(), true));
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            p,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return Some((String::new(), true));
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let name = std::path::Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some((name, unreadable))
    }
}

/// Ignore Orbit's own windows and any switch during the process query.
pub fn profile_foreground() -> Option<(String, bool)> {
    let window = crate::keys::grab_foreground();
    if window == 0 || crate::keys::foreground_is_self() {
        return None;
    }
    let result = foreground()?;
    (window == crate::keys::grab_foreground()).then_some(result)
}

/// Fork: the title of the window in front (empty when there is none).
pub fn foreground_title() -> String {
    // SAFETY: reads the foreground window's title into a local buffer.
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// Whether Windows reports the foreground window as hung (not responding to messages).
pub fn foreground_hung() -> bool {
    // SAFETY: queries responsiveness of the current foreground HWND.
    unsafe {
        let h = GetForegroundWindow();
        !h.0.is_null() && IsHungAppWindow(h).as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_virtual_codes() {
        assert_eq!(vk_of("enter"), Some(0x0d));
        assert_eq!(vk_of("a"), Some(0x41));
        assert_eq!(vk_of("7"), Some(0x37));
        assert_eq!(vk_of("f5"), Some(0x6f + 5));
        assert_eq!(vk_of("f13"), None);
        assert_eq!(vk_of("ab"), None);
    }

    #[test]
    fn refused_combos_never_reach_the_keyboard() {
        assert!(press_key("alt+f4").is_err());
        assert!(press_key("win+r").is_err());
        assert!(press_key("super+a").is_err());
    }

    #[test]
    fn the_foreground_app_can_be_read() {
        // A console session always has one; the value only needs to be well formed.
        if let Some((name, _)) = foreground() {
            assert!(!name.contains('\\'));
        }
    }
}
