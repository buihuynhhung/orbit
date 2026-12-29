//! Channels the Settings page calls. Ported from `settings-window.ts` (`initSettings`).
use crate::model_catalog::{self, DownloadOutcome, ScanPurpose, States, CATALOG};
use crate::{App, Ev, Target};
use orbit_core::actions::{default_prompt, ActionKind, BUILTIN};
use orbit_core::recognition::{ModelReadiness, RecognitionChoice};
use orbit_core::settings::{
    normalize_custom_url, valid_model, validate_key, validate_settings_with_current_and_models,
    ProviderId, Settings, PROVIDERS,
};
use serde_json::{json, Value};

const LANGUAGES: &str = include_str!("../../../ui/languages.json");
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Native Settings window generation and page-local promise ID.
pub type Reply = (u64, u64);

pub fn reply_id((window, id): Reply, current: u64) -> Option<u64> {
    (window == current).then_some(id)
}

fn read_scan(started: u64, current: u64, states: States) -> Option<States> {
    (started == current).then_some(states)
}

#[test]
fn ov03_late_scan_cannot_replace_finished_installation() {
    use crate::model_store::{inspect, install};
    use std::io::Write;
    let tmp = crate::store::recoverable::Temp::new();
    let root = &tmp.0.dir;
    let model = model_catalog::Model {
        id: "synthetic",
        version: 1,
        languages: "vi",
        license: "MIT",
        files: &[model_catalog::Asset {
            name: "model.bin",
            url: "https://models.example.org/model.bin",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        }],
    };
    let scan = || vec![(model.id, inspect(root, &model))];
    // Hold back the result obtained during staging until publication completes.
    let mut before = vec![];
    install(
        root,
        &model,
        &orbit_providers::CancellationToken::new(),
        |_, file| {
            before = scan();
            file.write_all(b"abc")
        },
    )
    .unwrap();
    let after = scan();
    assert_eq!(before[0].1, ModelReadiness::Damaged);
    assert_eq!(after[0].1, ModelReadiness::Ready);
    // Settings reopened in generation 2 while generation 1's download was running.
    assert_eq!(reply_id((2, 1), 2), Some(1));
    assert_eq!(reply_id((1, 1), 2), None);
    assert_eq!(read_scan(4, 5, before), None);
    assert_eq!(read_scan(5, 5, after.clone()), Some(after));
}

fn schedule_removal(
    rt: &tokio::runtime::Handle,
    remove: impl FnOnce() -> bool + Send + 'static,
    finish: impl FnOnce(bool) + Send + 'static,
) {
    rt.spawn_blocking(move || finish(remove()));
}

#[cfg(test)]
fn settings_patch(args: &Value, current: &Settings) -> Result<Settings, String> {
    settings_patch_with_keys(args, current, |_| false)
}

fn settings_patch_with_keys(
    args: &Value,
    current: &Settings,
    has_key: impl Fn(&str) -> bool,
) -> Result<Settings, String> {
    let mut next = settings_patch_for_catalog(args, current, CATALOG)?;
    for server in &mut next.mcp.servers {
        let old = current.mcp.server(&server.id);
        if old.is_some_and(|s| s.url == server.url) {
            continue;
        }
        if has_key(&server.id) {
            return Err("Clear the saved MCP token before changing the server URL.".into());
        }
        if old.is_some() {
            server.tool_permissions.clear();
        }
    }
    Ok(next)
}

fn settings_patch_for_catalog(
    args: &Value,
    current: &Settings,
    catalog: &[model_catalog::Model],
) -> Result<Settings, String> {
    let Some([patch @ Value::Object(fields)]) = args.as_array().map(Vec::as_slice) else {
        return Err("Could not save. Try again.".into());
    };
    if fields
        .keys()
        .any(|key| key.starts_with("stt") && !matches!(key.as_str(), "sttProvider" | "sttModelId"))
    {
        return Err("Choose a valid speech recognition provider and model.".into());
    }
    let allowed = model_catalog::approved_ids(catalog);
    validate_settings_with_current_and_models(patch, current, &allowed)
}

