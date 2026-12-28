//! Interface translations. English text is the key, so pages and code keep reading as plain English and
//! anything missing simply stays English. `{x}` marks a part that changes. Ported from `i18n.ts`; the tables
//! in `data/i18n/` are generated from it by `scripts/gen-i18n.mjs`.
use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiLang {
    En,
    Fr,
    Es,
    De,
    Ar,
    Fa,
    Tr,
    Zh,
}

pub const UI_LANGS: [(&str, &str); 8] = [
    ("en", "English"),
    ("fr", "Français"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("ar", "العربية"),
    ("fa", "فارسی"),
    ("tr", "Türkçe"),
    ("zh", "简体中文"),
];

impl UiLang {
    pub fn code(self) -> &'static str {
        match self {
            UiLang::En => "en",
            UiLang::Fr => "fr",
            UiLang::Es => "es",
            UiLang::De => "de",
            UiLang::Ar => "ar",
            UiLang::Fa => "fa",
            UiLang::Tr => "tr",
            UiLang::Zh => "zh",
        }
    }

    pub fn parse(code: &str) -> Option<UiLang> {
        Some(match code {
            "en" => UiLang::En,
            "fr" => UiLang::Fr,
            "es" => UiLang::Es,
            "de" => UiLang::De,
            "ar" => UiLang::Ar,
            "fa" => UiLang::Fa,
            "tr" => UiLang::Tr,
            "zh" => UiLang::Zh,
            _ => return None,
        })
    }

    pub fn is_rtl(self) -> bool {
        matches!(self, UiLang::Ar | UiLang::Fa)
    }
}

/// Maps a Windows locale such as "fr-FR" or "ar-SA" to a supported interface language; English otherwise.
pub fn locale_to_ui_lang(locale: &str) -> UiLang {
    let base = locale.to_lowercase();
    let base = base.split(['-', '_']).next().unwrap_or("");
    UiLang::parse(base).unwrap_or(UiLang::En)
}

pub fn resolve_ui_lang(setting: &str, locale: &str) -> UiLang {
    UiLang::parse(setting).unwrap_or_else(|| locale_to_ui_lang(locale))
}

#[derive(Deserialize)]
struct RawPattern {
    src: String,
    to: String,
    slots: Vec<String>,
}

#[derive(Deserialize)]
struct Raw {
    exact: Vec<(String, String)>,
    patterns: Vec<RawPattern>,
}

struct Pattern {
    re: Regex,
    to: String,
    slots: Vec<String>,
}

struct Table {
    exact: HashMap<String, String>,
    patterns: Vec<Pattern>,
}

/// The table as plain JSON, for the page-side translator.
/// The interface strings for a language. On Linux the strings that name Windows (Start with Windows, Windows voices...) are
/// swapped for Linux wording from `data/i18n/linux.json`; the UI files stay the same.
pub fn table_json(lang: UiLang) -> &'static str {
    table_json_for(lang, cfg!(target_os = "linux"))
}

pub fn table_json_for(lang: UiLang, linux: bool) -> &'static str {
    if !linux {
        return base_json(lang);
    }
    static LINUX: OnceLock<HashMap<UiLang, String>> = OnceLock::new();
    LINUX
        .get_or_init(|| {
            [
                UiLang::En,
                UiLang::Fr,
                UiLang::Es,
                UiLang::De,
                UiLang::Ar,
                UiLang::Fa,
                UiLang::Tr,
                UiLang::Zh,
            ]
            .into_iter()
            .map(|l| (l, with_linux_wording(base_json(l), l)))
            .collect()
        })
        .get(&lang)
        .map(String::as_str)
        .unwrap_or_else(|| base_json(lang))
}

/// Replaces (or, for English, adds) every exact entry listed for this language in `linux.json`.
fn with_linux_wording(base: &str, lang: UiLang) -> String {
    let mut v: serde_json::Value = serde_json::from_str(base).expect("i18n table");
    let linux: HashMap<String, Vec<(String, String)>> =
        serde_json::from_str(include_str!("../../../../data/i18n/linux.json")).expect("linux i18n");
    let exact = v["exact"].as_array_mut().expect("exact list");
    for (from, to) in linux.get(lang.code()).into_iter().flatten() {
        match exact.iter_mut().find(|e| e[0] == from.as_str()) {
            Some(e) => e[1] = serde_json::Value::String(to.clone()),
            None => exact.push(serde_json::json!([from, to])),
        }
    }
    v.to_string()
}

