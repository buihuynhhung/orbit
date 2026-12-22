//! Screen capture: one picture per display, taken before any overlay shows, so the overlay can never appear in the
//! result and the frame is the moment the user chose from.
use std::ffi::c_void;
use windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO, SRCCOPY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

pub use orbit_core::shot::Shot;

struct Mon {
    rect: RECT,
    scale: f64,
}

unsafe extern "system" fn collect(
    hm: HMONITOR,
    _dc: HDC,
    _r: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    // SAFETY: `data` is the address of the Vec passed to EnumDisplayMonitors below.
    let list = unsafe { &mut *(data.0 as *mut Vec<Mon>) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain queries on the monitor handle Windows just gave us.
    unsafe {
        if GetMonitorInfoW(hm, &mut mi).as_bool() {
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            list.push(Mon {
                rect: mi.rcMonitor,
                scale: dx as f64 / 96.0,
            });
        }
    }
    TRUE
}

fn monitors() -> Vec<Mon> {
    let mut list: Vec<Mon> = vec![];
    // SAFETY: the callback only runs during this call and `list` outlives it.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut list as *mut Vec<Mon> as isize),
        );
    }
    list
}

/// Copies one rectangle of the virtual screen into RGBA bytes.
fn grab(r: &RECT) -> Option<Vec<u8>> {
    render(r, None)
}

fn render(r: &RECT, target: Option<windows::Win32::Foundation::HWND>) -> Option<Vec<u8>> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    // SAFETY: every GDI object created here is released before returning.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        let ok = if let Some(hwnd) = target {
            use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
            // PW_RENDERFULLCONTENT. Never fall back to desktop pixels for a window request.
            !bmp.is_invalid()
                && !dc.is_invalid()
                && !old.is_invalid()
                && PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(2)).as_bool()
        } else {
            BitBlt(
                dc,
                0,
                0,
                w,
                h,
                Some(screen),
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            )
            .is_ok()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = if ok {
            GetDIBits(
                dc,
                bmp,
                0,
                h as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut bi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        if lines == 0 || (target.is_some() && lines != h) {
            return None;
        }
        for px in buf.chunks_mut(4) {
            px.swap(0, 2); // BGRA to RGBA
            px[3] = 255;
        }
        Some(buf)
    }
}

/// Render the target itself, including its invisible resize border. The caller crops to DWM bounds.
pub fn capture_window(hwnd: isize) -> Option<Shot> {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::GetWindowRect};
    let h = HWND(hwnd as _);
    let mut r = RECT::default();
    // SAFETY: Windows validates the handle and writes to a local RECT.
    unsafe { GetWindowRect(h, &mut r).ok()? };
    let width = u32::try_from(r.right.checked_sub(r.left)?).ok()?;
    let height = u32::try_from(r.bottom.checked_sub(r.top)?).ok()?;
    if width.checked_mul(height)? > 32_000_000 {
        return None;
    }
    Some(Shot {
        x: r.left,
        y: r.top,
        width,
        height,
        scale: 1.0,
        rgba: render(&r, Some(h))?,
    })
}

/// A picture of every display. Empty if nothing could be captured.
pub fn capture_all() -> Vec<Shot> {
    monitors()
        .into_iter()
        .filter_map(|m| {
            let rgba = grab(&m.rect)?;
            Some(Shot {
                x: m.rect.left,
                y: m.rect.top,
                width: (m.rect.right - m.rect.left) as u32,
                height: (m.rect.bottom - m.rect.top) as u32,
                scale: m.scale,
                rgba,
            })
        })
        .collect()
}

/// The primary display, whole: its picture and rectangle (physical pixels).
pub fn capture_primary() -> Option<Shot> {
    let (area, scale) = crate::screen::primary();
    let rect = RECT {
        left: area.x as i32,
        top: area.y as i32,
        right: (area.x + area.w) as i32,
        bottom: (area.y + area.h) as i32,
    };
    let rgba = grab(&rect)?;
    Some(Shot {
        x: rect.left,
        y: rect.top,
        width: area.w as u32,
        height: area.h as u32,
        scale,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "creates temporary non-activating test windows on an interactive desktop"]
    fn companion_refuses_hidden_and_covered_windows() {
        use crate::keys::visible_target;
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::*;
        // SAFETY: only synthetic STATIC windows owned by this test thread are shown and destroyed.
        unsafe {
            let create = || {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("Orbit test"),
                    WS_POPUP,
                    32,
                    32,
                    120,
                    50,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            let target = create();
            let id = target.0 as isize;
            assert!(visible_target(id, 0).is_none());
            let _ = ShowWindow(target, SW_SHOWNOACTIVATE);
            assert!(visible_target(id, 0).is_some());
            let shot = capture_window(id).unwrap();
            assert_eq!((shot.width, shot.height), (120, 50));
            let other = create();
            let _ = ShowWindow(other, SW_SHOWNOACTIVATE);
            assert!(visible_target(id, 0).is_none());
            assert!(visible_target(id, other.0 as isize).is_some());
            DestroyWindow(other).unwrap();
            let _ = ShowWindow(target, SW_SHOWMINNOACTIVE);
            assert!(visible_target(id, 0).is_none());
            DestroyWindow(target).unwrap();
            assert!(visible_target(id, 0).is_none());
        }
    }

    #[test]
    fn the_real_screen_can_be_captured() {
        let shots = capture_all();
        if let Some(s) = shots.first() {
            assert_eq!(s.rgba.len(), (s.width * s.height * 4) as usize);
        }
    }
}