fn select_model_settings(
    catalog: &[model_catalog::Model],
    args: &Value,
    states: &States,
    current: &Settings,
) -> Option<Settings> {
    let (cmd, model) = model_catalog::request(catalog, args)?;
    if cmd != "select" || current.stt_provider != RecognitionChoice::Local {
        return None;
    }
    let (_, status) = states.iter().find(|s| s.0 == model.id)?;
    if *status != ModelReadiness::Ready {
        return None;
    }
    settings_patch_for_catalog(
        &json!([{"sttProvider":"local","sttModelId":model.id}]),
        current,
        catalog,
    )
    .ok()
}

fn preview_playback(current: &Settings, args: &Value) -> Result<crate::speech::Playback, String> {
    let mut patch = json!({"voice": args[0], "rate": args[1]});
    if let Some(provider) = args.get(2).and_then(Value::as_str) {
        if orbit_core::settings::TtsProvider::from_key_name(provider).is_none() {
            return Err("Unknown playback engine.".into());
        }
        patch["ttsProvider"] = json!(provider);
        patch["ttsVoices"] = json!({provider: args[0]});
    } else {
        let key = current.tts_provider.key_name();
        patch["ttsVoices"] = json!({key: args[0]});
    }
    let allowed = model_catalog::approved_ids(CATALOG);
    validate_settings_with_current_and_models(&patch, current, &allowed)
        .map(|v| crate::speech::Playback::from(&v))
}

