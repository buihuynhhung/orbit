//! Keyboard shortcut normalization for user-configured Ring actions (`ActionKind::Keys`).
//! Pure logic only: no OS or UI dependencies.

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

const KEY_NAMES: [&str; 14] = [
    "enter",
    "tab",
    "escape",
    "backspace",
    "delete",
    "space",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];
const MODS: [&str; 4] = ["ctrl", "alt", "shift", "win"];

/// A key combo like "ctrl+t" or "enter", checked; None if it is not one the helper can press. Alt+F4 and every
/// Windows-key combo except "win" and "win+d" are refused.
pub fn normalize_combo(raw: &str) -> Option<String> {
    let whole = raw.to_lowercase();
    let whole = whole.trim();
    if whole == "win" || whole == "win+d" {
        return Some(whole.to_string());
    }
    let combo = parse_combo(raw)?;
    let (mods, key) = combo.rsplit_once('+').unwrap_or(("", &combo));
    if mods.split('+').any(|m| m == "win") || (mods.split('+').any(|m| m == "alt") && key == "f4") {
        return None;
    }
    Some(combo)
}

/// A shortcut the user typed for a "Press keys" ring action (#106), such as "Ctrl+Shift+T" or "Win+D", in the
/// helper's form ("ctrl+shift+t"). Any Windows-key shortcut and Alt+F4 are the user's call.
pub fn user_combo(raw: &str) -> Option<String> {
    parse_combo(raw)
}

fn parse_combo(raw: &str) -> Option<String> {
    static FKEY: OnceLock<Regex> = OnceLock::new();
    let fkey = FKEY.get_or_init(|| Regex::new(r"^f([1-9]|1[0-2])$").unwrap());
    let alias = |p: &str| {
        match p {
            "control" => "ctrl",
            "windows" | "super" | "meta" => "win",
            "esc" => "escape",
            "del" => "delete",
            "return" => "enter",
            "pgup" => "pageup",
            "pgdn" => "pagedown",
            p => p,
        }
        .to_string()
    };
    let parts: Vec<String> = raw
        .to_lowercase()
        .split('+')
        .map(|p| alias(p.trim()))
        .collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let key = parts.last()?.clone();
    let mods = &parts[..parts.len() - 1];
    let uniq: HashSet<&String> = mods.iter().collect();
    if uniq.len() != mods.len() || !mods.iter().all(|m| MODS.contains(&m.as_str())) {
        return None;
    }
    let single = key.chars().count() == 1
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !(KEY_NAMES.contains(&key.as_str()) || single || fkey.is_match(&key) || key == "win") {
        return None;
    }
    if key == "win" && !mods.is_empty() {
        return None;
    }
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_aliases_and_user_combos() {
        assert_eq!(
            user_combo("Control + Shift + T").as_deref(),
            Some("ctrl+shift+t")
        );
        assert_eq!(user_combo("Super+D").as_deref(), Some("win+d"));
        assert_eq!(user_combo("Alt+F4").as_deref(), Some("alt+f4"));
        assert_eq!(user_combo("Esc").as_deref(), Some("escape"));
        assert_eq!(user_combo("PgUp").as_deref(), Some("pageup"));
        assert_eq!(user_combo("ctrl+ctrl+t"), None);
        assert_eq!(user_combo("ctrl+win"), None);
        assert_eq!(user_combo("foo+t"), None);
        assert_eq!(user_combo(""), None);
    }

    #[test]
    fn normalize_combo_blocks_risky_system_shortcuts() {
        assert_eq!(normalize_combo("Ctrl+T").as_deref(), Some("ctrl+t"));
        assert_eq!(normalize_combo("win").as_deref(), Some("win"));
        assert_eq!(normalize_combo("Win+D").as_deref(), Some("win+d"));
        assert_eq!(normalize_combo("Win+R"), None);
        assert_eq!(normalize_combo("Alt+F4"), None);
    }
}
