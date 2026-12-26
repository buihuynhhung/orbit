//! Channels the Settings page calls. Ported from `settings-window.ts` (`initSettings`).
use crate::{App, Ev, Target};
use orbit_core::actions::{default_prompt, ActionKind, BUILTIN};
use orbit_core::settings::{
    normalize_custom_url, valid_model, validate_key, validate_settings,
    validate_settings_with_current, ProviderId, Settings, PROVIDERS,
};
use serde_json::{json, Value};

const LANGUAGES: &str = include_str!("../../../ui/languages.json");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn valid_authority(host: &str) -> bool {
    !host.is_empty()
        && !host.contains(['/', '\\', '?', '#', '@'])
        && !host.chars().any(|c| c.is_whitespace() || c.is_control())
        && normalize_custom_url(&format!("http://{host}")).is_ok()
}

fn revoke_target(args: &Value) -> Result<Option<&str>, ()> {
    match args.as_array().map(Vec::as_slice) {
        Some([kind, Value::String(host)]) if kind == "one" && valid_authority(host) => {
            Ok(Some(host))
        }
        Some([kind, Value::Bool(true)]) if kind == "all" => Ok(None),
        _ => Err(()),
    }
}

pub(crate) fn destination_list(store: &crate::store::Store) -> Value {
    let Ok(hosts) = store.approved_hosts() else {
        return json!({"ok":false});
    };
    if !hosts.iter().all(|h| valid_authority(h)) {
        return json!({"ok":false});
    }
    let destinations: Vec<_> = hosts
        .iter()
        .map(|host| {
            json!({
                "host":host, "local":orbit_core::destination::is_loopback_host(host)
            })
        })
        .collect();
    json!({"ok":true, "destinations":destinations})
}

#[test]
fn pc02_revoke_ipc_never_treats_a_bad_host_as_revoke_all() {
    for args in [
        json!([]),
        json!([null]),
        json!(["one", ""]),
        json!(["all", false]),
        json!(["one", "https://secret@host"]),
        json!(["all", true, "extra"]),
    ] {
        assert!(revoke_target(&args).is_err());
    }
    assert_eq!(
        revoke_target(&json!(["one", "[::1]:321"])),
        Ok(Some("[::1]:321"))
    );
    assert_eq!(revoke_target(&json!(["all", true])), Ok(None));
}

fn profile_templates(lang: orbit_core::i18n::UiLang) -> Value {
    orbit_core::profiles::TEMPLATES
        .into_iter()
        .map(|(name, ids)| {
            json!({
                "name": orbit_core::i18n::tr(lang, name, &[]),
                "actionIds": ids
            })
        })
        .collect()
}