fn secret_account_name(value: &Value) -> Option<String> {
    if let Some(p) = provider_id(value) {
        return Some(provider_name(p));
    }
    match value.as_str() {
        Some(s @ ("elevenlabs" | "fishaudio" | "vieneu")) => Some(s.to_string()),
        _ => None,
    }
}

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
    use orbit_core::settings::validate_settings_with_current;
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
    /// Tray opt-in has the same shortcut reservation and rollback as a Settings save.
    pub(super) fn enable_companion_from_tray(&mut self, mut next: Settings) -> Result<(), String> {
        next.companion = true;
        let shared = self.shared.clone();
        self.save(&next, || shared.store.save_settings(&next))?;
        if let Some(settings) = self.settings.as_ref() {
            settings.eval("window.__emit('companion-enabled', true)");
        }
        Ok(())
    }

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

    fn model_entries(&self, states: &States, cfg: &Settings) -> Vec<Value> {
        model_catalog::entries(
            CATALOG,
            states,
            &cfg.stt_model_id,
            self.model_download.as_ref().map(|job| job.id),
        )
    }

    fn scan_models(&self, id: u64, purpose: ScanPurpose) {
        let root = self.shared.store.dir.clone();
        let proxy = self.proxy.clone();
        let reply = (self.settings_generation, id);
        self.rt.spawn_blocking(move || {
            let states = model_catalog::scan(&root);
            let _ = proxy.send_event(Ev::SpeechModels(reply, purpose, states));
        });
    }

    fn model_request(&mut self, id: u64, args: &Value) {
        let reject = || self.settings_resolve(Some(id), json!({"ok":false}));
        let Some((cmd, model)) = model_catalog::request(CATALOG, args) else {
            return reject();
        };
        if cmd == "cancel" {
            if let Some(job) = self
                .model_download
                .as_mut()
                .filter(|j| j.id == model.id && j.cancel_reply.is_none())
            {
                job.cancel_reply = Some((self.settings_generation, id));
                job.cancel.cancel();
            } else {
                self.settings_resolve(Some(id), json!({"ok":false}));
            }
            return;
        }
        if self.model_download.is_some()
            || self.model_removal.is_some()
            || self.shared.store.load_settings().stt_provider != RecognitionChoice::Local
        {
            return reject();
        }
        if !matches!(cmd, "download" | "retry") {
            return self.scan_models(id, ScanPurpose::Action(self.model_revision, args.clone()));
        }
        let cancel = orbit_providers::CancellationToken::new();
        self.model_download = Some(model_catalog::Download {
            id: model.id,
            cancel: cancel.clone(),
            cancel_reply: None,
        });
        let proxy = self.proxy.clone();
        let root = self.shared.store.dir.clone();
        let reply = (self.settings_generation, id);
        self.rt.spawn_blocking(move || {
            let result = model_catalog::download(&root, &model, &cancel);
            let outcome = DownloadOutcome::from_result(result, &cancel);
            let _ = proxy.send_event(Ev::SpeechModels(
                reply,
                ScanPurpose::Finished(outcome),
                model_catalog::scan(&root),
            ));
        });
    }

    pub(crate) fn models_scanned(&mut self, reply: Reply, purpose: ScanPurpose, states: States) {
        let id = reply_id(reply, self.settings_generation);
        if !matches!(purpose, ScanPurpose::Finished(_) | ScanPurpose::Removed(_))
            && (id.is_none() || self.settings.is_none())
        {
            return;
        }
        let mut cancel_reply = None;
        let mut cancelled = false;
        let ok = match purpose {
            ScanPurpose::Status(started) => {
                let payload = if self.model_download.is_some() || self.model_removal.is_some() {
                    json!({"busy":true})
                } else if let Some(fresh) = read_scan(started, self.model_revision, states) {
                    model_catalog::status_payload(&fresh)
                } else {
                    return self.scan_models(reply.1, ScanPurpose::Status(self.model_revision));
                };
                return self.settings_resolve(id, payload);
            }
            ScanPurpose::Settings(started) => {
                if let Some(waiting) = &mut self.model_removal {
                    waiting.push(reply);
                    return;
                }
                // An older worker may finish after the installing flag has cleared.
                // Keep the original promise pending until we have a fresh snapshot.
                let Some(states) = read_scan(started, self.model_revision, states) else {
                    return self.scan_models(reply.1, ScanPurpose::Settings(self.model_revision));
                };
                return self.settings_resolve(id, self.settings_payload(&states));
            }
            ScanPurpose::Finished(outcome) => {
                // Even failure or cancellation may have changed staging files.
                self.model_revision += 1;
                cancel_reply = self.model_download.take().and_then(|j| j.cancel_reply);
                cancelled = outcome == DownloadOutcome::Cancelled;
                outcome == DownloadOutcome::Installed
            }
            ScanPurpose::Removed(ok) => {
                self.model_revision += 1;
                for read in self.model_removal.take().unwrap_or_default() {
                    if let Some(read_id) = reply_id(read, self.settings_generation) {
                        self.settings_resolve(Some(read_id), self.settings_payload(&states));
                    }
                }
                ok
            }
            ScanPurpose::Action(started, _) if started != self.model_revision => {
                return self.settings_resolve(id, json!({"ok":false}));
            }
            ScanPurpose::Action(_, args) => match self.apply_model_action(reply, &args, &states) {
                Some(ok) => ok,
                None => return,
            },
        };
        let entries = self.model_entries(&states, &self.shared.store.load_settings());
        self.settings_resolve(
            id,
            json!({"ok":ok,"cancelled":cancelled,"speechModels":entries}),
        );
        if let Some(cancel) = cancel_reply {
            self.settings_resolve(
                reply_id(cancel, self.settings_generation),
                json!({"ok":cancelled,"speechModels":entries}),
            );
        }
    }

    // None means the worker owns the reply.
    fn apply_model_action(&mut self, reply: Reply, args: &Value, states: &States) -> Option<bool> {
        let Some((cmd, model)) = model_catalog::request(CATALOG, args) else {
            return Some(false);
        };
        let current = self.shared.store.load_settings();
        if self.model_download.is_some()
            || self.model_removal.is_some()
            || current.stt_provider != RecognitionChoice::Local
        {
            return Some(false);
        }
        let replacement = states
            .iter()
            .any(|&(id, status)| id != model.id && status == ModelReadiness::Ready);
        if !states.iter().any(|s| s.0 == model.id) {
            return Some(false);
        }
        if cmd == "select" {
            let Some(next) = select_model_settings(CATALOG, args, states, &current) else {
                return Some(false);
            };
            let shared = self.shared.clone();
            return Some(
                self.save(&next, || shared.store.save_settings(&next))
                    .is_ok(),
            );
        }
        if !model_catalog::can_remove(
            cmd,
            current.stt_model_id == model.id,
            replacement,
            self.voice_busy(),
        ) {
            return Some(false);
        }
        self.model_removal = Some(Vec::new());
        let root = self.shared.store.dir.clone();
        let scan_root = root.clone();
        let proxy = self.proxy.clone();
        schedule_removal(
            &self.rt,
            move || crate::model_store::remove(&root, &model).is_ok(),
            move |ok| {
                let _ = proxy.send_event(Ev::SpeechModels(
                    reply,
                    ScanPurpose::Removed(ok),
                    model_catalog::scan(&scan_root),
                ));
            },
        );
        None
    }

    fn settings_payload(&self, states: &States) -> Value {
        let cfg = self.shared.store.load_settings();
        let secrets = self.shared.store.secrets();
        let providers: Vec<Value> = PROVIDERS.iter().map(|p| json!({"id": p.id, "label": p.label, "defaultModel": p.default_model, "keyless": p.keyless})).collect();
        let mut has_key: serde_json::Map<String, Value> = PROVIDERS
            .iter()
            .map(|p| (p.id.to_string(), json!(!p.keyless && secrets.has(p.id))))
            .collect();
        for tts_acc in ["elevenlabs", "fishaudio", "vieneu"] {
            has_key.insert(tts_acc.to_string(), json!(secrets.has(tts_acc)));
        }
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
            "sttReadiness": crate::recognizer::readiness_from_states(&cfg, states),
            "speechModels": self.model_entries(states,&cfg),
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
            "mcpStatus": self.mcp_status_payload(&cfg),
        })
    }

    pub(crate) fn settings_ipc(&mut self, msg: &Value) {
        let generation = self.settings_generation;
        let ch = msg["ch"].as_str().unwrap_or("");
        let id = msg["id"].as_u64();
        let a = &msg["a"];
        let reply = match ch {
            "settings-get" if CATALOG.is_empty() => self.settings_payload(&Vec::new()),
            "settings-get" if self.model_removal.is_some() => {
                if let (Some(waiting), Some(id)) = (&mut self.model_removal, id) {
                    waiting.push((self.settings_generation, id));
                }
                return;
            }
            "settings-get" => {
                return self.scan_models(
                    id.unwrap_or_default(),
                    ScanPurpose::Settings(self.model_revision),
                )
            }
            "settings-speech-model-status" => {
                let Some(id) = id else { return };
                let busy = self.model_download.is_some() || self.model_removal.is_some();
                match model_catalog::status_reply(a, busy, CATALOG.is_empty()) {
                    Some(value) => value,
                    None => return self.scan_models(id, ScanPurpose::Status(self.model_revision)),
                }
            }
            "settings-speech-model" => {
                if let Some(id) = id {
                    self.model_request(id, a)
                }
                return;
            }
            "settings-destinations" => destination_list(&self.shared.store),
            "settings-revoke" => match revoke_target(a) {
                Ok(host) => match self.shared.revoke_destination(host) {
                    Ok(cancelled) => {
                        self.cancel_chat_tools();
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
                    let _ = proxy
                        .send_event(Ev::Resolve((generation, id), profile_apps_payload(names)));
                });
                return;
            }
            "companion-image" => self.companion_set_image(&a[0]),
            "settings-save" => {
                let current = self.shared.store.load_settings();
                match settings_patch_with_keys(a, &current, |id| self.mcp_has_key(id)) {
                    Err(error) => json!({"ok": false, "error": error}),
                    Ok(next) => {
                        let shared = self.shared.clone();
                        match self.save(&next, || shared.store.save_settings(&next)) {
                            Ok(()) => {
                                // Clear secrets for removed MCP servers so a future server reusing the same ID cannot inherit them.
                                for old_srv in &current.mcp.servers {
                                    if next.mcp.server(&old_srv.id).is_none() {
                                        if let Some(acc) =
                                            orbit_core::mcp::secret_account(&old_srv.id)
                                        {
                                            self.shared.store.secrets().clear(&acc);
                                        }
                                    }
                                }
                                let _ = self.proxy.send_event(Ev::UpdateCheck(None));
                                let _ = self.proxy.send_event(Ev::RefreshUi);
                                let _ = self.proxy.send_event(Ev::CompanionSync);
                                json!({"ok": true, "contextProfiles": next.context_profiles, "mcp": next.mcp, "mcpStatus": self.mcp_status_payload(&next)})
                            }
                            Err(error) => json!({"ok": false, "error": error}),
                        }
                    }
                }
            }
            "settings-key-set" => match secret_account_name(&a[0]) {
                None => json!({"ok": false, "error": "Unknown provider."}),
                Some(acc) => match validate_key(&a[1]) {
                    Err(error) => json!({"ok": false, "error": error}),
                    Ok(k) => match self.shared.store.secrets().set(&acc, &k) {
                        Ok(()) => {
                            self.cancel_chat_tools();
                            self.agent.key_updated(&acc);
                            json!({"ok": true})
                        }
                        Err(e) => json!({"ok": false, "error": e}),
                    },
                },
            },
            "settings-key-clear" => match secret_account_name(&a[0]) {
                None => json!({"ok": false, "error": "Unknown provider."}),
                Some(acc) => {
                    self.shared.store.secrets().clear(&acc);
                    self.cancel_chat_tools();
                    self.agent.key_updated(&acc);
                    json!({"ok": true})
                }
            },
            "settings-tts-voices" => {
                let Some(id) = id else { return };
                let Some(provider) = a[0].as_str().map(str::to_string) else {
                    return self.settings_resolve(
                        Some(id),
                        json!({"ok": false, "error": "Unknown playback engine."}),
                    );
                };
                if provider == "vieneu" {
                    let voices: Vec<Value> = orbit_providers::tts::VIENEU_VOICES
                        .iter()
                        .map(|(vid, label)| json!({"id": vid, "label": label}))
                        .collect();
                    return self.settings_resolve(
                        Some(id),
                        json!({"ok": true, "provider": "vieneu", "voices": voices}),
                    );
                }
                if !matches!(provider.as_str(), "elevenlabs" | "fishaudio") {
                    return self.settings_resolve(Some(id), json!({"ok": false, "error": "Voice refresh is not supported for this engine."}));
                }
                let key = self.shared.store.key(&provider);
                let proxy = self.proxy.clone();
                self.rt.spawn(async move {
                    let cancel = orbit_providers::CancellationToken::new();
                    let res = if provider == "elevenlabs" {
                        orbit_providers::tts::list_elevenlabs_voices(
                            orbit_providers::shared_client(),
                            orbit_providers::tts::ELEVENLABS_BASE,
                            key.as_deref(),
                            &cancel,
                        )
                        .await
                    } else {
                        orbit_providers::tts::list_fish_audio_voices(
                            orbit_providers::shared_client(),
                            orbit_providers::tts::FISH_AUDIO_BASE,
                            key.as_deref(),
                            &cancel,
                        )
                        .await
                    };
                    let payload = match res {
                        Ok(list) => {
                            let voices: Vec<Value> = list
                                .into_iter()
                                .map(|(vid, label)| json!({"id": vid, "label": label}))
                                .collect();
                            json!({"ok": true, "provider": provider, "voices": voices})
                        }
                        Err(e) => json!({"ok": false, "provider": provider, "error": e.message}),
                    };
                    let _ = proxy.send_event(Ev::Resolve((generation, id), payload));
                });
                return;
            }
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
                    let _ = shared
                        .proxy
                        .send_event(Ev::Resolve((generation, id.unwrap_or(0)), r));
                });
                return;
            }
            "ollama-status" => {
                let shared = self.shared.clone();
                self.rt.spawn(async move {
                    let r = crate::pipeline::ollama_status(&shared).await;
                    let _ = shared
                        .proxy
                        .send_event(Ev::Resolve((generation, id.unwrap_or(0)), r));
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
                    let _ = shared
                        .proxy
                        .send_event(Ev::Resolve((generation, id.unwrap_or(0)), r));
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
                match preview_playback(&self.shared.store.load_settings(), a) {
                    Err(error) => json!({"ok": false, "error": error}),
                    Ok(playback) => {
                        let _ = self.proxy.send_event(Ev::SpeakTest(playback));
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
            "mcp-status" => {
                let cfg = self.shared.store.load_settings();
                self.mcp_status_payload(&cfg)
            }
            "mcp-connect" => {
                let Some(id) = id else { return };
                let Some(server_id) = a[0].as_str() else {
                    return self.settings_resolve(
                        Some(id),
                        json!({"ok": false, "error": "Invalid MCP server ID."}),
                    );
                };
                if let Err(error) = self.mcp_connect_server(Some((generation, id)), server_id) {
                    let cfg = self.shared.store.load_settings();
                    return self.settings_resolve(
                        Some(id),
                        json!({"ok": false, "error": error, "mcpStatus": self.mcp_status_payload(&cfg)}),
                    );
                }
                return;
            }
            "mcp-disconnect" => {
                let server_id = a[0].as_str().unwrap_or("");
                self.mcp_disconnect_server(server_id);
                let cfg = self.shared.store.load_settings();
                json!({"ok": true, "mcpStatus": self.mcp_status_payload(&cfg)})
            }
            "mcp-revoke" => {
                let server_id = a[0].as_str().unwrap_or("");
                let tool_opt = a.get(1).and_then(Value::as_str);
                let mut next = self.shared.store.load_settings();
                let Some(srv) = next.mcp.servers.iter_mut().find(|s| s.id == server_id) else {
                    return self.settings_resolve(
                        id,
                        json!({"ok": false, "error": "MCP server not found."}),
                    );
                };
                match tool_opt {
                    Some(tool) => {
                        srv.tool_permissions.remove(tool);
                    }
                    None => {
                        srv.tool_permissions.clear();
                    }
                }
                let shared = self.shared.clone();
                match self.save(&next, || shared.store.save_settings(&next)) {
                    Ok(()) => {
                        json!({"ok": true, "mcp": next.mcp, "mcpStatus": self.mcp_status_payload(&next)})
                    }
                    Err(error) => json!({"ok": false, "error": error}),
                }
            }
            "mcp-key-set" => {
                let server_id = a[0].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                if cfg.mcp.server(server_id).is_none() {
                    json!({"ok": false, "error": "MCP server not found."})
                } else if let Some(acc) = orbit_core::mcp::secret_account(server_id) {
                    let old_token = self.mcp_token(server_id);
                    match validate_key(&a[1]) {
                        Err(error) => json!({"ok": false, "error": error}),
                        Ok(k) => match self.shared.store.secrets().set(&acc, &k) {
                            Ok(()) => {
                                if let Some(sess) = self.mcp.on_key_changed(server_id) {
                                    let tok = old_token;
                                    self.rt.spawn(async move {
                                        orbit_providers::mcp::McpHttpClient::new()
                                            .disconnect(&sess, tok.as_deref())
                                            .await;
                                    });
                                }
                                let cfg = self.shared.store.load_settings();
                                self.mcp_emit_state(&cfg);
                                json!({"ok": true, "mcpStatus": self.mcp_status_payload(&cfg)})
                            }
                            Err(e) => json!({"ok": false, "error": e}),
                        },
                    }
                } else {
                    json!({"ok": false, "error": "Invalid MCP server ID."})
                }
            }
            "mcp-key-clear" => {
                let server_id = a[0].as_str().unwrap_or("");
                if let Some(acc) = orbit_core::mcp::secret_account(server_id) {
                    let old_tok = self.mcp_token(server_id);
                    self.shared.store.secrets().clear(&acc);
                    if let Some(sess) = self.mcp.on_key_changed(server_id) {
                        self.rt.spawn(async move {
                            orbit_providers::mcp::McpHttpClient::new()
                                .disconnect(&sess, old_tok.as_deref())
                                .await;
                        });
                    }
                    let cfg = self.shared.store.load_settings();
                    self.mcp_emit_state(&cfg);
                    json!({"ok": true, "mcpStatus": self.mcp_status_payload(&cfg)})
                } else {
                    json!({"ok": false, "error": "Invalid MCP server ID."})
                }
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
        self.agent.settings_saved(next);
        self.vc_settings_changed(next);
        self.speech.settings_saved(next);
        if self
            .manual_speech
            .as_ref()
            .is_some_and(|pending| pending.cancelled())
        {
            self.settle_manual(String::new());
        }
        if self.voice_busy() && !self.voice.recognition_matches(next) {
            self.voice_cancel();
        }
        if self
            .chat_ctx
            .as_ref()
            .is_some_and(|(_, c)| !next.permits_context(c))
        {
            self.chat_ctx = None;
        }
        self.apply_companion_privacy(next);
        self.shared.clear_excluded_context(next);
        self.mcp_settings_saved(next);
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
    use orbit_core::settings::validate_settings_with_current;
    #[test]
    fn mcp_endpoint_change_drops_permissions() {
        let server = json!({"id":"docs","name":"Docs","url":"https://example.org/a","enabled":true,"toolPermissions":{"read":"allow"}});
        let current =
            settings_patch(&json!([{"mcp":{"servers":[server]}}]), &Settings::default()).unwrap();
        let mut changed = server;
        changed["url"] = json!("https://example.org/b");
        let patch = json!([{"mcp":{"servers":[changed]}}]);
        assert!(settings_patch_with_keys(&patch, &current, |_| true).is_err());
        let next = settings_patch(&patch, &current).unwrap();
        assert!(next.mcp.servers[0].tool_permissions.is_empty());
    }

    #[test]
    fn invalid_recognition_does_not_block_validated_voice_preview() {
        let current = orbit_core::settings::migrate_settings(
            &json!({"sttProvider":"future","ttsProvider":"system"}),
        );
        let expected = Settings {
            voice: "sample".into(),
            rate: 1.25,
            ..current.clone()
        };
        assert_eq!(
            preview_playback(&current, &json!(["sample", 1.25])).unwrap(),
            crate::speech::Playback::from(&expected)
        );
        assert_eq!(current.stt_provider, RecognitionChoice::Invalid);
        assert!(preview_playback(&current, &json!(["sample", 2.5])).is_err());
        assert!(preview_playback(&current, &json!(["bad\nvoice", 1.0])).is_err());
    }

    #[test]
    fn stale_connection_success_cannot_complete_a_reopened_windows_failed_stt_save() {
        let current = 2;
        let pending_save = 3;
        let events = [
            Ev::Resolve((1, 3), json!({"ok": true})),
            Ev::Resolve((current, 3), json!({"ok": false})),
        ];
        // The bridge consumes the first matching reply and drops duplicates.
        let first = events.into_iter().find_map(|event| match event {
            Ev::Resolve(reply, value) if reply_id(reply, current) == Some(pending_save) => {
                Some(value)
            }
            _ => None,
        });
        assert_eq!(first, Some(json!({"ok": false})));
    }

    #[test]
    fn ov03_removal_runs_off_the_calling_thread_and_reports_failure() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let caller = std::thread::current().id();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = tx.clone();
        schedule_removal(
            rt.handle(),
            move || {
                worker.send((std::thread::current().id(), true)).unwrap();
                false
            },
            move |ok| tx.send((std::thread::current().id(), ok)).unwrap(),
        );
        let timeout = std::time::Duration::from_secs(5);
        let (thread, _) = rx.recv_timeout(timeout).unwrap();
        assert_ne!(thread, caller);
        assert_eq!(rx.recv_timeout(timeout).unwrap(), (thread, false));
    }

    #[test]
    fn ov02_save_requires_one_object_and_rejects_native_only_fields() {
        let cfg = Settings::default();
        for args in [
            json!({}),
            json!([]),
            json!([null]),
            json!([[]]),
            json!([{"sttProvider":"local"}, "extra"]),
            json!([{"sttProvider":"local","sttModelPath":"weights.onnx"}]),
            json!([{"sttReadiness":"ready"}]),
        ] {
            assert!(settings_patch(&args, &cfg).is_err());
        }
        assert!(settings_patch(&json!([{"sttProvider":"local"}]), &cfg).is_ok());
    }

    #[test]
    fn ov02_failed_persistence_cannot_activate_a_new_recognition_route() {
        let mut rt = Fake::default();
        let local =
            validate_settings_with_current(&json!({"sttProvider":"local"}), &Settings::default())
                .unwrap();
        rt.save(&local, || Ok(())).unwrap();
        assert!(rt
            .save(&Settings::default(), || Err(std::io::Error::other(
                "disk full"
            )))
            .is_err());
        assert_eq!(json!(rt.effects.last().unwrap())["sttProvider"], "local");
    }

    #[test]
    fn ov03_selecting_non_default_catalog_model_updates_stt_model_id() {
        use orbit_core::recognition::DEFAULT_MODEL_ID;
        assert!(!CATALOG.is_empty());
        assert_eq!(CATALOG[0].id, DEFAULT_MODEL_ID);
        let current =
            validate_settings_with_current(&json!({"sttProvider":"local"}), &Settings::default())
                .unwrap();
        // Unapproved IDs outside the compiled catalog are still rejected.
        assert!(settings_patch(
            &json!([{"sttProvider":"local","sttModelId":"whisper-base-int8"}]),
            &current,
        )
        .is_err());

        const ASSET: model_catalog::Asset = model_catalog::Asset {
            name: "model.bin",
            url: "https://models.example.org/model.bin",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        const CATALOG_MULTI: [model_catalog::Model; 2] = [
            model_catalog::Model {
                id: DEFAULT_MODEL_ID,
                version: 1,
                files: &[ASSET],
                languages: "vi,en",
                license: "MIT",
            },
            model_catalog::Model {
                id: "whisper-base-int8",
                version: 1,
                files: &[ASSET],
                languages: "vi,en",
                license: "MIT",
            },
        ];
        let ready = vec![
            (DEFAULT_MODEL_ID, ModelReadiness::Ready),
            ("whisper-base-int8", ModelReadiness::Ready),
        ];
        let next = select_model_settings(
            &CATALOG_MULTI,
            &json!(["select", "whisper-base-int8", 1]),
            &ready,
            &current,
        )
        .unwrap();
        assert_eq!(next.stt_provider, RecognitionChoice::Local);
        assert_eq!(next.stt_model_id, "whisper-base-int8");

        // Unrelated partial saves preserve the selected non-default model ID.
        let themed =
            settings_patch_for_catalog(&json!([{"theme":"dark"}]), &next, &CATALOG_MULTI).unwrap();
        assert_eq!(themed.stt_provider, RecognitionChoice::Local);
        assert_eq!(themed.stt_model_id, "whisper-base-int8");

        // Non-ready or unapproved models cannot be selected.
        let missing = vec![
            (DEFAULT_MODEL_ID, ModelReadiness::Ready),
            ("whisper-base-int8", ModelReadiness::Missing),
        ];
        assert!(select_model_settings(
            &CATALOG_MULTI,
            &json!(["select", "whisper-base-int8", 1]),
            &missing,
            &current,
        )
        .is_none());
        assert!(select_model_settings(
            &CATALOG_MULTI,
            &json!(["select", "future", 1]),
            &ready,
            &current,
        )
        .is_none());
    }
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
    fn ring_first_registers_companion_only_on_opt_in() {
        let mut rt = Fake::default();
        let mut cfg = Settings::default();
        rt.save(&cfg, || Ok(())).unwrap();
        assert_eq!(rt.active[&id("Control+Alt+Space")], Target::Ring);
        assert_eq!(rt.active[&id(&cfg.chat_shortcut)], Target::Chat);
        assert!(!rt.active.contains_key(&id(&cfg.companion_shortcut)));
        cfg.companion = true;
        rt.save(&cfg, || Ok(())).unwrap();
        assert_eq!(rt.active[&id(&cfg.companion_shortcut)], Target::Companion);
        cfg.companion = false;
        rt.save(&cfg, || Ok(())).unwrap();
        assert!(!rt.active.contains_key(&id(&cfg.companion_shortcut)));
        assert_eq!(rt.active[&id("Control+Alt+Space")], Target::Ring);
    }

    #[test]
    fn swap_reuses_keys_and_retires_disabled_roles_after_commit() {
        let mut rt = Fake::default();
        let mut next = Settings {
            companion: true,
            ..Settings::default()
        };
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
            companion: true,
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
