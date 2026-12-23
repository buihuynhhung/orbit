//! The privacy notice shown once, on first launch. Ported from `first-run.ts`.
use crate::i18n::{tr, UiLang};

/// Title, message and detail of the dialog.
pub fn notice(lang: UiLang) -> (String, String, String) {
    let t = |s: &str| tr(lang, s, &[]);
    let body = [
        t("Check the destination before sending sensitive information.") + "\n\n",
        t("- AI actions and chat send content to the selected provider, including Ollama or a custom server. Sharing the app name and window title is optional.") + "\n",
        t("- Orbit may use Ctrl+C to read selected text. A clipboard manager may keep a copy.") + "\n",
        t("- Action history is off by default. If enabled, it is stored locally. Orbit does not save chat conversations to disk.") + "\n",
        t("- Automatic update checks are disabled. Install updates manually.") + "\n",
        t("- Your API key is stored encrypted on this PC and is only sent to the provider.") + "\n\n",
        t("Open Settings from the tray icon to add your API key."),
    ]
    .concat();
    (
        t("Welcome to Orbit"),
        t("How Orbit handles your text"),
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy8_first_run_matches_defaults() {
        assert!(!crate::settings::Settings::default().history);
        let text = notice(UiLang::En).2;
        assert!(text.contains("Action history is off by default"));
        assert!(text.contains("Automatic update checks are disabled"));
        assert!(text.contains("custom server"));
    }

    #[test]
    fn english_notice_matches_orbit() {
        let (title, message, detail) = notice(UiLang::En);
        assert_eq!(title, "Welcome to Orbit");
        assert_eq!(message, "How Orbit handles your text");
        assert!(detail.starts_with("Check the destination before sending sensitive information."));
        assert!(detail.ends_with("Open Settings from the tray icon to add your API key."));
        assert_eq!(detail.matches("\n- ").count(), 5);
    }

    #[test]
    fn privacy8_all_notice_lines_and_warnings_are_translated() {
        let english = notice(UiLang::En).2;
        for lang in [
            UiLang::Ar,
            UiLang::Fa,
            UiLang::Zh,
            UiLang::Fr,
            UiLang::De,
            UiLang::Tr,
            UiLang::Es,
        ] {
            let translated = notice(lang).2;
            for line in english.lines().filter(|s| !s.is_empty()).chain([
                "The destination changed. Check the chat header and send again.",
                "Start a new chat or switch back to the previous destination.",
            ]) {
                let value = tr(lang, line, &[]);
                assert_ne!(value, line, "{lang:?} {line}");
                assert!(!value.is_empty());
                if english.contains(line) {
                    assert!(translated.contains(&value));
                }
            }
        }
    }

    #[test]
    fn other_languages_translate_it() {
        assert_ne!(notice(UiLang::Fr).0, "Welcome to Orbit");
        assert_ne!(notice(UiLang::Fa).0, "Welcome to Orbit");
    }
}
