use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    /// For a custom action, the SVG of its icon (`icons`); the menus draw built-ins by id.
    pub icon: Option<&'static str>,
    /// Sub-options shown when this action is highlighted (#133). Never nested.
    pub subs: Vec<Action>,
}

pub const BUILTIN: [(&str, &str); 8] = [
    ("translate", "Translate"),
    ("explain", "Explain"),
    ("examples", "Examples"),
    ("synonyms", "Synonyms"),
    ("rewrite", "Rewrite"),
    ("summarize", "Summarize"),
    ("fix", "Fix"),
    ("simplify", "Simplify"),
];

/// The ring holds at most this many discs: visible built-ins plus the user's own.
pub const MAX_RING_ACTIONS: usize = 12;
/// Hiding built-ins frees their slots (#149), so with all of them hidden every slot can be the user's.
pub const MAX_CUSTOM_ACTIONS: usize = MAX_RING_ACTIONS;
/// Sub-options under one action (#133), and under all of them together. They take no slot on the menu.
pub const MAX_SUB_ACTIONS: usize = 6;
pub const MAX_SUB_TOTAL: usize = 24;

/// Entries that work on the screen, not on a selection.
pub const TOOLS: [(&str, &str); 2] = [("screenshot", "Screenshot"), ("ocr", "Screen text")];

pub fn is_tool(id: &str) -> bool {
    TOOLS.iter().any(|(t, _)| *t == id)
}

pub fn is_builtin(id: &str) -> bool {
    BUILTIN.iter().any(|(b, _)| *b == id)
}

/// What a custom action does when picked. Websites, programs and shortcuts are only ever what the user typed in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    /// Sends the selection to the AI with `prompt` as the task.
    #[default]
    Prompt,
    /// Opens `prompt`, an https address, in the default browser.
    Website,
    /// Starts `prompt`, the full path of a program, with no arguments and no shell.
    App,
    /// Presses `prompt`, a shortcut such as "ctrl+shift+t" (`shortcuts::user_combo` form), in the app in front.
    Keys,
}