fn base_json(lang: UiLang) -> &'static str {
    match lang {
        UiLang::En => r#"{"exact":[],"patterns":[]}"#,
        UiLang::Fr => include_str!("../../../../data/i18n/fr.json"),
        UiLang::Es => include_str!("../../../../data/i18n/es.json"),
        UiLang::De => include_str!("../../../../data/i18n/de.json"),
        UiLang::Ar => include_str!("../../../../data/i18n/ar.json"),
        UiLang::Fa => include_str!("../../../../data/i18n/fa.json"),
        UiLang::Tr => include_str!("../../../../data/i18n/tr.json"),
        UiLang::Zh => include_str!("../../../../data/i18n/zh.json"),
    }
}

fn table(lang: UiLang) -> &'static Table {
    static T: OnceLock<HashMap<UiLang, Table>> = OnceLock::new();
    &T.get_or_init(|| {
        [
            UiLang::En,
            UiLang::Fr,
            UiLang::Es,
            UiLang::De,
            UiLang::Ar,
            UiLang::Fa,
            UiLang::Tr,
            UiLang::Zh,
        ]
        .into_iter()
        .map(|l| {
            let raw: Raw = serde_json::from_str(table_json(l)).expect("i18n table");
            let patterns = raw
                .patterns
                .into_iter()
                .map(|p| Pattern {
                    re: Regex::new(&format!("(?s){}", p.src)).expect("i18n pattern"),
                    to: p.to,
                    slots: p.slots,
                })
                .collect();
            (
                l,
                Table {
                    exact: raw.exact.into_iter().collect(),
                    patterns,
                },
            )
        })
        .collect()
    })[&lang]
}

