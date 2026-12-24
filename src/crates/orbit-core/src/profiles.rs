//! Local application profiles. The caller supplies an application identifier and the
//! same top-level actions used by the global menu. No desktop lookup or execution.
use crate::actions::{is_builtin, is_tool, Action, CustomAction, MAX_RING_ACTIONS};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// English translation keys and ordered built-in IDs. Templates never own prompts or app assignments.
pub const TEMPLATES: [(&str, &[&str]); 3] = [
    (
        "Coding",
        &["explain", "fix", "simplify", "translate", "examples"],
    ),
    (
        "Writing",
        &["rewrite", "fix", "synonyms", "simplify", "translate"],
    ),
    ("Messaging", &["translate", "rewrite", "fix", "explain"]),
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ContextProfiles {
    pub enabled: bool,
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub applications: Vec<String>,
    pub action_ids: Vec<String>,
}

// Windows foreground() returns a file stem. Linux executable names may contain dots.
pub(crate) fn app_key(name: &str, windows: bool) -> String {
    let mut key = name.trim().to_ascii_lowercase();
    if windows && key.ends_with(".exe") {
        key.truncate(key.len() - 4);
    }
    key
}

impl ContextProfiles {
    pub fn matching_profile(&self, application: &str) -> Option<&Profile> {
        if !self.enabled {
            return None;
        }
        let key = app_key(application, cfg!(windows));
        if key.is_empty() {
            return None;
        }
        let mut matches = self.profiles.iter().filter(|p| {
            p.applications
                .iter()
                .any(|a| app_key(a, cfg!(windows)) == key)
        });
        let profile = matches.next()?;
        matches.next().is_none().then_some(profile)
    }

    /// None asks the caller to use its ordinary global ordering. Never retain
    /// a previous match or promote a child action to the top level.
    pub fn resolve(&self, application: Option<&str>, global: &[Action]) -> Option<Vec<Action>> {
        let profile = self.matching_profile(application?)?;
        profile.visible_actions(global)
    }

    /// Use the ID captured on open, without reading the foreground a second time.
    pub fn resolve_id(&self, id: &str, global: &[Action]) -> Option<Vec<Action>> {
        if !self.enabled {
            return None;
        }
        self.profiles
            .iter()
            .find(|p| p.id == id)?
            .visible_actions(global)
    }

    /// On disk a missing custom action may have been deleted by an older app.
    /// During a save only prune IDs that were previously top-level actions.
    pub(crate) fn validate(
        &mut self,
        custom: &[CustomAction],
        previous: Option<&[CustomAction]>,
    ) -> Result<(), String> {
        let mut ids = HashSet::new();
        let mut assigned = HashSet::new();
        let top_level = |actions: &[CustomAction], id: &str| {
            actions.iter().any(|a| a.id == id && a.parent.is_none())
        };
        for profile in &mut self.profiles {
            let id = &profile.id;
            if id.is_empty()
                || id.trim() != id
                || id.chars().any(char::is_control)
                || !ids.insert(id)
            {
                return Err("Profile IDs must be non-empty and unique.".into());
            }
            profile.name = profile.name.trim().to_owned();
            if profile.name.is_empty() || profile.name.chars().any(char::is_control) {
                return Err("Enter a valid profile name.".into());
            }
            for app in &mut profile.applications {
                *app = app.trim().to_owned();
                let key = app_key(app, cfg!(windows));
                if app.contains(['/', '\\']) {
                    return Err("Enter a program name without a path.".into());
                }
                if key.is_empty() || app.chars().any(char::is_control) || !assigned.insert(key) {
                    return Err("Each application needs a valid, unique assignment.".into());
                }
            }
            if !(1..=MAX_RING_ACTIONS).contains(&profile.action_ids.len()) {
                return Err(format!("Choose 1–{MAX_RING_ACTIONS} actions per profile."));
            }
            let mut seen = HashSet::new();
            for action in &profile.action_ids {
                if !seen.insert(action) {
                    return Err("An action can appear only once in a profile.".into());
                }
                if is_tool(action)
                    || action.trim().is_empty()
                    || (!is_builtin(action)
                        && !top_level(custom, action)
                        && previous.is_some_and(|old| !top_level(old, action)))
                {
                    return Err("Choose an existing top-level action.".into());
                }
            }
            profile
                .action_ids
                .retain(|id| is_builtin(id) || top_level(custom, id));
        }
        // Do not persist an invalid empty list or reactivate it on ID reuse.
        self.profiles
            .retain(|profile| !profile.action_ids.is_empty());
        Ok(())
    }
}

impl Profile {
    fn visible_actions(&self, global: &[Action]) -> Option<Vec<Action>> {
        let actions: Vec<_> = self
            .action_ids
            .iter()
            .filter_map(|id| global.iter().find(|a| a.id == *id))
            .cloned()
            .collect();
        (!actions.is_empty()).then_some(actions)
    }
}

#[cfg(test)]
mod tests {
    use crate::actions::{ring_actions, BUILTIN, MAX_RING_ACTIONS};
    use crate::settings::{
        action_route, migrate_settings, validate_settings_with_current as save, ProviderId,
        Settings,
    };
    use serde_json::{json, Value};

    fn profile(ids: Value) -> Value {
        json!({"id":"one","name":"Coding","applications":["Editor","ide"],"actionIds":ids})
    }

    fn settings() -> Settings {
        save(&json!({
            "customActions":[
                {"id":"review","label":"Review","prompt":"Original","provider":"openai","model":"gpt-x"},
                {"id":"child","label":"Child","prompt":"Short","parent":"review"}
            ],
            "builtinOverrides":{"fix":{"label":"Correct"}},
            "contextProfiles":{"enabled":true,"profiles":[profile(json!(["review","fix"]))]}
        }), &Settings::default()).unwrap()
    }

    #[test]
    fn linux_keeps_dotted_names_and_ambiguous_matches_are_rejected() {
        assert_eq!(super::app_key(" org.Editor.Exe ", false), "org.editor.exe");
        assert_eq!(super::app_key(" org.Editor.Exe ", true), "org.editor");
        let mut cfg = settings().context_profiles;
        let mut duplicate = cfg.profiles[0].clone();
        duplicate.id = "two".into();
        cfg.profiles.push(duplicate);
        assert!(cfg.matching_profile("editor").is_none());
    }

    #[test]
    fn profile_editor_rejects_paths_instead_of_storing_private_directories() {
        for application in ["/home/example/editor", r"C:\Users\Example\editor.exe"] {
            let mut entry = profile(json!(["fix"]));
            entry["applications"] = json!([application]);
            assert!(save(
                &json!({"contextProfiles":{"profiles":[entry]}}),
                &settings()
            )
            .is_err());
        }
    }

    #[test]
    fn executable_aliases_match_and_cannot_claim_two_profiles_on_windows() {
        let s = settings();
        let global = ring_actions(&s.custom_actions, &s.builtin_overrides);
        let mut other = profile(json!(["fix"]));
        other["id"] = json!("two");
        other["applications"] = json!([" EDITOR.ExE "]);
        let result = save(
            &json!({"contextProfiles":{"profiles":[profile(json!(["fix"])), other]}}),
            &s,
        );
        assert_eq!(result.is_err(), cfg!(windows));
        let configured = save(&json!({"contextProfiles":{"profiles":[other]}}), &s).unwrap();
        assert_eq!(
            configured
                .context_profiles
                .resolve(Some("editor"), &global)
                .is_some(),
            cfg!(windows)
        );
        assert!(configured
            .context_profiles
            .resolve(Some("editor.exe"), &global)
            .is_some());
    }

    #[test]
    fn matches_multiple_apps_and_uses_live_top_level_actions_in_profile_order() {
        let s = settings();
        let global = ring_actions(&s.custom_actions, &s.builtin_overrides);
        let mut renamed = profile(json!(["review", "fix"]));
        renamed["name"] = json!("Work");
        let changed = save(&json!({"contextProfiles":{"profiles":[renamed]}}), &s).unwrap();
        assert_eq!(changed.context_profiles.profiles[0].id, "one");
        for app in [" editor ", "IDE"] {
            let actions = changed
                .context_profiles
                .resolve(Some(app), &global)
                .unwrap();
            assert_eq!(actions, [global[8].clone(), global[6].clone()]);
            assert_eq!(actions[0].subs[0].id, "child");
            assert!(actions[0].icon.is_some());
            assert_eq!(actions[1].label, "Correct");
            assert_eq!(
                action_route(&changed, &actions[0].id),
                (ProviderId::Openai, "gpt-x".into())
            );
        }
        assert_eq!(
            global,
            ring_actions(&changed.custom_actions, &changed.builtin_overrides)
        );
        for app in [None, Some(""), Some("other"), Some("editor2")] {
            assert!(changed.context_profiles.resolve(app, &global).is_none());
        }
        let disabled = save(&json!({"contextProfiles":{"enabled":false}}), &changed).unwrap();
        assert!(disabled
            .context_profiles
            .resolve(Some("editor"), &global)
            .is_none());
        assert_eq!(
            disabled.context_profiles.profiles,
            changed.context_profiles.profiles
        );
        assert!(save(
            &json!({"contextProfiles":{"profiles":[profile(json!(["child"]))]}}),
            &s
        )
        .is_err());
    }

    #[test]
    fn opaque_fields_follow_stable_ids_across_reordering() {
        let mut disk = serde_json::to_value(settings()).unwrap();
        let group = &mut disk["contextProfiles"];
        group["future"] = json!(42);
        group["profiles"][0]["extra"] = json!("first");
        let mut second = json!({"id":"two","name":"Chat","applications":["messenger"],"actionIds":["translate"],"extra":"second"});
        group["profiles"]
            .as_array_mut()
            .unwrap()
            .push(second.clone());
        let current = migrate_settings(&disk);
        second["extra"] = json!("from page");
        let patch =
            json!({"contextProfiles":{"future":false,"profiles":[second,profile(json!(["fix"]))]}});
        let next = save(&patch, &current).unwrap();
        let saved = crate::settings::settings_for_disk(&next, &disk);
        assert_eq!(saved["contextProfiles"]["future"], 42);
        assert_eq!(saved["contextProfiles"]["profiles"][0]["extra"], "second");
        assert_eq!(saved["contextProfiles"]["profiles"][1]["extra"], "first");
        let global = ring_actions(&next.custom_actions, &next.builtin_overrides);
        let menu = |app| {
            next.context_profiles.resolve(Some(app), &global).unwrap()[0]
                .id
                .clone()
        };
        assert_eq!(menu("messenger"), "translate");
        assert_eq!(menu("ide"), "fix");
        assert_eq!(migrate_settings(&saved), next);
    }

    #[test]
    fn deleted_actions_are_pruned_on_save_and_upgrade() {
        let s = settings();
        let next = save(&json!({"customActions":[]}), &s).unwrap();
        assert_eq!(next.context_profiles.profiles[0].action_ids, ["fix"]);
        let mut disk = serde_json::to_value(&s).unwrap();
        disk["customActions"] = json!([]);
        assert_eq!(migrate_settings(&disk), next);
        let only = save(
            &json!({"contextProfiles":{"profiles":[profile(json!(["review"]))]}}),
            &s,
        )
        .unwrap();
        let global = ring_actions(&[], &s.builtin_overrides);
        assert!(only
            .context_profiles
            .resolve(Some("ide"), &global)
            .is_none());
        let removed = save(&json!({"customActions":[]}), &only).unwrap();
        assert!(removed.context_profiles.profiles.is_empty());
        assert!(removed
            .context_profiles
            .resolve(Some("ide"), &global)
            .is_none());
        assert_eq!(
            migrate_settings(&serde_json::to_value(&removed).unwrap()),
            removed
        );
    }

    #[test]
    fn limit_applies_to_top_level_ids_before_pruning() {
        let mut ids: Vec<_> = BUILTIN.iter().map(|(id, _)| *id).collect();
        let custom: Vec<_> = ["a", "b", "c", "d"]
            .iter()
            .map(|id| {
                ids.push(*id);
                json!({"id":id,"label":id,"prompt":"p"})
            })
            .collect();
        assert_eq!(ids.len(), MAX_RING_ACTIONS);
        let s = save(
            &json!({"customActions":custom,"contextProfiles":{"profiles":[profile(json!(ids))]}}),
            &Settings::default(),
        )
        .unwrap();
        ids.push("old");
        let mut disk = serde_json::to_value(&s).unwrap();
        disk["contextProfiles"]["profiles"][0]["actionIds"] = json!(ids);
        assert!(crate::settings::try_migrate_settings(&disk).is_none());
    }
}
