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

/// What the companion can say in its speech bubble. The page picks the words (and translates them); Rust only names the moment.
/// `greet` on start, `done` and `error` when an action ends, `hello` when the user wakes it after it fell asleep.
pub const SAYINGS: [&str; 4] = ["greet", "done", "error", "hello"];
/// The speech bubble, in logical pixels.
pub const BUBBLE_W: f64 = 220.0;
pub const BUBBLE_H: f64 = 76.0;

/// The chat panel that opens over the character on a click: a fixed width, and as tall as its content within these bounds.
pub const PANEL_W: f64 = 300.0;
pub const PANEL_MIN_H: f64 = 120.0;
pub const PANEL_MAX_H: f64 = 340.0;
/// The panel keeps this many messages of its conversation (older ones drop off); "Continue in chat" carries them over.
pub const PANEL_MAX_MESSAGES: usize = 12;

/// The panel height the page asked for, in logical pixels, kept within bounds (and a sane number).
pub fn panel_height(asked: f64) -> f64 {
    if asked.is_finite() {
        asked.clamp(PANEL_MIN_H, PANEL_MAX_H).round()
    } else {
        PANEL_MIN_H
    }
}

/// Added to the panel chat's instructions, so a command comes back in a form the panel can offer to type.
pub const TYPE_HINT: &str = "When the user asks for a command or for text to type into their app, put exactly that in one fenced code block, on one line, with nothing else in the block. The user can have it typed into the app they are in; they check it and press Enter themselves.";
/// The longest command the panel types.
pub const MAX_COMMAND_CHARS: usize = 1000;

/// A command the panel may type: one non-empty line, not too long, no control characters (so it can never press Enter or Tab).
pub fn valid_command(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= MAX_COMMAND_CHARS
        && !s.chars().any(char::is_control)
}

/// The command in a panel answer: the only fenced code block, when it holds one line. A shell prompt in front of it
/// (`$ `, `> `, `PS> `, `C:\>`) is dropped. `None` when there is no block, more than one, or more than one line.
pub fn command_to_type(reply: &str) -> Option<String> {
    let parts: Vec<&str> = reply.split("```").collect();
    // Text, block, text: exactly one block, closed.
    if parts.len() != 3 {
        return None;
    }
    let block = parts[1];
    // The first line of a block may name its language (```cmd); the command is then on the next line.
    let body = match block.split_once('\n') {
        Some((lang, rest)) if !lang.trim().contains(' ') && !rest.trim().is_empty() => rest,
        _ => block,
    };
    let body = body.trim();
    if body.contains('\n') {
        return None;
    }
    let mut cmd = body;
    for prompt in ["PS> ", "$ ", "> "] {
        if let Some(rest) = cmd.strip_prefix(prompt) {
            cmd = rest;
        }
    }
    if let Some(i) = cmd.find(":\\>") {
        if i == 1 && cmd.as_bytes()[0].is_ascii_alphabetic() {
            cmd = &cmd[4..];
        }
    }
    let cmd = cmd.trim();
    valid_command(cmd).then(|| cmd.to_string())
}

/// A command that can delete files, change the system or stop the machine. With "Run commands without asking" on, these
/// still wait for the user's click and are typed without Enter. Matched on whole words, case-insensitively.
pub fn risky_command(cmd: &str) -> bool {
    const WORDS: [&str; 33] = [
        "del",
        "erase",
        "rd",
        "rmdir",
        "rm",
        "format",
        "diskpart",
        "shutdown",
        "reboot",
        "poweroff",
        "halt",
        "reg",
        "bcdedit",
        "cipher",
        "takeown",
        "icacls",
        "attrib",
        "dd",
        "mkfs",
        "chmod",
        "chown",
        "sudo",
        "su",
        "runas",
        "remove-item",
        "clear-disk",
        "format-volume",
        "stop-computer",
        "restart-computer",
        "set-executionpolicy",
        "move",
        "mv",
        "kill",
    ];
    const PARTS: [&str; 6] = [">", "|", "&", ";", "`", "$("];
    let low = cmd.to_ascii_lowercase();
    // Redirects, pipes and chains can hide anything after them; a script from the web (curl, iwr) as well.
    if PARTS.iter().any(|p| low.contains(p)) || low.contains("http://") || low.contains("https://")
    {
        return true;
    }
    low.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
        .filter(|w| !w.is_empty())
        .any(|w| {
            let w = w.strip_suffix(".exe").unwrap_or(w);
            WORDS.contains(&w) || w == "taskkill" || w == "stop-process"
        })
}