/// Translates one English string. Unknown text comes back unchanged. `{x}` parts are translated too when they are known words.
pub fn tr(lang: UiLang, text: &str, vars: &[(&str, &str)]) -> String {
    let apply = |s: String| -> String {
        let mut out = s;
        for (k, v) in vars {
            out = out.replace(&format!("{{{k}}}"), v);
        }
        out
    };
    if lang == UiLang::En {
        return apply(text.to_string());
    }
    let t = table(lang);
    let trimmed = text.trim();
    if let Some(hit) = t.exact.get(trimmed) {
        return apply(text.replacen(trimmed, hit, 1));
    }
    for p in &t.patterns {
        let Some(m) = p.re.captures(trimmed) else {
            continue;
        };
        let mut out = p.to.clone();
        for (i, name) in p.slots.iter().enumerate() {
            let got = tr(lang, m.get(i + 1).map(|g| g.as_str()).unwrap_or(""), &[]);
            out = out.replace(&format!("{{{name}}}"), &got);
        }
        return apply(text.replacen(trimmed, &out, 1));
    }
    apply(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_unchanged_but_fills_variables() {
        assert_eq!(
            tr(UiLang::En, "Hello {name}", &[("name", "Ana")]),
            "Hello Ana"
        );
    }

    #[test]
    fn exact_strings_translate_and_keep_surrounding_space() {
        assert_eq!(tr(UiLang::Fr, "General", &[]), "Général");
        assert_eq!(tr(UiLang::Fr, " General ", &[]), " Général ");
        assert_eq!(tr(UiLang::De, "About", &[]), "Info");
    }

    #[test]
    fn unknown_text_stays_english() {
        assert_eq!(
            tr(UiLang::Ar, "No such string anywhere", &[]),
            "No such string anywhere"
        );
    }

    #[test]
    fn patterns_translate_with_slots() {
        // "Restart to install Orbit {version}" is one of Orbit's pattern rows.
        let fr = tr(UiLang::Fr, "Restart to install Orbit 1.2.3", &[]);
        assert_ne!(fr, "Restart to install Orbit 1.2.3");
        assert!(fr.contains("1.2.3"));
    }

    #[test]
    fn every_language_loads_with_the_same_size_tables() {
        for l in [UiLang::Fr, UiLang::Es, UiLang::De, UiLang::Ar] {
            let t = table(l);
            // The update sentence has no translation in these four; only Linux words it (linux.json).
            let linux = cfg!(target_os = "linux") as usize;
            assert_eq!(t.exact.len(), 692 + linux, "{:?}", l);
            assert_eq!(t.patterns.len(), 39, "{:?}", l);
        }
    }

    #[test]
    fn persian_table_covers_all_base_keys_and_extras() {
        let ar = table(UiLang::Ar);
        let fa = table(UiLang::Fa);
        assert_eq!(fa.exact.len(), 711);
        assert_eq!(fa.patterns.len(), 39);
        for key in ar.exact.keys() {
            assert!(fa.exact.contains_key(key), "missing base key in fa: {key}");
        }
        assert_eq!(tr(UiLang::Fa, "Translate", &[]), "ترجمه");
        assert_eq!(
            tr(UiLang::Fa, "Interface language", &[]),
            "زبان رابط کاربری"
        );
        assert_eq!(tr(UiLang::Fa, "Action menu", &[]), "منوی اقدام‌ها");
        let restart = tr(UiLang::Fa, "Restart to install Orbit 1.2.3", &[]);
        assert_ne!(restart, "Restart to install Orbit 1.2.3");
        assert!(restart.contains("1.2.3"));
    }

    #[test]
    fn turkish_covers_the_interface_and_preserves_variables() {
        let lang = UiLang::Tr;
        assert_eq!(table(lang).exact.len(), 712);
        assert_eq!(resolve_ui_lang("system", "tr-TR"), lang);
        assert_eq!(resolve_ui_lang("tr", "en-US"), lang);
        assert!(!lang.is_rtl());
        assert!(UI_LANGS.contains(&(lang.code(), "Türkçe")));
        for key in table(UiLang::Fa).exact.keys() {
            assert!(table(lang).exact.contains_key(key), "missing tr key: {key}");
        }
        assert_eq!(tr(lang, "Translate", &[]), "Çevir");
        assert_eq!(tr(lang, "2 of 4 used", &[]), "Kullanılan işlem sayısı: 2/4");
    }

    #[test]
    fn chinese_covers_the_interface_and_preserves_variables() {
        let lang = UiLang::Zh;
        assert_eq!(resolve_ui_lang("system", "zh-CN"), lang);
        assert_eq!(resolve_ui_lang("zh", "en-US"), lang);
        assert!(!lang.is_rtl());
        assert!(UI_LANGS.contains(&(lang.code(), "简体中文")));
        assert_eq!(table(lang).exact.len(), 711);
        for key in table(UiLang::Fa).exact.keys() {
            assert!(table(lang).exact.contains_key(key), "missing zh key: {key}");
        }
        assert_eq!(tr(lang, "Translate", &[]), "翻译");
        assert_eq!(tr(lang, "2 of 4 used", &[]), "已使用 2/4");
        assert_eq!(
            tr(lang, "Restart to install Orbit 1.2.3", &[]),
            "重启以安装 Orbit 1.2.3"
        );
    }

    #[test]
    fn fork_strings_are_translated_in_every_language() {
        // The companion, Share what I am working in, Show my screen and the busy-model message (FK-02 to FK-09).
        for l in [
            UiLang::Fr,
            UiLang::Es,
            UiLang::De,
            UiLang::Ar,
            UiLang::Fa,
            UiLang::Tr,
            UiLang::Zh,
        ] {
            for key in [
                "Profiles",
                "Privacy",
                "Request preview",
                "When should Orbit ask before sending?",
                "Always ask",
                "Review every text action and message before sending.",
                "Ask when needed (recommended)",
                "Ask once per new remote destination. Skip local requests.",
                "Always accept",
                "Send text and messages without asking, even to new servers.",
                "Advanced settings",
                "Send also approves this destination for future requests.",
                "Required",
                "Optional",
                "Uncheck items to omit them from this request.",
                "Original text",
                "Application",
                "Window title",
                "Previous result",
                "User",
                "Assistant",
                "Attachments",
                "Accessibility text",
                "Screen image",
                "Window image",
                "File",
                "Action",
                "Ctrl+Alt+F to inspect · Esc cancels · Send once",
                "Press Ctrl+Enter to preview an action, follow-up or message before sending.",
                "Excluded applications",
                "Block automatic window images, accessibility text, app names and titles. Selected text and explicit display sharing remain available.",
                "Blocked",
                "Capture the entire display?",
                "The picture may include excluded applications. Hide sensitive windows before continuing.",
                "This application is already excluded.",
                "Approved destinations",
                "Refresh",
                "Revoke all",
                "No approved destinations.",
                "Revoke all destination approvals?",
                "Local",
                "Remote",
                "Revoke",
                "Could not update destinations. Try again.",
                "Smart Context Profiles",
                "Start from a template",
                "Coding",
                "Writing",
                "Messaging",
                "New profile",
                "Running apps",
                "Move this app from another profile?",
                "Move up",
                "Move down",
                "Could not save. Try again.",
                "Companion",
                "Run commands without asking",
                "Show my screen",
                "Selected text",
                "Typed. Check it, then press Enter.",
                "Let the companion see the window",
                "Do not send this window",
                "Show me where",
                "Could not find it on screen.",
                "Inserted. Check it, then press Enter.",
                "Open the companion panel",
                "Resume",
                "Continue",
                "Running",
                "Paused",
                "Rechecking",
                "Review plan",
                "Confirm step",
                "Focus changed",
                "Accessibility",
                "Screen",
                "Last confirmed",
                "Computer control paused.",
                "Focus changed. Review the updated plan before continuing.",
                "MCP tools",
                "Toggle automatic MCP tools. Use @ to select a server.",
                "MCP servers",
                "MCP is on. The model receives allowed tool definitions and results. Type @ to choose a server.",
                "Choose an MCP server with @ and enter a request.",
                "The model returned an invalid tool request.",
                "Repeated tool call or tool limit reached. Check the server before retrying.",
                "Too many tool definitions. Block unused tools and try again.",
                "Review tool call",
                "Approve & run",
                "Untrusted external data",
                "Uncertain outcome",
                "Revoke permissions",
                "Ask before running",
                "Allow (always previewed)",
                "Insert into message",
            ] {
                assert_ne!(tr(l, key, &[]), key, "{l:?}: {key}");
            }
            // "Pause" is spelled identically in French and German.
            assert!(table(l).exact.contains_key("Pause"), "{l:?}: Pause");
            if !matches!(l, UiLang::Fr | UiLang::De) {
                assert_ne!(tr(l, "Pause", &[]), "Pause", "{l:?}: Pause");
            }
            let typed = tr(l, "Type into Command Prompt", &[]);
            assert!(
                typed.contains("Command Prompt") && typed != "Type into Command Prompt",
                "{l:?}"
            );
            let insert = tr(l, "Insert into Zalo", &[]);
            assert!(
                insert.contains("Zalo") && insert != "Insert into Zalo",
                "{l:?}"
            );
            let looking = tr(l, "Looking at Zalo", &[]);
            assert!(
                looking.contains("Zalo") && looking != "Looking at Zalo",
                "{l:?}"
            );
            let busy = tr(l, "The model is busy right now (503). Try again in a moment or pick another model in Settings.", &[]);
            assert!(
                busy.contains("503") && !busy.starts_with("The model"),
                "{l:?}"
            );
        }
    }

    #[test]
    fn locales_map_to_languages() {
        assert_eq!(locale_to_ui_lang("fr-FR"), UiLang::Fr);
        assert_eq!(locale_to_ui_lang("ar_SA"), UiLang::Ar);
        assert_eq!(locale_to_ui_lang("fa-IR"), UiLang::Fa);
        assert_eq!(locale_to_ui_lang("fa_AF"), UiLang::Fa);
        assert_eq!(locale_to_ui_lang("ja-JP"), UiLang::En);
        assert_eq!(locale_to_ui_lang(""), UiLang::En);
        assert_eq!(resolve_ui_lang("de", "fr-FR"), UiLang::De);
        assert_eq!(resolve_ui_lang("fa", "en-US"), UiLang::Fa);
        assert_eq!(resolve_ui_lang("system", "es-ES"), UiLang::Es);
        assert_eq!(resolve_ui_lang("system", "fa-IR"), UiLang::Fa);
    }

    #[test]
    fn arabic_and_persian_are_rtl() {
        assert!(UiLang::Ar.is_rtl());
        assert!(UiLang::Fa.is_rtl());
        assert!(!UiLang::Fr.is_rtl());
    }

    #[test]
    fn linux_wording_replaces_every_windows_string_in_every_language() {
        for l in [
            UiLang::En,
            UiLang::Fr,
            UiLang::Es,
            UiLang::De,
            UiLang::Ar,
            UiLang::Fa,
            UiLang::Tr,
            UiLang::Zh,
        ] {
            let v: serde_json::Value = serde_json::from_str(table_json_for(l, true)).unwrap();
            let shown: Vec<&str> = v["exact"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e[1].as_str().unwrap())
                .collect();
            assert!(
                !shown
                    .iter()
                    .any(|s| s.contains("Windows") || s.contains("ويندوز")),
                "{l:?}"
            );
            let start = v["exact"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e[0] == "Start with Windows")
                .unwrap();
            assert_ne!(start[1], "Start with Windows");
        }
        // Windows keeps its own wording.
        assert!(table_json_for(UiLang::Fr, false).contains("Démarrer avec Windows"));
    }
}
