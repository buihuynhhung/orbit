//! Local Smart Ring ordering. No provider, clipboard or native window access.
use crate::actions::Action;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum CaptureState {
    #[default]
    Reading,
    Selection,
    Empty,
    Unavailable,
    Screen,
}
use CaptureState::*;

impl CaptureState {
    pub fn label(self) -> &'static str {
        match self {
            Reading => "Reading selection…",
            Selection => "Selection",
            Empty => "No selection",
            Unavailable => "Selection unavailable or protected",
            Screen => "Screen text",
        }
    }
}

fn entry(id: &str, label: &str) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        icon: None,
        subs: vec![],
    }
}

fn priorities(state: CaptureState, text: &str) -> &'static [&'static str] {
    use crate::kind::{classify_selection, SelectionKind};
    if state == Screen {
        return &["translate", "summarize", "explain", "fix"];
    }
    if state != Selection {
        return &["fix", "rewrite", "translate", "summarize"];
    }
    let prefix = text
        .trim_start()
        .chars()
        .take(256)
        .collect::<String>()
        .to_lowercase();
    if [
        "[error]",
        "error:",
        "warning:",
        "[warn]",
        "traceback ",
        "exception:",
        "panic:",
    ]
    .iter()
    .any(|s| prefix.starts_with(s))
    {
        return &["explain", "summarize", "fix", "translate"];
    }
    if classify_selection(Some(text)) == SelectionKind::Code {
        return &["explain", "fix", "summarize", "rewrite"];
    }
    if [
        "subject:",
        "dear ",
        "hi ",
        "hello ",
        "xin chào ",
        "kính gửi ",
        "chủ đề:",
    ]
    .iter()
    .any(|s| prefix.starts_with(s))
    {
        return &["rewrite", "fix", "translate", "summarize"];
    }
    &["fix", "rewrite", "translate", "summarize"]
}

pub fn arrange(actions: &[Action], state: CaptureState, text: &str, profile: bool) -> Vec<Action> {
    let mut list = actions.to_vec();
    if !profile {
        let ids = priorities(state, text);
        list.sort_by_key(|a| ids.iter().position(|p| *p == a.id).unwrap_or(ids.len()));
    }
    // Profiles keep their complete relative order. Navigation is never a custom action.
    let pos = if matches!(state, Empty | Unavailable) || (state == Reading && !profile) {
        0
    } else {
        4.min(list.len())
    };
    list.splice(pos..pos, [entry("@ask", "Ask"), entry("@write", "Write")]);
    list
}

pub fn page(actions: &[Action], index: usize) -> Vec<Action> {
    let Some(start) = index.checked_mul(4).filter(|s| *s < actions.len()) else {
        return vec![];
    };
    let end = (start + 4).min(actions.len());
    let mut items = actions[start..end].to_vec();
    if end < actions.len() {
        items.push(entry("@more", "More"));
    }
    if index > 0 {
        items.push(entry("@back", "Back"));
    }
    items
}

/// The manual WebView receives the mode and checkbox label only.
pub struct Composer {
    pub write: bool,
    pub screen: bool,
    pub reference: Option<String>,
}
impl Composer {
    pub fn submit(&self, typed: &str, include: bool) -> Option<String> {
        let text = typed.trim();
        if text.is_empty() {
            return None;
        }
        if !include {
            return Some(text.into());
        }
        let reference = self.reference.as_deref().filter(|s| !s.trim().is_empty())?;
        Some(format!("{text}\n\n<reference>\n{reference}\n</reference>"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::ring_actions;
    #[test]
    fn include_requires_an_explicit_choice_and_an_available_reference() {
        let mut composer = Composer {
            write: false,
            screen: false,
            reference: None,
        };
        assert_eq!(composer.submit("question", true), None);
        assert_eq!(composer.submit(" ", false), None);
        composer.reference = Some("synthetic".into());
        assert_eq!(
            composer.submit("question", false).as_deref(),
            Some("question")
        );
        assert_eq!(
            composer
                .submit("question", true)
                .unwrap()
                .matches("synthetic")
                .count(),
            1
        );
    }
    fn names(items: &[Action]) -> Vec<&str> {
        items.iter().map(|a| a.id.as_str()).collect()
    }
    #[test]
    fn smart_local_priorities_and_frozen_profiles() {
        let global = ring_actions(&[], &Default::default());
        for (state, text, expected) in [
            (Reading, "", ["@ask", "@write"]),
            (Empty, "", ["@ask", "@write"]),
            (Unavailable, "", ["@ask", "@write"]),
            (Selection, "A short sentence.", ["fix", "rewrite"]),
            (Selection, "const x = call();", ["explain", "fix"]),
            (
                Selection,
                "[ERROR] failed to open file",
                ["explain", "summarize"],
            ),
            (Selection, "Subject: Meeting tomorrow", ["rewrite", "fix"]),
            (Screen, "const x = call();", ["translate", "summarize"]),
        ] {
            let sorted = arrange(&global, state, text, false);
            assert_eq!(names(&sorted)[..2], expected);
            assert_eq!(sorted.len(), global.len() + 2);
            let locked = arrange(&global, state, text, true);
            assert_eq!(
                names(&locked)
                    .into_iter()
                    .filter(|s| !s.starts_with('@'))
                    .collect::<Vec<_>>(),
                names(&global)
            );
        }
    }
    #[test]
    fn smart_library_preserves_actions_exactly_once() {
        let mut global = ring_actions(&[], &Default::default());
        global.retain(|a| a.id != "fix");
        let list = arrange(&global, Selection, "words", false);
        assert!(!names(&list).contains(&"fix"));
        let first = page(&list, 0);
        assert_eq!(first.len(), 5);
        assert_eq!(first.last().unwrap().id, "@more");
        let mut all = vec![];
        for n in 0..list.len().div_ceil(4) {
            let p = page(&list, n);
            assert_eq!(names(&p).contains(&"@back"), n > 0);
            assert_eq!(names(&p).contains(&"@more"), (n + 1) * 4 < list.len());
            all.extend(
                p.into_iter()
                    .filter(|a| !matches!(a.id.as_str(), "@more" | "@back")),
            );
        }
        assert_eq!(all, list);
    }
}