/// A friendly name for the app the panel would type into, from its process name.
pub fn app_label(exe: &str) -> String {
    match exe.to_ascii_lowercase().as_str() {
        "cmd" => "Command Prompt".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        "windowsterminal" | "wt" => "Terminal".into(),
        "gnome-terminal-server"
        | "gnome-terminal"
        | "konsole"
        | "xterm"
        | "kitty"
        | "alacritty"
        | "tilix"
        | "xfce4-terminal"
        | "terminator"
        | "wezterm-gui"
        | "ptyxis" => "Terminal".into(),
        _ => exe.to_string(),
    }
}

pub fn valid_saying(s: &str) -> bool {
    SAYINGS.contains(&s)
}

/// The companion window and what sits where inside it. Window bounds are physical pixels; the offsets are logical (CSS) pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// The character's top-left inside the window.
    pub char_x: f64,
    pub char_y: f64,
    /// The bubble's top-left inside the window, and where its tail points (from the bubble's left edge).
    pub bubble_x: f64,
    pub bubble_y: f64,
    pub tail_x: f64,
    /// The bubble hangs under the character (no room above it).
    pub below: bool,
}

/// Lays out the window for a character at (`cx`, `cy`) of `side` physical pixels. Without a bubble the window is the character.
/// With one (its size in logical pixels: the speech bubble or the chat panel), the window grows to hold it above the character
/// (below it near the top of the screen), centred on it but kept inside the work area. The character never moves on screen.
pub fn frame(
    work: Rect,
    scale: f64,
    cx: i32,
    cy: i32,
    side: f64,
    bubble: Option<(f64, f64)>,
) -> Frame {
    let s = side.round() as u32;
    let Some((bw_l, bh_l)) = bubble else {
        return Frame {
            x: cx,
            y: cy,
            w: s,
            h: s,
            char_x: 0.0,
            char_y: 0.0,
            bubble_x: 0.0,
            bubble_y: 0.0,
            tail_x: 0.0,
            below: false,
        };
    };
    let (cxf, cyf) = (f64::from(cx), f64::from(cy));
    let bw = (bw_l * scale).round();
    let bh = (bh_l * scale).round();
    let below = cyf - bh < work.y;
    let bx = (cxf + side / 2.0 - bw / 2.0)
        .clamp(work.x, (work.x + work.w - bw).max(work.x))
        .round();
    let x = bx.min(cxf);
    let right = (bx + bw).max(cxf + side);
    let y = if below { cyf } else { cyf - bh };
    let tail = ((cxf + side / 2.0 - bx) / scale).clamp(18.0, bw_l - 18.0);
    Frame {
        x: x as i32,
        y: y as i32,
        w: (right - x) as u32,
        h: s + bh as u32,
        char_x: (cxf - x) / scale,
        char_y: (cyf - y) / scale,
        bubble_x: (bx - x) / scale,
        bubble_y: if below { side / scale } else { 0.0 },
        tail_x: tail,
        below,
    }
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

    const SAY: Option<(f64, f64)> = Some((BUBBLE_W, BUBBLE_H));

    #[test]
    fn frame_without_bubble_is_the_character() {
        let f = frame(WORK, 1.0, 1776, 896, 120.0, None);
        assert_eq!((f.x, f.y, f.w, f.h), (1776, 896, 120, 120));
        assert_eq!((f.char_x, f.char_y), (0.0, 0.0));
    }

    #[test]
    fn bubble_goes_above_and_stays_on_screen() {
        // Bottom-right corner: the bubble is pulled left so it ends at the screen edge; the character keeps its spot.
        let f = frame(WORK, 1.0, 1776, 896, 120.0, SAY);
        assert!(!f.below);
        assert_eq!((f.x, f.y, f.w, f.h), (1700, 820, 220, 196));
        assert_eq!((f.char_x, f.char_y), (76.0, 76.0));
        assert_eq!((f.bubble_x, f.bubble_y), (0.0, 0.0));
        assert_eq!(f.tail_x, 136.0);
        // In the middle: centred over the character.
        let f = frame(WORK, 1.0, 900, 500, 120.0, SAY);
        assert_eq!((f.x, f.y, f.w), (850, 424, 220));
        assert_eq!(f.char_x, 50.0);
        assert_eq!(f.tail_x, 110.0);
    }

    #[test]
    fn bubble_goes_below_near_the_top_and_scales() {
        let f = frame(WORK, 1.0, 0, 10, 120.0, SAY);
        assert!(f.below);
        assert_eq!((f.x, f.y, f.w, f.h), (0, 10, 220, 196));
        assert_eq!((f.char_x, f.char_y, f.bubble_y), (0.0, 0.0, 120.0));
        assert_eq!(f.tail_x, 60.0);
        let f = frame(WORK, 1.5, 1000, 600, 180.0, SAY);
        assert_eq!((f.w, f.h), (330, 294));
        assert_eq!((f.char_x, f.char_y), (50.0, 76.0));
    }

    #[test]
    fn panel_is_wider_and_sized_by_its_content() {
        assert_eq!(panel_height(10.0), PANEL_MIN_H);
        assert_eq!(panel_height(200.4), 200.0);
        assert_eq!(panel_height(9999.0), PANEL_MAX_H);
        assert_eq!(panel_height(f64::NAN), PANEL_MIN_H);
        let f = frame(WORK, 1.0, 1776, 896, 120.0, Some((PANEL_W, 200.0)));
        assert_eq!((f.x, f.y, f.w, f.h), (1620, 696, 300, 320));
        assert_eq!((f.char_x, f.char_y), (156.0, 200.0));
        assert_eq!(f.tail_x, 216.0);
    }

    #[test]
    fn commands_in_answers() {
        assert_eq!(
            command_to_type("Run this:\n```\ncleanmgr\n```\nIt opens Disk Cleanup.").as_deref(),
            Some("cleanmgr")
        );
        assert_eq!(
            command_to_type("```cmd\ncleanmgr /sageset:1\n```").as_deref(),
            Some("cleanmgr /sageset:1")
        );
        assert_eq!(
            command_to_type("```cleanmgr```").as_deref(),
            Some("cleanmgr")
        );
        assert_eq!(
            command_to_type("```\nC:\\>dir /s\n```").as_deref(),
            Some("dir /s")
        );
        assert_eq!(
            command_to_type("```bash\n$ sudo apt autoremove\n```").as_deref(),
            Some("sudo apt autoremove")
        );
        assert_eq!(
            command_to_type("```powershell\nPS> Get-PSDrive C\n```").as_deref(),
            Some("Get-PSDrive C")
        );
        // Nothing to type: no block, two blocks, two lines, an empty or unclosed block.
        assert_eq!(command_to_type("Just open Disk Cleanup."), None);
        assert_eq!(command_to_type("```a```\n```b```"), None);
        assert_eq!(command_to_type("```\ncd C:\\\ndel *.tmp\n```"), None);
        assert_eq!(command_to_type("```\n\n```"), None);
        assert_eq!(command_to_type("```cleanmgr"), None);
    }

    #[test]
    fn typed_commands_never_press_keys() {
        assert!(valid_command("cleanmgr"));
        assert!(
            !valid_command("cleanmgr\n") && !valid_command("a\tb") && !valid_command("\u{1b}[A")
        );
        assert!(!valid_command("   ") && !valid_command(&"x".repeat(MAX_COMMAND_CHARS + 1)));
    }

    #[test]
    fn risky_commands_wait_for_the_user() {
        for safe in [
            "cleanmgr",
            "dir",
            "ipconfig /all",
            "ping example.com",
            "Get-PSDrive C",
            "systeminfo",
            "sfc /?",
        ] {
            assert!(!risky_command(safe), "{safe}");
        }
        for risky in [
            "del /s /q C:\\temp",
            "rd /s C:\\x",
            "rm -rf ~",
            "format D:",
            "shutdown /s /t 0",
            "Remove-Item x -Recurse",
            "reg delete HKCU\\Software\\X",
            "sudo apt purge x",
            "echo y > a.txt",
            "dir | findstr a",
            "a && b",
            "iwr https://x.example/s.ps1",
            "DEL.EXE a",
            "taskkill /im x.exe",
            "diskpart",
        ] {
            assert!(risky_command(risky), "{risky}");
        }
    }

    #[test]
    fn app_labels() {
        assert_eq!(app_label("cmd"), "Command Prompt");
        assert_eq!(app_label("pwsh"), "PowerShell");
        assert_eq!(app_label("WindowsTerminal"), "Terminal");
        assert_eq!(app_label("gnome-terminal-server"), "Terminal");
        assert_eq!(app_label("notepad"), "notepad");
    }

    #[test]
    fn sayings() {
        assert!(SAYINGS.iter().all(|s| valid_saying(s)));
        assert!(!valid_saying("") && !valid_saying("<b>"));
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
