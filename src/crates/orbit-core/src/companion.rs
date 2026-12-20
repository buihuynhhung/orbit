//! The companion: a character that sits in a corner of the screen. Clicking it opens the action menu for the current selection,
//! double-clicking opens the chat, dragging moves it, right-clicking hides it until it is shown again from the tray.
//! Only the pure parts live here (skins, sizes, placement, the custom picture), so they can be tested on any machine.

/// The built-in characters, then `custom` for a picture the user chose.
pub const SKINS: [&str; 4] = ["robot", "girl", "cat", "custom"];
pub const DEFAULT_SKIN: &str = "robot";
pub const MIN_SIZE: u16 = 72;
pub const MAX_SIZE: u16 = 240;
pub const DEFAULT_SIZE: u16 = 120;
/// Distance from the corner of the work area, in logical pixels.
pub const MARGIN: f64 = 24.0;
/// A custom picture is kept as a data URL; anything larger than this is refused (a GIF of a few seconds fits easily).
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
/// Saved position meaning "not moved yet": the companion sits in the bottom-right corner.
pub const AUTO: i32 = -1;

pub fn valid_skin(s: &str) -> bool {
    SKINS.contains(&s)
}

/// A rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where the companion's window goes (top-left, physical pixels). `side` is its size in physical pixels; `saved` is where the
/// user last dropped it. A saved spot is kept on screen: after a monitor change it is pulled back inside the work area.
pub fn place(work: Rect, scale: f64, side: f64, saved: Option<(i32, i32)>) -> (i32, i32) {
    let margin = MARGIN * scale;
    let max_x = (work.x + work.w - side).max(work.x);
    let max_y = (work.y + work.h - side).max(work.y);
    let (x, y) = match saved {
        Some((x, y)) if x != AUTO || y != AUTO => (f64::from(x), f64::from(y)),
        _ => (max_x - margin, max_y - margin),
    };
    (
        x.clamp(work.x, max_x).round() as i32,
        y.clamp(work.y, max_y).round() as i32,
    )
}

/// Checks a picture the user chose for the custom character: a base64 data URL of a PNG, GIF, WebP or JPEG, small enough.
pub fn valid_image(data_url: &str) -> Result<(), String> {
    const KINDS: [&str; 4] = ["png", "gif", "webp", "jpeg"];
    let ok_kind = KINDS
        .iter()
        .any(|k| data_url.starts_with(&format!("data:image/{k};base64,")));
    if !ok_kind {
        return Err("The picture must be a PNG, GIF, WebP or JPEG file.".into());
    }
    if data_url.len() > MAX_IMAGE_BYTES {
        return Err("The picture is too large (4 MB at most).".into());
    }
    let body = &data_url[data_url.find(',').map_or(0, |i| i + 1)..];
    if body.is_empty()
        || !body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    {
        return Err("The picture could not be read.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1920.0,
        h: 1040.0,
    };

    #[test]
    fn auto_sits_bottom_right_inside_the_margin() {
        assert_eq!(place(WORK, 1.0, 120.0, None), (1776, 896));
        assert_eq!(place(WORK, 1.0, 120.0, Some((AUTO, AUTO))), (1776, 896));
        assert_eq!(place(WORK, 1.5, 180.0, None), (1704, 824));
    }

    #[test]
    fn saved_spot_is_kept_and_pulled_back_on_screen() {
        assert_eq!(place(WORK, 1.0, 120.0, Some((100, 200))), (100, 200));
        assert_eq!(place(WORK, 1.0, 120.0, Some((5000, 5000))), (1800, 920));
        assert_eq!(place(WORK, 1.0, 120.0, Some((-300, 10))), (0, 10));
    }

    #[test]
    fn second_monitor_work_area() {
        let right = Rect {
            x: 1920.0,
            y: 0.0,
            w: 1280.0,
            h: 1024.0,
        };
        assert_eq!(place(right, 1.0, 100.0, None), (3076, 900));
    }

    #[test]
    fn skins() {
        assert!(
            valid_skin("robot") && valid_skin("girl") && valid_skin("cat") && valid_skin("custom")
        );
        assert!(!valid_skin("") && !valid_skin("Robot"));
    }

    #[test]
    fn images() {
        assert!(valid_image("data:image/png;base64,iVBORw0KGgo=").is_ok());
        assert!(valid_image("data:image/gif;base64,R0lGODlh").is_ok());
        assert!(valid_image("data:image/svg+xml;base64,PHN2Zz4=").is_err()); // SVG can carry script
        assert!(valid_image("data:text/html;base64,PGI+").is_err());
        assert!(valid_image("data:image/png;base64,").is_err());
        assert!(valid_image("data:image/png;base64,<script>").is_err());
        let big = format!("data:image/png;base64,{}", "A".repeat(MAX_IMAGE_BYTES));
        assert!(valid_image(&big).is_err());
    }
}
