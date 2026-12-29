//! Temporary clipboard access requires a complete snapshot and a matching sequence number.
use std::time::Duration;
use windows::Win32::Foundation::{
    GetLastError, GlobalFree, SetLastError, ERROR_SUCCESS, HANDLE, HGLOBAL, HWND,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowThreadProcessId, HWND_MESSAGE,
};

pub const CF_UNICODETEXT: u32 = 13;
type Item = (u32, Vec<u8>);

pub struct Snapshot {
    sequence: u32,
    items: Vec<Item>,
}

// GDI handles, owner-display and private formats cannot safely be copied as HGLOBAL bytes.
fn is_handle_format(fmt: u32) -> bool {
    matches!(
        fmt,
        2 | 3 | 9 | 14 | 0x80 | 0x82 | 0x83 | 0x8e | 0x200..=0x3ff
    )
}

struct Open(Option<HWND>);

impl Open {
    fn new() -> Option<Self> {
        Self::acquire(None)
    }

    fn writer() -> Option<Self> {
        // SAFETY: a message-only STATIC window on this thread supplies the owner required
        // by EmptyClipboard. It is destroyed on this thread after CloseClipboard.
        let owner = unsafe {
            CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .ok()?
        };
        Self::acquire(Some(owner))
    }

    fn acquire(owner: Option<HWND>) -> Option<Self> {
        for _ in 0..10 {
            // SAFETY: the owner is either absent or a live window on this thread.
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Self(owner));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(hwnd) = owner {
            // SAFETY: acquire owns this window until a successful open.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: only a successful OpenClipboard constructs Open.
        unsafe {
            let _ = CloseClipboard();
            if let Some(hwnd) = self.0 {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

fn sequence() -> Option<u32> {
    // SAFETY: reads the current station's clipboard counter without touching its contents.
    let n = unsafe { GetClipboardSequenceNumber() };
    (n != 0).then_some(n)
}

pub fn snapshot() -> Option<Snapshot> {
    snapshot_open(Open::new())
}

fn snapshot_open(open: Option<Open>) -> Option<Snapshot> {
    let _open = open?;
    let mut formats = Vec::new();
    let mut fmt = 0;
    loop {
        // SAFETY: the clipboard stays open for the full enumeration. Zero can also mean an error.
        unsafe {
            SetLastError(ERROR_SUCCESS);
            fmt = EnumClipboardFormats(fmt);
            if fmt == 0 {
                if GetLastError() != ERROR_SUCCESS {
                    return None;
                }
                break;
            }
        }
        formats.push(fmt);
    }
    let items = orbit_core::clipboard::collect_formats(formats, usize::MAX, read_format)?;
    Some(Snapshot {
        sequence: sequence()?,
        items,
    })
}

fn read_format(fmt: u32) -> Option<Vec<u8>> {
    if is_handle_format(fmt) {
        return None;
    }
    // SAFETY: caller holds the clipboard open. Copy only the locked allocation, never a handle.
    unsafe {
        let g = HGLOBAL(GetClipboardData(fmt).ok()?.0);
        let n = GlobalSize(g);
        if n == 0 || n > isize::MAX as usize {
            return None;
        }
        let p = GlobalLock(g);
        if p.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(p as *const u8, n).to_vec();
        let _ = GlobalUnlock(g);
        Some(bytes)
    }
}

struct Allocation(HGLOBAL);

impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: successful SetClipboardData transfers ownership and forgets this guard.
        let _ = unsafe { GlobalFree(Some(self.0)) };
    }
}

fn prepare(items: &[Item]) -> Option<Vec<(u32, Allocation)>> {
    items
        .iter()
        .map(|(fmt, data)| {
            if *fmt == 0 || is_handle_format(*fmt) || data.is_empty() {
                return None;
            }
            // SAFETY: allocate the exact byte count and write only while locked.
            unsafe {
                let g = Allocation(GlobalAlloc(GMEM_MOVEABLE, data.len()).ok()?);
                let p = GlobalLock(g.0) as *mut u8;
                if p.is_null() {
                    return None;
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                let _ = GlobalUnlock(g.0);
                Some((*fmt, g))
            }
        })
        .collect()
}

fn publish(_open: &Open, items: Vec<(u32, Allocation)>) -> bool {
    // SAFETY: caller owns the clipboard lock. Each successful transfer releases its guard.
    unsafe {
        if EmptyClipboard().is_err() {
            return false;
        }
        let mut ok = true;
        for (fmt, g) in items {
            if SetClipboardData(fmt, Some(HANDLE(g.0 .0))).is_ok() {
                std::mem::forget(g);
            } else {
                ok = false;
            }
        }
        ok
    }
}

pub fn set(items: &[Item]) -> bool {
    let Some(data) = prepare(items) else {
        return false;
    };
    Open::writer().is_some_and(|open| publish(&open, data))
}

pub fn clear() {
    set(&[]);
}

pub(crate) fn unchanged(expected: u32) -> bool {
    sequence() == Some(expected)
}

pub(crate) fn temporary_text(saved: &Snapshot, text: &str) -> Option<u32> {
    let data = prepare(&[text_to_item(text)])?;
    // Reserve rollback storage before clearing anything. While this writer still
    // holds the lock no other application can have published a newer copy.
    let rollback = prepare(&saved.items)?;
    let open = Open::writer()?;
    if !unchanged(saved.sequence) {
        return None;
    }
    if publish(&open, data) {
        if let Some(version) = sequence().filter(|&n| n != saved.sequence) {
            return Some(version);
        }
    }
    publish(&open, rollback);
    None
}

pub(crate) fn restore(saved: &Snapshot, expected: u32) -> bool {
    let Some(data) = prepare(&saved.items) else {
        return false;
    };
    let Some(open) = Open::writer() else {
        return false;
    };
    restore_if_current(expected, sequence(), || publish(&open, data))
}

fn restore_if_current(expected: u32, actual: Option<u32>, write: impl FnOnce() -> bool) -> bool {
    actual == Some(expected) && write()
}

fn process(hwnd: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: the handle is queried only and pid points to writable storage.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    (pid != 0).then_some(pid)
}

/// Never clear the original just to detect Ctrl+C. Only consume a change from the target process.
pub(crate) fn copied_text(saved: &Snapshot, target: isize) -> Option<String> {
    if target == 0 || crate::keys::grab_foreground() != target || !unchanged(saved.sequence) {
        return None;
    }
    let pid = process(HWND(target as *mut _))?;
    crate::keys::send_copy();
    let until = std::time::Instant::now() + Duration::from_millis(600);
    while unchanged(saved.sequence) {
        if std::time::Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let open = Open::new()?;
    // SAFETY: read the owner under the same lock as its data.
    if process(unsafe { GetClipboardOwner() }.ok()?)? != pid {
        return None;
    }
    let text = read_text_open();
    let expected = sequence()?;
    drop(open);
    restore(saved, expected);
    text
}

pub fn text_to_item(text: &str) -> (u32, Vec<u8>) {
    let mut bytes: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    bytes.shrink_to_fit();
    (CF_UNICODETEXT, bytes)
}

pub fn set_text(text: &str) -> bool {
    set(&[text_to_item(text)])
}

/// Plain text on the clipboard now, without copying every other format.
pub fn read_text() -> Option<String> {
    let _open = Open::new()?;
    read_text_open()
}

fn read_text_open() -> Option<String> {
    let bytes = read_format(CF_UNICODETEXT)?;
    let units: Vec<u16> = bytes
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    let s = String::from_utf16_lossy(&units);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// A picture for pasting: a device-independent bitmap (what older apps read) and a registered "PNG" format (what newer ones read).
pub fn set_image(rgba: &[u8], width: u32, height: u32, png: &[u8]) -> bool {
    let mut dib = Vec::with_capacity(40 + rgba.len());
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(width as i32).to_le_bytes());
    dib.extend_from_slice(&(height as i32).to_le_bytes()); // positive: rows run bottom to top
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&(rgba.len() as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    for row in (0..height as usize).rev() {
        for px in rgba[row * width as usize * 4..(row + 1) * width as usize * 4]
            .chunks(4)
            .filter(|p| p.len() == 4)
        {
            dib.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    // SAFETY: registers a format name; the returned id is just a number.
    let png_format = unsafe { RegisterClipboardFormatW(windows::core::w!("PNG")) };
    png_format != 0 && set(&[(8, dib), (png_format, png.to_vec())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_lock_failure_is_not_an_empty_snapshot() {
        assert!(snapshot_open(None).is_none());
    }

    #[test]
    fn unsupported_handles_abort_the_whole_snapshot() {
        for format in [2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8e, 0x300] {
            assert!(is_handle_format(format));
            assert!(prepare(&[text_to_item("plain"), (format, vec![1])]).is_none());
        }
    }

    #[test]
    fn restore_skips_a_newer_copy_or_unavailable_sequence() {
        for actual in [None, Some(12)] {
            assert!(!restore_if_current(11, actual, || panic!(
                "overwrote clipboard"
            )));
        }
        assert!(restore_if_current(11, Some(11), || true));
        assert!(!restore_if_current(11, Some(11), || false));
    }

    #[test]
    fn prepares_plain_and_rich_text_without_touching_the_clipboard() {
        let items = [
            text_to_item("Xin chào Việt Nam — 👋"),
            (0xc001, b"{\\rtf1 hello}\0".to_vec()),
            (8, vec![40, 0, 0, 0, 1, 0, 0, 0]), // DIB storage is bytes, unlike CF_BITMAP.
        ];
        let buffers = prepare(&items).unwrap();
        assert_eq!(buffers.len(), items.len());
        for ((fmt, buf), (expected, bytes)) in buffers.iter().zip(&items) {
            assert_eq!(fmt, expected);
            // SAFETY: prepare allocated these bytes and the guard still owns the buffer.
            unsafe {
                let p = GlobalLock(buf.0);
                assert!(!p.is_null());
                assert_eq!(
                    std::slice::from_raw_parts(p.cast::<u8>(), bytes.len()),
                    bytes
                );
                let _ = GlobalUnlock(buf.0);
            }
        }
    }

    #[test]
    fn text_item_is_utf16_nul_terminated() {
        let (f, b) = text_to_item("A\u{645}");
        assert_eq!(f, CF_UNICODETEXT);
        assert_eq!(b, vec![0x41, 0, 0x45, 0x06, 0, 0]);
    }
}