fn profile_apps_payload(mut names: Vec<String>) -> Value {
    names.retain(|s| {
        !s.trim().is_empty()
            && !s.contains(['/', '\\', char::REPLACEMENT_CHARACTER])
            && !s.chars().any(char::is_control)
    });
    names.sort_by_cached_key(|s| s.to_ascii_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    json!(names)
}

#[test]
fn profile_templates_preserve_order_and_do_not_replace_existing_settings() {
    use orbit_core::i18n::UiLang;
    let templates = profile_templates(UiLang::En);
    assert_eq!(
        templates,
        json!([
            {"name":"Coding","actionIds":["explain","fix","simplify","translate","examples"]},
            {"name":"Writing","actionIds":["rewrite","fix","synonyms","simplify","translate"]},
            {"name":"Messaging","actionIds":["translate","rewrite","fix","explain"]}
        ])
    );
    let fr = profile_templates(UiLang::Fr);
    let current = validate_settings_with_current(
        &json!({
            "builtinOverrides":{"fix":{"prompt":"Existing custom instructions"}},
            "customActions":[{"id":"review","label":"Review","prompt":"Existing review"}],
            "contextProfiles":{"enabled":true,"profiles":[
                {"id":"existing","name":"Coding","applications":["editor"],"actionIds":["review"]}
            ]}
        }),
        &Settings::default(),
    )
    .unwrap();
    for (i, template) in templates.as_array().unwrap().iter().enumerate() {
        assert_ne!(fr[i]["name"], template["name"]);
        assert_eq!(fr[i]["actionIds"], template["actionIds"]);
        let patch = json!({
            "contextProfiles": {"profiles": [
                current.context_profiles.profiles[0],
                {"id":"new","name":template["name"],"applications":[],"actionIds":template["actionIds"]}
            ]}
        });
        let mut next = validate_settings_with_current(&patch, &current).unwrap();
        let added = next.context_profiles.profiles.pop().unwrap();
        assert_eq!(json!(added.action_ids), template["actionIds"]);
        assert!(added.applications.is_empty());
        assert_eq!(next, current);
    }
}

#[test]
fn profile_picker_excludes_paths_and_duplicate_programs() {
    let names = [
        "editor",
        "Editor",
        "/home/example/app",
        r"C:\example\app",
        "",
        "chat",
    ];
    assert_eq!(
        profile_apps_payload(names.map(String::from).to_vec()),
        json!(["chat", "editor"])
    );
}

fn provider_id(v: &Value) -> Option<ProviderId> {
    v.as_str()
        .filter(|s| PROVIDERS.iter().any(|p| p.id == *s))
        .and_then(|s| serde_json::from_value(Value::String(s.into())).ok())
}

impl App {
    /// Moves one global shortcut. Returns an error message, or "" on success.
    pub(crate) fn bind_key(&mut self, role: &'static str, accel: &str, target: Target) -> String {
        if self
            .bound
            .get(role)
            .is_some_and(|(a, id)| a == accel && self.hk.contains_key(id))
        {
            return String::new();
        }
        let previous = self.bound.remove(role);
        if let Some((_, id)) = &previous {
            self.unregister(*id);
        }
        match self.reg(accel, target) {
            Some(id) => {
                self.bound.insert(role, (accel.to_string(), id));
                String::new()
            }
            None => {
                if let Some((prev, _)) = previous {
                    if let Some(id) = self.reg(&prev, target) {
                        self.bound.insert(role, (prev, id));
                    }
                }
                "That shortcut is unavailable (another app may use it).".into()
            }
        }
    }

    fn settings_payload(&self) -> Value {
        let cfg = self.shared.store.load_settings();
        let secrets = self.shared.store.secrets();
        let providers: Vec<Value> = PROVIDERS.iter().map(|p| json!({"id": p.id, "label": p.label, "defaultModel": p.default_model, "keyless": p.keyless})).collect();
        let has_key: serde_json::Map<String, Value> = PROVIDERS
            .iter()
            .map(|p| (p.id.to_string(), json!(!p.keyless && secrets.has(p.id))))
            .collect();
        let builtins: Vec<Value> = BUILTIN
            .iter()
            .map(|(id, label)| json!({"id": id, "label": label, "prompt": default_prompt(id)}))
            .collect();
        // The icons a custom action can show, and the one each type shows by default.
        let icons: Vec<Value> = orbit_core::icons::ACTION_ICONS
            .iter()
            .map(|(id, svg)| json!({"id": id, "svg": svg}))
            .collect();
        let type_icons = json!({
            "prompt": orbit_core::icons::default_icon(ActionKind::Prompt),
            "website": orbit_core::icons::default_icon(ActionKind::Website),
            "app": orbit_core::icons::default_icon(ActionKind::App),
            "keys": orbit_core::icons::default_icon(ActionKind::Keys),
        });
        json!({
            "actionIcons": icons,
            "typeIcons": type_icons,
            "settings": cfg,
            "providers": providers,
            "defaults": Settings::default(),
            "builtins": builtins,
            "profileTemplates": profile_templates(self.ui_lang),
            "version": VERSION,
            "platform": std::env::consts::OS,
            "portable": crate::sys::paths::portable_data().is_some(),
            "languages": serde_json::from_str::<Value>(LANGUAGES).unwrap_or(json!([])),
            "uiLanguages": orbit_core::i18n::UI_LANGS.iter().map(|(code, native)| json!({"code": code, "native": native})).collect::<Vec<_>>(),
            "historyCount": self.shared.store.history_list().len(),
            "chatHistoryCount": self
                .shared
                .store
                .chat_history_list(cfg.chat_history_retention_days)
                .map(|v| v.len())
                .unwrap_or(0),
            "chatHistoryError": self
                .shared
                .store
                .chat_history_list(cfg.chat_history_retention_days)
                .err()
                .map(|_| "Saved conversations could not be read."),
            "hasKey": has_key,
            "hasCompanionImage": self.companion_has_image(),
        })
    }

    pub(crate) fn settings_ipc(&mut self, msg: &Value) {
        let ch = msg["ch"].as_str().unwrap_or("");
        let id = msg["id"].as_u64();
        let a = &msg["a"];
        let reply = match ch {
            "settings-get" => self.settings_payload(),
            "settings-destinations" => destination_list(&self.shared.store),
            "settings-revoke" => match revoke_target(a) {
                Ok(host) => match self.shared.revoke_destination(host) {
                    Ok(cancelled) => {
                        if (cancelled && self.cs.kind == "confirm")
                            || self
                                .cs
                                .review
                                .as_ref()
                                .is_some_and(|r| host.is_none_or(|h| h == r.host))
                        {
                            self.close_popup();
                        }
                        destination_list(&self.shared.store)
                    }
                    Err(_) => json!({"ok":false}),
                },
                Err(()) => json!({"ok":false}),
            },
            "settings-profile-apps" => {
                let Some(id) = id else { return };
                let proxy = self.proxy.clone();
                self.rt.spawn(async move {
                    // A slow accessibility bus must not block Settings or queue repeated scans.
                    let task = tokio::task::spawn_blocking(|| {
                        static SCAN: std::sync::Mutex<()> = std::sync::Mutex::new(());
                        let Ok(_guard) = SCAN.try_lock() else {
                            return Vec::new();
                        };
                        crate::sys::input::profile_apps()
                    });
                    let names = tokio::time::timeout(std::time::Duration::from_secs(3), task)
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default();
                    let _ = proxy.send_event(Ev::Resolve(id, profile_apps_payload(names)));
                });
                return;
            }
            "companion-image" => self.companion_set_image(&a[0]),
            "settings-save" => {
                let current = self.shared.store.load_settings();
                match validate_settings_with_current(&a[0], &current) {
                    Err(error) => json!({"ok": false, "error": error}),
                    Ok(next) => {
                        let shared = self.shared.clone();
                        match self.save(&next, || shared.store.save_settings(&next)) {
                            Ok(()) => {
                                let _ = self.proxy.send_event(Ev::UpdateCheck(None));
                                let _ = self.proxy.send_event(Ev::RefreshUi);
                                let _ = self.proxy.send_event(Ev::CompanionSync);
                                json!({"ok": true, "contextProfiles": next.context_profiles})
                            }
                            Err(error) => json!({"ok": false, "error": error}),
                        }
                    }
                }
            }
            "settings-key-set" => match provider_id(&a[0]) {
                None => json!({"ok": false, "error": "Unknown provider."}),
                Some(p) => match validate_key(&a[1]) {
                    Err(error) => json!({"ok": false, "error": error}),
                    Ok(k) => match self.shared.store.secrets().set(&provider_name(p), &k) {
                        Ok(()) => json!({"ok": true}),
                        Err(e) => json!({"ok": false, "error": e}),
                    },
                },
            },
            "settings-key-clear" => match provider_id(&a[0]) {
                None => json!({"ok": false, "error": "Unknown provider."}),
                Some(p) => {
                    self.shared.store.secrets().clear(&provider_name(p));
                    json!({"ok": true})
                }
            },
            "settings-test" => {
                let Some(p) = provider_id(&a[0]) else {
                    return self
                        .settings_resolve(id, json!({"ok": false, "error": "Unknown provider."}));
                };
                let model = a[1].as_str().unwrap_or("").trim().to_string();
                if !model.is_empty() && !valid_model(&model) {
                    return self.settings_resolve(
                        id,
                        json!({"ok": false, "error": "Model name has invalid characters."}),
                    );
                }
                let shared = self.shared.clone();
                self.rt.spawn(async move {
                    let r = crate::pipeline::test_connection(&shared, p, &model).await;
                    let _ = shared.proxy.send_event(Ev::Resolve(id.unwrap_or(0), r));
                });
                return;
            }
            "ollama-status" => {
                let shared = self.shared.clone();
                self.rt.spawn(async move {
                    let r = crate::pipeline::ollama_status(&shared).await;
                    let _ = shared.proxy.send_event(Ev::Resolve(id.unwrap_or(0), r));
                });
                return;
            }
            "ollama-pull" => {
                if let Some(m) = a[0].as_str().filter(|m| valid_model(m)) {
                    let shared = self.shared.clone();
                    self.rt
                        .spawn(crate::pipeline::ollama_pull(shared, m.to_string()));
                }
                return;
            }
            "ollama-pull-cancel" => {
                crate::pipeline::ollama_pull_cancel(&self.shared);
                return;
            }
            "settings-models" => {
                let url = match normalize_custom_url(a[0].as_str().unwrap_or("")) {
                    Ok(u) if !u.is_empty() => u,
                    Ok(_) => {
                        return self.settings_resolve(
                            id,
                            json!({"ok": false, "error": "Enter the server address first."}),
                        )
                    }
                    Err(e) => return self.settings_resolve(id, json!({"ok": false, "error": e})),
                };
                let key = self.shared.store.key("custom");
                let shared = self.shared.clone();
                self.rt.spawn(async move {
                    let r = match orbit_providers::openai::list_models(&url, key.as_deref()).await {
                        Ok(models) => json!({"ok": true, "models": models}),
                        Err(e) => json!({"ok": false, "error": e.message}),
                    };
                    let _ = shared.proxy.send_event(Ev::Resolve(id.unwrap_or(0), r));
                });
                return;
            }
            "settings-history-list" => json!(self.shared.store.history_list()),
            "settings-history-clear" => {
                self.shared.store.history_clear();
                json!({"ok": true})
            }
            "settings-history-delete" => match a[0].as_i64() {
                None => json!({"ok": false, "error": "Invalid entry."}),
                Some(at) if self.shared.store.history_remove(at) => json!({"ok": true}),
                Some(_) => json!({"ok": false, "error": "Entry not found."}),
            },
            "settings-chat-history-clear" => match self.clear_saved_chats() {
                Ok(()) => json!({"ok": true}),
                Err(_) => {
                    json!({"ok": false, "error": "Could not clear conversation history. Try again."})
                }
            },
            // Voice, updates and the tutorial arrive in later phases; the page still gets a well-formed answer.
            "tutorial-show" => {
                let _ = self.proxy.send_event(Ev::ShowTutorial);
                return;
            }
            "settings-speak-test" => {
                let mut cur =
                    serde_json::to_value(self.shared.store.load_settings()).unwrap_or(Value::Null);
                cur["voice"] = a[0].clone();
                cur["rate"] = a[1].clone();
                match validate_settings(&cur) {
                    Err(error) => json!({"ok": false, "error": error}),
                    Ok(v) => {
                        let _ = self.proxy.send_event(Ev::SpeakTest(v.voice, v.rate));
                        json!({"ok": true})
                    }
                }
            }
            "settings-update-status" => self.update_status(),
            "settings-update-check" => {
                self.update_check(id); // the page gets its answer when the check ends
                return;
            }
            "settings-update-open" => {
                let _ = self.proxy.send_event(Ev::UpdateOpen);
                return;
            }
            _ => return,
        };
        self.settings_resolve(id, reply);
    }

    pub(crate) fn settings_resolve(&self, id: Option<u64>, value: Value) {
        if let (Some(id), Some(s)) = (id, self.settings.as_ref()) {
            s.resolve(id, &value);
        }
    }
}

fn provider_name(p: ProviderId) -> String {
    serde_json::to_value(p)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

type Bindings = std::collections::HashMap<&'static str, (String, u32)>;
// The event loop handles one save at a time. Keep old OS registrations live
// until the new file is committed, including keys that move between roles.
trait SaveRuntime {
    fn bindings(&self) -> &Bindings;
    fn active(&self, id: u32) -> bool;
    fn register(&mut self, accel: &str, target: Target) -> Option<u32>;
    fn release(&mut self, id: u32);
    fn activate(&mut self, bindings: Bindings, targets: std::collections::HashMap<u32, Target>);
    fn effects(&mut self, next: &Settings);

    fn save(
        &mut self,
        next: &Settings,
        persist: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<(), String> {
        let mut plan = vec![
            (
                "ring",
                &next.shortcut,
                Target::Ring,
                "That shortcut is unavailable (another app may use it).",
            ),
            (
                "speak",
                &next.speak_shortcut,
                Target::Speak,
                "The read-aloud shortcut is unavailable (another app may use it).",
            ),
            (
                "translate",
                &next.translate_shortcut,
                Target::Translate,
                "The translate-and-read shortcut is unavailable (another app may use it).",
            ),
        ];
        if next.voice_commands {
            plan.push((
                "voice",
                &next.voice_shortcut,
                Target::Voice,
                "The voice shortcut is unavailable (another app may use it).",
            ));
            if next.agent_control {
                plan.push((
                    "agent",
                    &next.agent_shortcut,
                    Target::Agent,
                    "The computer control shortcut is unavailable (another app may use it).",
                ));
            }
        }
        plan.push((
            "chat",
            &next.chat_shortcut,
            Target::Chat,
            "The chat shortcut is unavailable (another app may use it).",
        ));
        if next.companion {
            plan.push((
                "companion",
                &next.companion_shortcut,
                Target::Companion,
                "The companion shortcut is unavailable (another app may use it).",
            ));
        }
        let mut added = Vec::new();
        let mut bindings = Bindings::new();
        let mut targets = std::collections::HashMap::new();
        let result = (|| {
            for (role, accel, target, error) in plan {
                let id = crate::keymap::parse(accel).ok_or(error)?.id();
                if targets.insert(id, target).is_some() {
                    return Err(error.to_string());
                }
                if !self.active(id) {
                    added.push(self.register(accel, target).ok_or(error)?);
                } else if !self.bindings().values().any(|(_, old)| *old == id) {
                    // Never take a temporary popup, tutorial or navigation binding.
                    return Err(error.to_string());
                }
                bindings.insert(role, (accel.clone(), id));
            }
            persist().map_err(|e| e.to_string())
        })();
        if let Err(error) = result {
            for id in added {
                self.release(id);
            }
            return Err(error);
        }
        let retired: Vec<_> = self
            .bindings()
            .values()
            .map(|(_, id)| *id)
            .filter(|id| !targets.contains_key(id))
            .collect();
        for id in retired {
            self.release(id);
        }
        self.activate(bindings, targets);
        self.effects(next);
        Ok(())
    }
}

impl SaveRuntime for App {
    fn bindings(&self) -> &Bindings {
        &self.bound
    }
    fn active(&self, id: u32) -> bool {
        self.hk.contains_key(&id)
    }
    fn register(&mut self, accel: &str, target: Target) -> Option<u32> {
        self.reg(accel, target)
    }
    fn release(&mut self, id: u32) {
        self.unregister(id);
    }
    fn activate(&mut self, bindings: Bindings, targets: std::collections::HashMap<u32, Target>) {
        self.bound = bindings;
        self.hk.extend(targets);
    }
    fn effects(&mut self, next: &Settings) {
        if self
            .chat_ctx
            .as_ref()
            .is_some_and(|(_, c)| !next.permits_context(c))
        {
            self.chat_ctx = None;
        }
        self.apply_companion_privacy(next);
        self.shared.clear_excluded_context(next);
        if self.chat_origin.is_some() || self.chat_saves.pending.is_some() {
            self.chat_saves.settings_changed(next.chat_history);
        }
        self.chat_state.on_settings_saved(next);
        let info = self.chat_info_payload(next);
        if let Some(c) = self.chat.as_mut() {
            c.emit("chat-info", &info);
        }
        self.apply_theme(next);
        self.sync_mouse_hook(next);
        let _ = self.proxy.send_event(Ev::VoiceEnable(next.voice_commands));
        // Only an installed build may register itself to start with Windows; a dev build would point at its target folder.
        if crate::sys::autostart::is_installed_build() {
            crate::sys::autostart::set(next.auto_start);
        }
    }
}

#[cfg(test)]
mod recoverable {
    use super::*;
    #[derive(Default)]
    struct Fake {
        bound: Bindings,
        active: std::collections::HashMap<u32, Target>,
        blocked: Option<u32>,
        effects: Vec<Settings>,
    }
    fn id(key: &str) -> u32 {
        crate::keymap::parse(key).unwrap().id()
    }
    impl SaveRuntime for Fake {
        fn bindings(&self) -> &Bindings {
            &self.bound
        }
        fn active(&self, id: u32) -> bool {
            self.active.contains_key(&id)
        }
        fn register(&mut self, accel: &str, target: Target) -> Option<u32> {
            let key = id(accel);
            if Some(key) == self.blocked {
                return None;
            }
            assert!(self.active.insert(key, target).is_none());
            Some(key)
        }
        fn release(&mut self, id: u32) {
            self.active.remove(&id);
        }
        fn activate(
            &mut self,
            bindings: Bindings,
            targets: std::collections::HashMap<u32, Target>,
        ) {
            self.bound = bindings;
            self.active.extend(targets);
        }
        fn effects(&mut self, next: &Settings) {
            self.effects.push(next.clone());
        }
    }

    #[test]
    fn swap_reuses_keys_and_retires_disabled_roles_after_commit() {
        let mut rt = Fake::default();
        let mut next = Settings::default();
        rt.save(&next, || Ok(())).unwrap();
        std::mem::swap(&mut next.shortcut, &mut next.speak_shortcut);
        next.companion = false;
        next.auto_start = true;
        next.theme = orbit_core::settings::Theme::Dark;
        rt.blocked = Some(id(&next.shortcut));
        rt.save(&next, || Ok(())).unwrap();
        assert_eq!(rt.active[&id(&next.shortcut)], Target::Ring);
        assert_eq!(rt.active[&id(&next.speak_shortcut)], Target::Speak);
        assert!(!rt.active.contains_key(&id(&next.companion_shortcut)));
        assert_eq!(rt.effects.last(), Some(&next));
    }

    #[test]
    fn temporary_keys_are_never_reassigned() {
        let mut rt = Fake::default();
        rt.save(&Settings::default(), || Ok(())).unwrap();
        let next = Settings {
            shortcut: "Control+Alt+Z".into(),
            ..Settings::default()
        };
        rt.active.insert(id(&next.shortcut), Target::TutorialNext);
        let before = (rt.bound.clone(), rt.active.clone(), rt.effects.clone());
        assert!(rt.save(&next, || panic!("must not write")).is_err());
        assert_eq!((rt.bound, rt.active, rt.effects), before);
    }

    #[test]
    fn late_collision_keeps_previous_bindings() {
        let mut rt = Fake::default();
        rt.save(&Settings::default(), || Ok(())).unwrap();
        let before = (rt.bound.clone(), rt.active.clone(), rt.effects.clone());
        let next = Settings {
            shortcut: "Control+Alt+Z".into(),
            voice_commands: true,
            agent_control: true,
            companion_shortcut: "Alt+Shift+B".into(),
            ..Settings::default()
        };
        rt.blocked = Some(id(&next.companion_shortcut));
        assert!(rt
            .save(&next, || panic!("must not write"))
            .unwrap_err()
            .contains("companion"));
        assert_eq!((rt.bound, rt.active, rt.effects), before);
    }

    #[test]
    fn write_failure_keeps_bindings_theme_and_autostart() {
        let mut rt = Fake::default();
        rt.save(&Settings::default(), || Ok(())).unwrap();
        let before = (rt.bound.clone(), rt.active.clone(), rt.effects.clone());
        let next = Settings {
            shortcut: "Control+Alt+Z".into(),
            companion: false,
            auto_start: true,
            theme: orbit_core::settings::Theme::Dark,
            ..Settings::default()
        };
        assert!(rt
            .save(&next, || Err(std::io::Error::other("disk full")))
            .is_err());
        assert_eq!((rt.bound, rt.active, rt.effects), before);
    }
}