impl ActionKind {
    pub fn is_prompt(&self) -> bool {
        *self == ActionKind::Prompt
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CustomAction {
    pub id: String,
    pub label: String,
    /// The AI task, or for a website or program its address or path.
    pub prompt: String,
    #[serde(default, skip_serializing_if = "ActionKind::is_prompt")]
    pub kind: ActionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// An id from `icons::ACTION_ICONS`; none means the icon of its type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The action this one is a sub-option of (a built-in or a top-level custom id); none puts it on the menu itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// What the user changed about a built-in action. Only differences from the default are stored.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BuiltinOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

pub type BuiltinOverrides = BTreeMap<String, BuiltinOverride>;

/// The task each built-in action sends. `{language}` is replaced by the target language.
pub fn default_prompt(id: &str) -> Option<&'static str> {
    Some(match id {
        "translate" => "Translate the text into {language}. If it is already in {language}, translate it into English.",
        "explain" => "Explain the meaning of the text simply, in {language}. If it is a single word or phrase, give its meaning in context.",
        "examples" => "Give 3 natural example sentences using the word or phrase in the text. Add a {language} translation to each.",
        "synonyms" => "List up to 6 synonyms (and 2 antonyms if they exist) for the word or phrase in the text, with a few words of nuance each.",
        "rewrite" => "Rewrite the text to be clearer and more professional. Keep the meaning and the language of the original.",
        "fix" => "Correct the spelling, grammar and punctuation of the text. Change nothing else and keep the language of the original.",
        "simplify" => "Rewrite the text in plain, simple words and short sentences. Keep the meaning and the language of the original.",
        "summarize" => "Summarize the text in {language} in at most 3 short bullet points.",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RewriteTone {
    #[default]
    Default,
    Formal,
    Casual,
    Short,
}

fn tone_prompt(t: RewriteTone) -> Option<&'static str> {
    match t {
        RewriteTone::Default => None,
        RewriteTone::Formal => Some("Rewrite the text in a formal, polite, professional tone. Keep the meaning and the language of the original."),
        RewriteTone::Casual => Some("Rewrite the text in a relaxed, casual, friendly tone. Keep the meaning and the language of the original."),
        RewriteTone::Short => Some("Rewrite the text as briefly as possible. Keep the meaning and the language of the original."),
    }
}

/// Rewrite follows the chosen tone, unless the user edited the Rewrite prompt themselves: that wins.
pub fn with_rewrite_tone(overrides: &BuiltinOverrides, tone: RewriteTone) -> BuiltinOverrides {
    let mut out = overrides.clone();
    if let Some(p) = tone_prompt(tone) {
        if overrides
            .get("rewrite")
            .and_then(|o| o.prompt.as_ref())
            .is_none()
        {
            out.entry("rewrite".into()).or_default().prompt = Some(p.into());
        }
    }
    out
}

fn custom_action(c: &CustomAction) -> Action {
    Action {
        id: c.id.clone(),
        label: c.label.clone(),
        icon: crate::icons::svg(
            c.icon
                .as_deref()
                .unwrap_or(crate::icons::default_icon(c.kind)),
        ),
        subs: vec![],
    }
}

/// Visible built-ins (with the user's names), then top-level custom actions; each carries its sub-options.
pub fn ring_actions(custom: &[CustomAction], overrides: &BuiltinOverrides) -> Vec<Action> {
    let mut v: Vec<Action> = BUILTIN
        .iter()
        .filter(|(id, _)| overrides.get(*id).and_then(|o| o.hidden) != Some(true))
        .map(|(id, label)| Action {
            icon: None,
            subs: vec![],
            id: (*id).into(),
            label: overrides
                .get(*id)
                .and_then(|o| o.label.clone())
                .unwrap_or_else(|| (*label).into()),
        })
        .collect();
    let room = MAX_RING_ACTIONS.saturating_sub(v.len());
    v.extend(
        custom
            .iter()
            .filter(|c| c.parent.is_none())
            .take(room)
            .map(custom_action),
    );
    for a in &mut v {
        a.subs = custom
            .iter()
            .filter(|c| c.parent.as_deref() == Some(a.id.as_str()))
            .take(MAX_SUB_ACTIONS)
            .map(custom_action)
            .collect();
    }
    v
}

/// One key or wheel step through the menu: down an action's sub-options, then on to the next action (and back).
/// `subs[i]` is how many sub-options action `i` has; `at` is the highlighted action and sub-option.
pub fn step(subs: &[usize], at: (usize, Option<usize>), forward: bool) -> (usize, Option<usize>) {
    let n = subs.len();
    if n == 0 {
        return (0, None);
    }
    let (i, s) = (at.0.min(n - 1), at.1);
    if forward {
        match s {
            None if subs[i] > 0 => (i, Some(0)),
            Some(k) if k + 1 < subs[i] => (i, Some(k + 1)),
            _ => ((i + 1) % n, None),
        }
    } else {
        match s {
            Some(0) => (i, None),
            Some(k) => (i, Some(k - 1)),
            None => {
                let p = (i + n - 1) % n;
                (p, subs[p].checked_sub(1))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_has_builtins_then_custom() {
        let c = vec![CustomAction {
            id: "poem".into(),
            label: "Poem".into(),
            prompt: "x".into(),
            ..Default::default()
        }];
        let r = ring_actions(&c, &BuiltinOverrides::new());
        assert_eq!(r.len(), 9);
        assert_eq!(r[0].id, "translate");
        assert_eq!(r[8].id, "poem");
    }

    #[test]
    fn hidden_builtin_leaves_the_ring_and_rename_shows() {
        let mut o = BuiltinOverrides::new();
        o.insert(
            "fix".into(),
            BuiltinOverride {
                hidden: Some(true),
                ..Default::default()
            },
        );
        o.insert(
            "explain".into(),
            BuiltinOverride {
                label: Some("Explique".into()),
                ..Default::default()
            },
        );
        let r = ring_actions(&[], &o);
        assert!(r.iter().all(|a| a.id != "fix"));
        assert_eq!(r[1].label, "Explique");
    }

    fn sub(id: &str, parent: &str) -> CustomAction {
        CustomAction {
            id: id.into(),
            label: id.into(),
            prompt: "p".into(),
            parent: Some(parent.into()),
            ..Default::default()
        }
    }

    #[test]
    fn sub_options_sit_under_their_action_and_take_no_slot() {
        let mut c = vec![sub("fr", "translate"), sub("de", "translate")];
        c.push(CustomAction {
            id: "poem".into(),
            label: "Poem".into(),
            prompt: "x".into(),
            ..Default::default()
        });
        c.push(sub("haiku", "poem"));
        let r = ring_actions(&c, &BuiltinOverrides::new());
        assert_eq!(r.len(), 9);
        let ids = |a: &Action| a.subs.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&r[0]), ["fr", "de"]);
        assert_eq!(ids(&r[8]), ["haiku"]);
        assert!(r[1].subs.is_empty());
    }

    #[test]
    fn steps_go_through_sub_options_both_ways() {
        let subs = [0, 2, 0];
        let mut at = (0, None);
        let mut seen = vec![];
        for _ in 0..5 {
            at = step(&subs, at, true);
            seen.push(at);
        }
        assert_eq!(
            seen,
            [(1, None), (1, Some(0)), (1, Some(1)), (2, None), (0, None)]
        );
        for want in [(2, None), (1, Some(1)), (1, Some(0)), (1, None), (0, None)] {
            at = step(&subs, at, false);
            assert_eq!(at, want);
        }
        assert_eq!(step(&[], (3, Some(1)), true), (0, None));
    }

    #[test]
    fn custom_actions_are_capped() {
        let c: Vec<_> = (0..9)
            .map(|i| CustomAction {
                id: format!("a{i}"),
                label: "A".into(),
                prompt: "p".into(),
                ..Default::default()
            })
            .collect();
        assert_eq!(ring_actions(&c, &BuiltinOverrides::new()).len(), 12);
        let hide_all: BuiltinOverrides = BUILTIN
            .iter()
            .map(|(id, _)| {
                let o = BuiltinOverride {
                    hidden: Some(true),
                    ..Default::default()
                };
                ((*id).to_string(), o)
            })
            .collect();
        let ring = ring_actions(&c, &hide_all);
        assert_eq!(ring.len(), 9); // hidden built-ins free their slots for the user's own
        assert!(ring.iter().all(|a| a.id.starts_with('a')));
    }

    #[test]
    fn tone_swaps_rewrite_unless_user_edited() {
        let o = with_rewrite_tone(&BuiltinOverrides::new(), RewriteTone::Formal);
        assert!(o["rewrite"].prompt.as_ref().unwrap().contains("formal"));
        let mut mine = BuiltinOverrides::new();
        mine.insert(
            "rewrite".into(),
            BuiltinOverride {
                prompt: Some("mine".into()),
                ..Default::default()
            },
        );
        assert_eq!(
            with_rewrite_tone(&mine, RewriteTone::Short)["rewrite"]
                .prompt
                .as_deref(),
            Some("mine")
        );
        assert!(with_rewrite_tone(&BuiltinOverrides::new(), RewriteTone::Default).is_empty());
    }

    #[test]
    fn every_builtin_has_a_prompt() {
        for (id, _) in BUILTIN {
            assert!(default_prompt(id).is_some());
        }
    }
}
