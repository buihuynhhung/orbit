//! Settings and key files. Orbit-RS writes to `%APPDATA%\orbit-rs`; until sign-off it reads Orbit's `%APPDATA%\orbit` as a fallback.
//! A portable copy keeps everything in `data` next to the executable and reads neither of those folders.
use crate::sys::secrets::Secrets;
use orbit_core::chat_history::{
    delete_conversation, parse_document, prune_conversations, rename_conversation, set_pinned,
    upsert_conversation, ChatHistoryDocument, SavedConversation, CHAT_HISTORY_MAX_CONVERSATIONS,
    CHAT_HISTORY_SCHEMA_VERSION,
};
use orbit_core::history::{
    delete_entry, parse_history, prune_old, push_entry, HistoryEntry, HISTORY_DAYS, MAX_ENTRIES,
};
use orbit_core::settings::{
    migrate_settings_with_models, settings_for_disk, try_migrate_settings_with_models, Settings,
};
use serde_json::Value;
use std::io::{self, Write};
use std::path::PathBuf;

pub(crate) const PINNED_LIMIT: &str = "Chat not saved. All 100 saved chats are pinned.";

pub struct Store {
    pub dir: PathBuf,
    /// Orbit's folder (read only); None in a portable copy.
    pub orbit_dir: Option<PathBuf>,
}

fn read_json(p: &std::path::Path) -> Option<Value> {
    let b = std::fs::read(p).ok()?;
    serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok()
}

impl Store {
    pub fn new() -> Store {
        let roaming = crate::sys::paths::roaming();
        let portable = crate::sys::paths::portable_data();
        let orbit_dir = portable.is_none().then(|| roaming.join("orbit"));
        let dir = std::env::var_os("ORBIT_RS_DATA")
            .map(PathBuf::from)
            .or(portable)
            .unwrap_or_else(|| roaming.join("orbit-rs"));
        Store { dir, orbit_dir }
    }

    fn settings_document(&self) -> io::Result<Option<Value>> {
        for dir in std::iter::once(&self.dir).chain(self.orbit_dir.iter()) {
            match std::fs::read(dir.join("settings.json")) {
                Ok(bytes) => {
                    let json = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
                    return Ok(Some(serde_json::from_slice(json)?));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    pub fn matches_speech_route(&self, route: &orbit_core::settings::SpeechRoute) -> bool {
        let allowed = crate::model_catalog::approved_ids(crate::model_catalog::CATALOG);
        self.matches_speech_route_with_models(route, &allowed)
    }

    pub(crate) fn matches_speech_route_with_models(
        &self,
        route: &orbit_core::settings::SpeechRoute,
        allowed_models: &[&str],
    ) -> bool {
        match self.settings_document() {
            Ok(Some(file)) => try_migrate_settings_with_models(&file, allowed_models)
                .is_some_and(|cfg| route.matches(&cfg)),
            Ok(None) => route.matches(&Settings::default()),
            Err(_) => false,
        }
    }

    pub fn load_settings(&self) -> Settings {
        let allowed = crate::model_catalog::approved_ids(crate::model_catalog::CATALOG);
        self.load_settings_with_models(&allowed)
    }

    pub(crate) fn load_settings_with_models(&self, allowed_models: &[&str]) -> Settings {
        match self.settings_document() {
            Ok(Some(file)) => migrate_settings_with_models(&file, allowed_models),
            Ok(None) => Settings::default(),
            // A read failure must not authorize cloud recognition.
            Err(_) => migrate_settings_with_models(&Value::Null, allowed_models),
        }
    }

    pub fn save_settings(&self, s: &Settings) -> io::Result<()> {
        let allowed = crate::model_catalog::approved_ids(crate::model_catalog::CATALOG);
        self.save_settings_with_models(s, &allowed)
    }

    pub(crate) fn save_settings_with_models(
        &self,
        s: &Settings,
        allowed_models: &[&str],
    ) -> io::Result<()> {
        let previous = self
            .settings_document()?
            .unwrap_or_else(|| serde_json::json!({}));
        if try_migrate_settings_with_models(&previous, allowed_models).is_none_or(|old| {
            s.stt_provider == orbit_core::recognition::RecognitionChoice::Invalid
                && old.stt_provider != s.stt_provider
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Cannot safely update the existing settings file.",
            ));
        }
        let bytes = serde_json::to_vec_pretty(&settings_for_disk(s, &previous))?;
        self.replace_json("settings", &bytes)
    }

    fn replace_json(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.replace_json_with_mode(name, bytes, false)
    }

    fn replace_json_with_mode(&self, name: &str, bytes: &[u8], private: bool) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let (stage, mut file) = self.stage_json(name)?;
        let result = (|| {
            #[cfg(unix)]
            if private {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            }
            #[cfg(not(unix))]
            let _ = private;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&stage, self.dir.join(format!("{name}.json")))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&stage);
        }
        result
    }

    // Never reuse a temporary file from another process or an interrupted save.
    fn stage_json(&self, name: &str) -> io::Result<(PathBuf, std::fs::File)> {
        for n in 0..128 {
            let path = self
                .dir
                .join(format!(".{name}.{}.{n}.tmp", std::process::id()));
            match std::fs::File::create_new(&path) {
                Ok(file) => return Ok((path, file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "No free settings staging file.",
        ))
    }

    pub fn secrets(&self) -> Secrets {
        Secrets {
            dir: self.dir.clone(),
            orbit_dir: self.orbit_dir.clone().filter(|d| d.is_dir()),
        }
    }

    /// The key for a provider: environment variables (dev only, never stored), then the stored key.
    pub fn key(&self, provider: &str) -> Option<String> {
        let env = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        env("ORBIT_API_KEY")
            .or_else(|| env(&format!("{}_API_KEY", provider.to_uppercase())))
            .or_else(|| self.secrets().get(provider))
    }

    // ---- history: opt-in, plain JSON, local only; never logged or sent anywhere ----

    fn history_file(&self) -> PathBuf {
        self.dir.join("history.json")
    }

    fn history_write(&self, list: &[HistoryEntry]) -> bool {
        std::fs::create_dir_all(&self.dir).is_ok()
            && std::fs::write(self.history_file(), serde_json::to_vec(list).unwrap()).is_ok()
    }

    /// Entries older than 7 days are deleted from disk whenever the log is touched, whether or not history is still on.
    pub fn history_list(&self) -> Vec<HistoryEntry> {
        let all = read_json(&self.history_file())
            .map(|v| parse_history(&v))
            .unwrap_or_default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        match prune_old(&all, now, HISTORY_DAYS) {
            Some(kept) => {
                self.history_write(&kept);
                kept
            }
            None => all,
        }
    }

    pub fn history_add(&self, entry: HistoryEntry) {
        let _ = self.history_write(&push_entry(&self.history_list(), entry, MAX_ENTRIES));
        // best-effort; never block the action
    }

    /// False when no entry has this timestamp or the write failed.
    pub fn history_remove(&self, at: i64) -> bool {
        match delete_entry(&self.history_list(), at) {
            Some(next) => self.history_write(&next),
            None => false,
        }
    }

    pub fn history_clear(&self) {
        let _ = std::fs::remove_file(self.history_file());
    }

    // ---- conversation history: opt-in, atomic JSON, strictly separate from action history ----

    fn chat_history_file(&self) -> PathBuf {
        self.dir.join("chat-history.json")
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn chat_history_load(&self) -> io::Result<ChatHistoryDocument> {
        let bytes = match std::fs::read(self.chat_history_file()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(ChatHistoryDocument::default())
            }
            other => other?,
        };
        let raw = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let value: Value = serde_json::from_slice(raw).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Chat history file is unreadable.",
            )
        })?;
        parse_document(&value).map_err(|msg| io::Error::new(io::ErrorKind::InvalidData, msg))
    }

    pub fn chat_history_save(&self, doc: &ChatHistoryDocument) -> io::Result<()> {
        if doc.conversations.is_empty() {
            return self.chat_history_clear();
        }
        let bytes = serde_json::to_vec(doc)?;
        self.replace_json_with_mode("chat-history", &bytes, true)
    }

    pub fn chat_history_list(&self, retention_days: u16) -> io::Result<Vec<SavedConversation>> {
        let mut doc = self.chat_history_load()?;
        if let Some(kept) = prune_conversations(&doc.conversations, Self::now_ms(), retention_days)
        {
            doc.conversations = kept;
            self.chat_history_save(&doc)?;
        }
        Ok(doc.conversations)
    }

    pub fn chat_history_get(
        &self,
        id: &str,
        retention_days: u16,
    ) -> io::Result<Option<SavedConversation>> {
        Ok(self
            .chat_history_list(retention_days)?
            .into_iter()
            .find(|c| c.id == id))
    }

    pub fn chat_history_upsert(
        &self,
        conv: SavedConversation,
        retention_days: u16,
    ) -> io::Result<SavedConversation> {
        let mut doc = self.chat_history_load()?;
        if let Some(kept) = prune_conversations(&doc.conversations, Self::now_ms(), retention_days)
        {
            doc.conversations = kept;
        }
        let target_id = conv.id.clone();
        doc.version = CHAT_HISTORY_SCHEMA_VERSION;
        doc.conversations =
            upsert_conversation(&doc.conversations, conv, CHAT_HISTORY_MAX_CONVERSATIONS);
        // At capacity with every existing chat pinned, eviction drops the new chat.
        let saved = doc
            .conversations
            .iter()
            .position(|c| c.id == target_id)
            .ok_or_else(|| {
                if doc.conversations.iter().all(|c| c.pinned) {
                    io::Error::other(PINNED_LIMIT)
                } else {
                    io::Error::other("Conversation history is full.")
                }
            })?;
        self.chat_history_save(&doc)?;
        Ok(doc.conversations.swap_remove(saved))
    }

    pub fn chat_history_rename(
        &self,
        id: &str,
        title: &str,
        retention_days: u16,
    ) -> io::Result<Vec<SavedConversation>> {
        let mut doc = self.chat_history_load()?;
        if let Some(kept) = prune_conversations(&doc.conversations, Self::now_ms(), retention_days)
        {
            doc.conversations = kept;
        }
        doc.conversations = rename_conversation(&doc.conversations, id, title)
            .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;
        self.chat_history_save(&doc)?;
        Ok(doc.conversations)
    }

    pub fn chat_history_set_pinned(
        &self,
        id: &str,
        pinned: bool,
        retention_days: u16,
    ) -> io::Result<Vec<SavedConversation>> {
        let mut doc = self.chat_history_load()?;
        if let Some(kept) = prune_conversations(&doc.conversations, Self::now_ms(), retention_days)
        {
            doc.conversations = kept;
        }
        doc.conversations = set_pinned(&doc.conversations, id, pinned)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Conversation not found."))?;
        self.chat_history_save(&doc)?;
        Ok(doc.conversations)
    }

    pub fn chat_history_delete(&self, id: &str, retention_days: u16) -> io::Result<bool> {
        let mut doc = self.chat_history_load()?;
        if let Some(kept) = prune_conversations(&doc.conversations, Self::now_ms(), retention_days)
        {
            doc.conversations = kept;
        }
        let Some(next) = delete_conversation(&doc.conversations, id) else {
            return Ok(false);
        };
        doc.conversations = next;
        self.chat_history_save(&doc)?;
        Ok(true)
    }

    pub fn chat_history_clear(&self) -> io::Result<()> {
        match std::fs::remove_file(self.chat_history_file()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    // ---- markers: first-run and tutorial. Orbit's own markers count too, so the tour does not replay after migration ----

    pub fn marker_seen(&self, name: &str) -> bool {
        self.dir.join(name).exists()
            || self
                .orbit_dir
                .as_ref()
                .is_some_and(|d| d.join(name).exists())
    }

    pub fn write_marker(&self, name: &str) {
        // If this fails the tour or notice simply shows again next launch.
        if std::fs::create_dir_all(&self.dir).is_ok() {
            let _ = std::fs::write(self.dir.join(name), "seen");
        }
    }

    // ---- hosts the user allowed text to go to (#125): a JSON array of `host[:port]` ----

    pub fn approved_hosts(&self) -> io::Result<Vec<String>> {
        let bytes = match std::fs::read(self.dir.join("approved-destinations.json")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let raw = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        Ok(serde_json::from_slice(raw)?)
    }

    pub fn destination_approved(&self, host: &str) -> bool {
        self.approved_hosts()
            .is_ok_and(|hosts| hosts.iter().any(|h| h == host))
    }

    pub fn approve_destination(&self, host: &str) {
        let Ok(mut hosts) = self.approved_hosts() else {
            return;
        };
        if hosts.iter().any(|h| h == host) {
            return;
        }
        hosts.push(host.to_string());
        // If this fails Orbit asks again next time, which is the safe side.
        let _ = self.replace_json(
            "approved-destinations",
            &serde_json::to_vec(&hosts).unwrap(),
        );
    }

    pub fn revoke_destination(&self, host: Option<&str>) -> io::Result<()> {
        let mut hosts = self.approved_hosts()?;
        match host {
            Some(host) => hosts.retain(|h| h != host),
            None => hosts.clear(),
        }
        self.replace_json("approved-destinations", &serde_json::to_vec(&hosts)?)
    }

    // ---- update reminder: {version, at} when the user last answered "Later" ----

    pub fn last_reminder(&self) -> Option<(String, i64)> {
        let v = read_json(&self.dir.join("update-reminded"))?;
        Some((v["version"].as_str()?.to_string(), v["at"].as_i64()?))
    }

    pub fn remember_later(&self, version: &str, at: i64) {
        // Worst case the dialog shows again at the next launch.
        if std::fs::create_dir_all(&self.dir).is_ok() {
            let _ = std::fs::write(
                self.dir.join("update-reminded"),
                serde_json::json!({"version": version, "at": at}).to_string(),
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod recoverable {
    use super::*;
    use serde_json::json;
    use std::fs;

    pub(crate) struct Temp(pub(crate) Store);
    impl Temp {
        pub(crate) fn new() -> Self {
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "orbit-save-{}-{}",
                std::process::id(),
                N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(Store {
                dir,
                orbit_dir: None,
            })
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.dir);
        }
    }

    #[test]
    fn ring_first_fresh_store_and_legacy_restart() {
        let Temp(ref store) = Temp::new();
        assert!(!store.load_settings().companion);
        for enabled in [true, false] {
            let file = store.dir.join("settings.json");
            fs::write(&file,json!({"companion":enabled,"companionSize":96,"shortcut":"Control+Shift+Space","futureFlag":true}).to_string()).unwrap();
            let cfg = store.load_settings();
            assert_eq!(cfg.companion, enabled);
            assert_eq!(cfg.shortcut, "Control+Shift+Space");
            let next = orbit_core::settings::validate_settings_with_current(
                &json!({"menuScale":110}),
                &cfg,
            )
            .unwrap();
            store.save_settings(&next).unwrap();
            assert_eq!(store.load_settings().companion, enabled);
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(file).unwrap()).unwrap()["futureFlag"],
                true
            );
        }
    }

    #[test]
    fn ov02_speech_restart_preserves_local_selection_and_opaque_data() {
        use orbit_core::settings::validate_settings_with_current as patch;
        let tmp = Temp::new();
        let path = tmp.0.dir.join("settings.json");
        assert_eq!(json!(tmp.0.load_settings())["sttProvider"], "gemini");
        fs::write(
            &path,
            br#"{"future":{"v":1},"provider":"ollama","ttsProvider":"system"}"#,
        )
        .unwrap();
        tmp.0.approve_destination("localhost:9001");
        use orbit_core::recognition::DEFAULT_MODEL_ID;
        let next = patch(
            &json!({"sttProvider":"local","sttModelId":DEFAULT_MODEL_ID}),
            &tmp.0.load_settings(),
        )
        .unwrap();
        tmp.0.save_settings(&next).unwrap();
        let restart = Store {
            dir: tmp.0.dir.clone(),
            orbit_dir: None,
        };
        let later = patch(&json!({"rate":1.5}), &restart.load_settings()).unwrap();
        restart.save_settings(&later).unwrap();
        assert!(restart.destination_approved("localhost:9001"));
        let saved = read_json(&path).unwrap();
        assert_eq!(saved["future"]["v"], 1);
        assert_eq!(saved["sttProvider"], "local");
        assert_eq!(saved["sttModelId"], DEFAULT_MODEL_ID);
        assert_eq!(restart.load_settings(), later);
        for bad in [
            "{",
            "null",
            r#"{"provider":"unknown","sttProvider":"local"}"#,
        ] {
            fs::write(&path, bad).unwrap();
            assert_eq!(json!(restart.load_settings())["sttProvider"], "invalid");
            assert!(restart.save_settings(&later).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        fs::write(
            &path,
            br#"{"sttProvider":"future","language":"French","extra":5}"#,
        )
        .unwrap();
        let invalid = restart.load_settings();
        assert_eq!(json!(invalid)["sttProvider"], "invalid");
        let changed = patch(&json!({"rate":1.25}), &invalid).unwrap();
        restart.save_settings(&changed).unwrap();
        assert_eq!(restart.load_settings(), changed);
        let fixed = patch(&json!({"sttProvider":"local"}), &invalid).unwrap();
        restart.save_settings(&fixed).unwrap();
        assert_eq!(restart.load_settings().language, "French");
        assert_eq!(read_json(&path).unwrap()["extra"], 5);
    }

    #[test]
    fn ov06_voice_history_and_temporary_chat_keep_audio_and_unsent_transcripts_off_disk() {
        let tmp = Temp::new();
        let store = &tmp.0;
        let settings_path = store.dir.join("settings.json");
        let history_path = store.dir.join("history.json");
        let chat_history_path = store.dir.join("chat-history.json");

        // Saving voice/playback preferences never creates action or chat history files.
        let cfg = orbit_core::settings::validate_settings_with_current(
            &json!({
                "sttProvider": "local",
                "ttsProvider": "vieneu",
                "ttsVoices": {"vieneu": "binh", "elevenlabs": "el-1", "fishaudio": "fa-1"},
                "history": true,
                "chatHistory": true
            }),
            &store.load_settings(),
        )
        .unwrap();
        store.save_settings(&cfg).unwrap();
        assert!(!history_path.exists());
        assert!(!chat_history_path.exists());

        // Temporary Chat never writes to chat-history.json even when global chatHistory is enabled.
        let mut saves = crate::chat_saves::ChatSaves::fresh(true);
        let state = orbit_core::chat_route::ConversationState::default();
        saves.begin(1, &cfg, &state, false);
        let question = orbit_core::chat::ChatMessage {
            role: orbit_core::chat::Role::User,
            content: "unsent temporary transcript".into(),
            attachments: None,
        };
        assert!(saves.complete(1, question, "synthetic reply").is_none());
        assert!(!chat_history_path.exists());
        assert!(!history_path.exists());

        // Each cloud playback provider maps to a distinct credential account; system has none.
        use orbit_core::settings::TtsProvider;
        assert_eq!(TtsProvider::System.secret_account(), None);
        assert_eq!(TtsProvider::Openai.secret_account(), Some("openai"));
        assert_eq!(TtsProvider::Gemini.secret_account(), Some("gemini"));
        assert_eq!(TtsProvider::Elevenlabs.secret_account(), Some("elevenlabs"));
        assert_eq!(TtsProvider::Fishaudio.secret_account(), Some("fishaudio"));
        assert_eq!(TtsProvider::Vieneu.secret_account(), Some("vieneu"));

        // Windows DPAPI storage is isolated inside `tmp.0.dir`. On Linux, Secrets uses the host
        // D-Bus Secret Service, which is neither isolated to `tmp.0.dir` nor running on headless CI.
        #[cfg(windows)]
        {
            let secrets = store.secrets();
            secrets.set("elevenlabs", "synthetic-el-secret").unwrap();
            secrets.set("fishaudio", "synthetic-fa-secret").unwrap();
            secrets.set("vieneu", "synthetic-vn-secret").unwrap();
            assert!(secrets.has("elevenlabs") && secrets.has("fishaudio") && secrets.has("vieneu"));
            let disk_settings = fs::read_to_string(&settings_path).unwrap();
            for secret in [
                "synthetic-el-secret",
                "synthetic-fa-secret",
                "synthetic-vn-secret",
            ] {
                assert!(!disk_settings.contains(secret));
            }
            secrets.clear("fishaudio");
            assert!(secrets.has("elevenlabs"));
            assert!(!secrets.has("fishaudio"));
            assert!(secrets.has("vieneu"));
            secrets.clear("elevenlabs");
            secrets.clear("vieneu");
        }
        let _ = settings_path;
    }

    #[test]
    fn ov03_store_round_trips_non_default_approved_model_id() {
        use orbit_core::recognition::DEFAULT_MODEL_ID;
        use orbit_core::settings::validate_settings_with_current_and_models as patch;
        let tmp = Temp::new();
        let allowed = [DEFAULT_MODEL_ID, "whisper-base-int8"];
        let selected = patch(
            &json!({"sttProvider":"local","sttModelId":"whisper-base-int8"}),
            &tmp.0.load_settings_with_models(&allowed),
            &allowed,
        )
        .unwrap();
        tmp.0
            .save_settings_with_models(&selected, &allowed)
            .unwrap();
        let restart = Store {
            dir: tmp.0.dir.clone(),
            orbit_dir: None,
        };
        let loaded = restart.load_settings_with_models(&allowed);
        assert_eq!(loaded.stt_model_id, "whisper-base-int8");
        assert_eq!(loaded, selected);
        // If the catalog no longer approves that model ID, loading fails closed.
        assert_eq!(
            json!(restart.load_settings_with_models(&[]))["sttProvider"],
            "invalid"
        );
    }

    #[test]
    fn ov02_invalid_stt_allows_privacy_opt_out_without_repair() {
        use orbit_core::recognition::DEFAULT_MODEL_ID;
        use orbit_core::settings::validate_settings_with_current as patch;
        let tmp = Temp::new();
        let path = tmp.0.dir.join("settings.json");
        for mut raw in [
            json!({"sttProvider":"future"}),
            json!({"sttModelId":DEFAULT_MODEL_ID}),
            json!({"sttProvider":"gemini","sttModelId":null}),
        ] {
            raw["history"] = json!(true);
            raw["chatHistory"] = json!(true);
            fs::write(&path, raw.to_string()).unwrap();
            let current = tmp.0.load_settings();
            assert!(patch(&json!({"sttProvider":"invalid"}), &current).is_err());
            assert!(patch(&json!({"sttModelId":DEFAULT_MODEL_ID}), &current).is_err());
            let next = patch(&json!({"history":false,"chatHistory":false}), &current).unwrap();
            tmp.0.save_settings(&next).unwrap();
            let saved = read_json(&path).unwrap();
            for k in ["sttProvider", "sttModelId"] {
                assert_eq!(saved.get(k), raw.get(k));
            }
            let restarted = tmp.0.load_settings();
            assert!(!restarted.history && !restarted.chat_history);
            assert_eq!(json!(restarted)["sttProvider"], "invalid");
            let fixed = patch(&json!({"sttProvider":"gemini"}), &restarted).unwrap();
            tmp.0.save_settings(&fixed).unwrap();
            assert!(tmp.0.save_settings(&restarted).is_err());
            assert_eq!(tmp.0.load_settings(), fixed);
        }
    }

    #[test]
    fn pc06_upgrade_restart_and_fail_closed_on_invalid_privacy_settings() {
        use orbit_core::privacy::PreviewMode;
        let tmp = Temp::new();
        let store = &tmp.0;
        let path = store.dir.join("settings.json");
        let old = json!({"provider":"ollama","shareContext":false,"companionSeeWindow":false,
            "contextProfiles":{"enabled":true,"profiles":[{"id":"editor","name":"Code","applications":["editor"],"actionIds":["fix"]}]}});
        fs::write(&path, old.to_string()).unwrap();
        store.approve_destination("localhost:9001");
        let mut cfg = store.load_settings();
        assert_eq!(cfg.request_preview, PreviewMode::Standard);
        assert!(cfg.excluded_apps.is_empty());
        assert!(cfg.context_profiles.matching_profile("editor").is_some());
        cfg.request_preview = PreviewMode::Always;
        cfg.excluded_apps = vec!["editor".into()];
        store.save_settings(&cfg).unwrap();
        let saved = fs::read(&path).unwrap();
        let restart = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        };
        assert_eq!(restart.load_settings(), cfg);
        for invalid in [
            "{",
            r#"{"requestPreview":"invalid","shareContext":true}"#,
            r#"{"excludedApps":[null],"companionSeeWindow":true}"#,
        ] {
            fs::write(&path, invalid).unwrap();
            let fallback = restart.load_settings();
            assert!(!fallback.share_context && !fallback.companion_see_window);
            assert!(restart.save_settings(&fallback).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
            assert!(restart.destination_approved("localhost:9001"));
            assert!(!restart.destination_approved("localhost:9002"));
        }
        fs::write(&path, saved).unwrap();
        assert_eq!(restart.load_settings(), cfg);
    }

    #[test]
    fn pc03_exclusions_survive_restart_independently_of_profiles() {
        use orbit_core::settings::validate_settings_with_current as patch;
        let tmp = Temp::new();
        let store = &tmp.0;
        let mut cfg = store.load_settings();
        assert!(cfg.excluded_apps.is_empty());
        for enabled in [false, true] {
            let profiles = json!({"enabled":enabled,"profiles":[
                {"id":"one","name":"Work","applications":["editor"],"actionIds":["fix"]}]});
            cfg = patch(
                &json!({"contextProfiles":profiles,"shareContext":true}),
                &cfg,
            )
            .unwrap();
            let next = patch(&json!({"excludedApps":[" Editor ","chat.app"]}), &cfg).unwrap();
            store
                .save_settings(&patch(&json!({"history":true}), &next).unwrap())
                .unwrap();
            let restored = Store {
                dir: store.dir.clone(),
                orbit_dir: None,
            }
            .load_settings();
            assert_eq!(restored.context_profiles, cfg.context_profiles);
            assert_eq!(
                restored
                    .context_profiles
                    .matching_profile("editor")
                    .is_some(),
                enabled
            );
            assert!(restored.excludes("EDITOR"));
            assert_eq!(restored.excludes("editor.exe"), cfg!(windows));
            assert!(restored.excludes("chat.app"));
            assert!(!restored.excludes("chat"));
            for invalid in [
                json!(null),
                json!([" "]),
                json!(["editor", "EDITOR"]),
                json!(["a/b"]),
                json!(["a\\b"]),
                json!([3]),
            ] {
                assert!(patch(&json!({"excludedApps":invalid}), &restored).is_err());
            }
            cfg = patch(&json!({"excludedApps":[]}), &restored).unwrap();
            store.save_settings(&cfg).unwrap();
            assert!(!store.load_settings().excludes("editor"));
        }
    }

    #[test]
    fn pc02_upgrade_revoke_restart_and_preserve_unrelated_files() {
        use orbit_core::privacy::PreviewMode;
        let tmp = Temp::new();
        let store = &tmp.0;
        let old = json!({"shareContext":true,"companionSeeWindow":true,"provider":"ollama",
            "contextProfiles":{"enabled":true,"profiles":[{"id":"a","name":"Editor","applications":["edit"],"actionIds":["fix"]}]}});
        fs::write(store.dir.join("settings.json"), old.to_string()).unwrap();
        fs::write(
            store.dir.join("approved-destinations.json"),
            br#"["localhost:80","example.invalid","localhost:81"]"#,
        )
        .unwrap();
        for name in ["history.json", "keys.json"] {
            fs::write(store.dir.join(name), b"fixture").unwrap();
        }
        let initial = store.load_settings();
        assert_eq!(initial.request_preview, PreviewMode::Standard);
        assert!(
            initial.context_profiles.enabled
                && initial.share_context
                && initial.companion_see_window
        );
        let next = orbit_core::settings::validate_settings_with_current(
            &json!({"requestPreview":"remote"}),
            &initial,
        )
        .unwrap();
        store.save_settings(&next).unwrap();
        assert_eq!(store.approved_hosts().unwrap().len(), 3);
        assert_eq!(
            crate::settings_ipc::destination_list(store),
            json!({
                "ok":true,"destinations":[
                    {"host":"localhost:80","local":true},
                    {"host":"example.invalid","local":false},
                    {"host":"localhost:81","local":true}
                ]
            })
        );
        store.revoke_destination(Some("localhost:80")).unwrap();
        let restarted = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        };
        assert_eq!(restarted.load_settings(), next);
        assert_eq!(next.request_preview, PreviewMode::Always);
        assert_eq!(next.context_profiles, initial.context_profiles);
        assert!(!restarted.destination_approved("localhost:80"));
        assert!(restarted.destination_approved("localhost:81"));
        assert!(restarted.destination_approved("example.invalid"));
        restarted.revoke_destination(None).unwrap();
        assert!(store.approved_hosts().unwrap().is_empty());
        assert_eq!(store.load_settings(), next);
        for name in ["history.json", "keys.json"] {
            assert_eq!(fs::read(store.dir.join(name)).unwrap(), b"fixture");
        }
    }

    #[cfg(windows)]
    #[test]
    fn pc02_denied_revocation_keeps_approvals_until_retry() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = Temp::new();
        tmp.0.approve_destination("one.invalid");
        let path = tmp.0.dir.join("approved-destinations.json");
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(tmp.0.revoke_destination(None).is_err());
        assert!(tmp.0.destination_approved("one.invalid"));
        assert_eq!(fs::read_dir(&tmp.0.dir).unwrap().count(), 1);
        drop(lock);
        tmp.0.revoke_destination(None).unwrap();
        assert!(!tmp.0.destination_approved("one.invalid"));
    }

    #[test]
    fn pc02_unreadable_or_private_entries_are_not_returned_to_settings() {
        let tmp = Temp::new();
        let file = tmp.0.dir.join("approved-destinations.json");
        for raw in [
            "broken",
            r#"["user:SECRET@example.invalid"]"#,
            r#"["example.invalid/SECRET"]"#,
        ] {
            fs::write(&file, raw).unwrap();
            assert_eq!(
                crate::settings_ipc::destination_list(&tmp.0),
                json!({"ok":false})
            );
            assert!(!tmp.0.destination_approved("example.invalid"));
            assert_eq!(fs::read_to_string(&file).unwrap(), raw);
        }
    }
    #[test]
    fn profile_upgrade_and_switching_leave_destination_approvals_unchanged() {
        let tmp = Temp::new();
        let store = &tmp.0;
        let program = if cfg!(windows) {
            r"C:\Synthetic\Example.exe"
        } else {
            "/synthetic/example"
        };
        let old = json!({
            "language":"English", "shareContext":false,
            "customActions":[
                {"id":"web","kind":"website","label":"Web","prompt":"https://example.invalid/"},
                {"id":"launch","kind":"app","label":"Program","prompt":program},
                {"id":"combo","kind":"keys","label":"Keys","prompt":"Ctrl+Shift+T"}
            ]
        });
        fs::write(store.dir.join("settings.json"), old.to_string()).unwrap();
        store.approve_destination("old.invalid");
        let approvals = store.dir.join("approved-destinations.json");
        let before = fs::read(&approvals).unwrap();
        let initial = store.load_settings();
        assert!(!initial.context_profiles.enabled);
        let patch = json!({"contextProfiles":{"enabled":true,"profiles":[
            {"id":"one","name":"Work","applications":["editor"],"actionIds":["web","launch","combo"]},
            {"id":"two","name":"Talk","applications":["chat"],"actionIds":["rewrite"]}
        ]}});
        let next = orbit_core::settings::validate_settings_with_current(&patch, &initial).unwrap();
        store.save_settings(&next).unwrap();
        let restarted = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        };
        let mut cfg = restarted.load_settings();
        assert_eq!(cfg.custom_actions, initial.custom_actions);
        assert!(!cfg.share_context);
        let mut menu = crate::RingState::default();
        for (app, expected) in [
            (
                "editor",
                &["web", "launch", "combo", "screenshot", "ocr"][..],
            ),
            ("chat", &["rewrite", "screenshot", "ocr"][..]),
        ] {
            let id = cfg
                .context_profiles
                .matching_profile(app)
                .unwrap()
                .id
                .clone();
            menu.prepare(&cfg, Some(id), None);
            assert_eq!(
                menu.items.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
                expected
            );
        }
        menu.prepare(&cfg, None, None);
        let fallback = menu.items.clone();
        assert_eq!(fallback[0].id, "translate");
        cfg.context_profiles.enabled = false;
        menu.prepare(&cfg, Some("one".into()), None);
        assert_eq!(menu.items, fallback);
        assert!(restarted.destination_approved("old.invalid"));
        assert!(!restarted.destination_approved("new.invalid"));
        assert_eq!(fs::read(approvals).unwrap(), before);
    }

    #[test]
    fn context_profiles_survive_partial_saves_restart_and_failed_edits() {
        use orbit_core::settings::validate_settings_with_current;
        let tmp = Temp::new();
        let store = &tmp.0;
        let path = store.dir.join("settings.json");
        let old = json!({"language":"French","future":42,"popupWidth":600,"popupHeight":500});
        fs::write(&path, old.to_string()).unwrap();
        let save = |patch: Value| -> Result<(), String> {
            let next = validate_settings_with_current(&patch, &store.load_settings())?;
            store.save_settings(&next).map_err(|e| e.to_string())
        };
        let profiles = json!([{"id":"code","name":"Coding","applications":["editor","ide"],"actionIds":["fix","translate"]}]);
        save(json!({"contextProfiles":{"profiles":profiles}})).unwrap();
        save(json!({"contextProfiles":{"enabled":true}})).unwrap();
        save(json!({"autoStart":true})).unwrap();
        let restart = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        };
        let current = serde_json::to_value(restart.load_settings()).unwrap();
        assert_eq!(
            current["contextProfiles"],
            json!({"enabled":true,"profiles":profiles})
        );
        assert_eq!(current["language"], "French");
        assert_eq!(current["popupWidth"], 600);
        assert_eq!(current["autoStart"], true);
        assert_eq!(read_json(&path).unwrap()["future"], 42);
        let before = fs::read(&path).unwrap();
        let mut invalid = profiles.clone();
        invalid[0]["actionIds"] = json!(["fix", "fix"]);
        assert!(
            save(json!({"contextProfiles":{"profiles":invalid},"language":"English"})).is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn old_bom_file_keeps_unknown_fields_and_geometry_after_restart() {
        let tmp = Temp::new();
        let store = &tmp.0;
        let path = store.dir.join("settings.json");
        let old = json!({
            "language":"French","future":{"flag":[1,true]},
            "popupWidth":600,"popupHeight":500,"companionX":-80,"companionY":123,
            "builtinOverrides":{"translate":{"label":"Local","future":42}}
        });
        fs::write(&path, format!("\u{feff}{old}")).unwrap();
        let current = store.load_settings();
        assert_eq!(current.language, "French");
        let mut page = serde_json::to_value(&current).unwrap();
        for k in ["popupWidth", "popupHeight", "companionX", "companionY"] {
            page.as_object_mut().unwrap().remove(k);
        }
        page["autoStart"] = json!(true);
        let next = orbit_core::settings::validate_settings_with_current(&page, &current).unwrap();
        store.save_settings(&next).unwrap();
        let raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["future"], old["future"]);
        assert_eq!(raw["builtinOverrides"]["translate"]["future"], 42);
        let restart = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        }
        .load_settings();
        assert_eq!(
            (
                restart.popup_width,
                restart.popup_height,
                restart.companion_x,
                restart.companion_y
            ),
            (600, 500, -80, 123)
        );
        assert!(restart.auto_start);
    }
    #[test]
    fn interruption_leaves_last_commit_and_allows_retry() {
        let tmp = Temp::new();
        let old = Settings {
            language: "French".into(),
            ..Settings::default()
        };
        tmp.0.save_settings(&old).unwrap();
        let (path, mut stage) = tmp.0.stage_json("settings").unwrap();
        stage.write_all(b"{").unwrap();
        drop(stage);
        let restart = Store {
            dir: tmp.0.dir.clone(),
            orbit_dir: None,
        };
        assert_eq!(restart.load_settings(), old);
        restart.save_settings(&Settings::default()).unwrap();
        assert_eq!(restart.load_settings(), Settings::default());
        assert_eq!(fs::read(path).unwrap(), b"{");
    }

    #[cfg(windows)]
    #[test]
    fn denied_replacement_keeps_old_file_and_removes_failed_stage() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = Temp::new();
        let path = tmp.0.dir.join("settings.json");
        let bytes = br#"{"language":"French"}"#;
        fs::write(&path, bytes).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(tmp.0.save_settings(&Settings::default()).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&tmp.0.dir).unwrap().count(), 1);
        drop(lock);
        tmp.0.save_settings(&Settings::default()).unwrap();
        assert_eq!(tmp.0.load_settings(), Settings::default());
    }

    #[test]
    fn legacy_is_read_only_and_unknown_fields_never_come_from_ipc() {
        let mut tmp = Temp::new();
        let legacy = tmp.0.dir.join("legacy");
        fs::create_dir(&legacy).unwrap();
        let source = legacy.join("settings.json");
        let bytes = br#"{"language":"French","future":7}"#;
        fs::write(&source, bytes).unwrap();
        tmp.0.orbit_dir = Some(legacy);
        let current = tmp.0.load_settings();
        let next = orbit_core::settings::validate_settings_with_current(
            &json!({"theme":"dark","future":99,"injected":true}),
            &current,
        )
        .unwrap();
        tmp.0.save_settings(&next).unwrap();
        let saved = read_json(&tmp.0.dir.join("settings.json")).unwrap();
        assert_eq!(saved["future"], 7);
        assert_eq!(saved["language"], "French");
        assert!(saved.get("injected").is_none());
        assert_eq!(fs::read(source).unwrap(), bytes);
    }

    #[test]
    fn invalid_existing_file_is_not_overwritten() {
        let tmp = Temp::new();
        let path = tmp.0.dir.join("settings.json");
        for invalid in ["{", "null", r#"{"provider":"unknown","future":42}"#] {
            fs::write(&path, invalid).unwrap();
            assert!(tmp.0.save_settings(&Settings::default()).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        }
    }

    #[test]
    fn ms06_upgrade_from_1_2_preserves_settings_and_never_persists_chat_overrides_or_transfers() {
        use orbit_core::chat_route::{ChatSelection, ConversationState};
        use orbit_core::privacy::PreviewMode;
        use orbit_core::settings::ProviderId;

        let tmp = Temp::new();
        let settings_path = tmp.0.dir.join("settings.json");
        let v12_settings = json!({
            "provider": "ollama",
            "model": "qwen3.5:4b",
            "customUrl": "http://127.0.0.1:18080/v1",
            "shareContext": true,
            "requestPreview": "remote",
            "excludedApps": ["keepassxc"],
            "builtinOverrides": {
                "fix": { "provider": "custom", "model": "mock/fixer" }
            },
            "contextProfiles": {
                "enabled": true,
                "profiles": [
                    { "id": "p1", "name": "Coding", "applications": ["code"], "actionIds": ["explain", "fix"] }
                ]
            }
        });
        fs::write(&settings_path, v12_settings.to_string()).unwrap();
        tmp.0.approve_destination("127.0.0.1:18080");

        let reopened = Store {
            dir: tmp.0.dir.clone(),
            orbit_dir: None,
        };
        let cfg = reopened.load_settings();
        assert_eq!(cfg.provider, ProviderId::Ollama);
        assert_eq!(cfg.model, "qwen3.5:4b");
        assert_eq!(cfg.custom_url, "http://127.0.0.1:18080/v1");
        assert_eq!(cfg.request_preview, PreviewMode::Always);
        assert!(cfg.excludes("keepassxc"));
        assert!(cfg.context_profiles.enabled);
        assert_eq!(
            orbit_core::settings::action_route(&cfg, "fix"),
            (ProviderId::Custom, "mock/fixer".into())
        );
        assert!(reopened.destination_approved("127.0.0.1:18080"));

        // Perform an in-memory Chat model override and transfer selection.
        let mut session = ConversationState::new();
        session
            .select(&cfg, ProviderId::Custom, "CHAT_OVERRIDE_MARKER")
            .unwrap();
        assert!(matches!(
            session.selection(),
            ChatSelection::Explicit {
                provider: ProviderId::Custom,
                ..
            }
        ));

        // Simulate restart: settings, approvals and disk files contain no chat markers or overrides.
        let restarted_session = ConversationState::new();
        assert_eq!(
            restarted_session.selection(),
            &ChatSelection::FollowSettings
        );
        assert!(!restarted_session.transfer_approved());
        for entry in fs::read_dir(&tmp.0.dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let text = fs::read_to_string(&path).unwrap();
                assert!(!text.contains("CHAT_OVERRIDE_MARKER"));
            }
        }
    }

    #[test]
    fn ch02_chat_history_round_trip_isolation_and_fail_closed() {
        use orbit_core::chat::Role;
        use orbit_core::chat_history::{
            search_conversations, SavedConversation, SavedMessage, SavedOrigin,
        };
        use orbit_core::chat_route::{ChatRoute, EndpointKey};
        use orbit_core::settings::ProviderId;

        let tmp = Temp::new();
        let store = &tmp.0;
        let cfg = Settings {
            provider: ProviderId::Ollama,
            model: "qwen3.5:4b".into(),
            ..Default::default()
        };
        let ep = EndpointKey::from_settings(&cfg, ProviderId::Ollama).unwrap();
        let origin = SavedOrigin::from_route(&ChatRoute {
            endpoint: ep,
            model: "qwen3.5:4b".into(),
            is_override: false,
        });
        let now = Store::now_ms();
        let mk = |id: &str, title: &str, text: &str| SavedConversation {
            id: id.into(),
            title: title.into(),
            created_at: now,
            updated_at: now,
            pinned: false,
            origin: origin.clone(),
            messages: vec![
                SavedMessage {
                    role: Role::User,
                    content: text.into(),
                    attachment_names: vec![],
                },
                SavedMessage {
                    role: Role::Assistant,
                    content: format!("ans:{text}"),
                    attachment_names: vec![],
                },
            ],
        };

        // Action history stays strictly separate from chat history.
        store.history_add(HistoryEntry {
            at: now,
            action: "fix".into(),
            provider: "ollama".into(),
            input: "action input".into(),
            output: "action output".into(),
        });

        store
            .chat_history_upsert(mk("c1", "", "First synthetic chat"), 30)
            .unwrap();
        store
            .chat_history_upsert(mk("c2", "", "Second synthetic chat"), 30)
            .unwrap();
        store.chat_history_rename("c1", "Pinned topic", 30).unwrap();
        store.chat_history_set_pinned("c1", true, 30).unwrap();

        // Simulate restart.
        let restarted = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        };
        let list = restarted.chat_history_list(30).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "c1");
        assert!(list[0].pinned);
        assert_eq!(list[0].title, "Pinned topic");
        assert_eq!(
            restarted.chat_history_get("c1", 30).unwrap().unwrap().title,
            "Pinned topic"
        );
        assert_eq!(search_conversations(&list, "synthetic").len(), 2);

        // Clearing action history does not touch chat history.
        restarted.history_clear();
        assert_eq!(restarted.chat_history_list(30).unwrap().len(), 2);

        // Delete one, then clear all removes the file cleanly.
        assert!(restarted.chat_history_delete("c1", 30).unwrap());
        assert_eq!(restarted.chat_history_list(30).unwrap().len(), 1);
        restarted.chat_history_clear().unwrap();
        assert!(!restarted.dir.join("chat-history.json").exists());
        assert!(restarted.chat_history_list(30).unwrap().is_empty());

        // Corrupt file fails closed and is never overwritten.
        let path = restarted.dir.join("chat-history.json");
        fs::write(&path, "{broken").unwrap();
        assert!(restarted.chat_history_list(30).is_err());
        assert!(restarted
            .chat_history_upsert(mk("c3", "x", "y"), 30)
            .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
    }

    #[test]
    fn full_pinned_history_rejects_new_chat_without_writing_and_recovers() {
        use orbit_core::chat_history::{sanitize_messages, SavedOrigin};
        use orbit_core::chat_route::ConversationState;

        let tmp = Temp::new();
        let store = &tmp.0;
        let route = ConversationState::new()
            .resolve(&Settings::default())
            .unwrap();
        let turns = orbit_core::chat::parse_history(&json!([
            {"role":"user","content":"question"},
            {"role":"assistant","content":"answer"}
        ]))
        .unwrap();
        let new_chat = |id: &str, pinned| SavedConversation {
            id: id.into(),
            title: id.into(),
            created_at: 1,
            updated_at: 1,
            pinned,
            origin: SavedOrigin::from_route(&route),
            messages: sanitize_messages(&turns).unwrap(),
        };
        let mut doc = ChatHistoryDocument::default();
        for i in 1..CHAT_HISTORY_MAX_CONVERSATIONS {
            doc.conversations.push(new_chat(&format!("pin-{i}"), true));
        }
        store.chat_history_save(&doc).unwrap();
        store
            .chat_history_upsert(new_chat("last", false), 0)
            .unwrap();
        store.chat_history_set_pinned("last", true, 0).unwrap();
        let before = fs::read(store.chat_history_file()).unwrap();
        let next = new_chat("next", false);
        let error = store.chat_history_upsert(next.clone(), 0).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Chat not saved. All 100 saved chats are pinned."
        );
        assert_eq!(fs::read(store.chat_history_file()).unwrap(), before);
        assert!(store.chat_history_delete("last", 0).unwrap());
        assert_eq!(store.chat_history_upsert(next.clone(), 0).unwrap(), next);
        let saved = store.chat_history_list(0).unwrap();
        assert_eq!(saved.len(), CHAT_HISTORY_MAX_CONVERSATIONS);
        assert!(doc.conversations.iter().all(|c| saved.contains(c)));
    }

    #[cfg(windows)]
    #[test]
    fn ch02_denied_chat_history_write_keeps_previous_records_and_cleans_stage() {
        use orbit_core::chat::Role;
        use orbit_core::chat_history::{SavedConversation, SavedMessage, SavedOrigin};
        use orbit_core::chat_route::{ChatRoute, EndpointKey};
        use orbit_core::settings::ProviderId;
        use std::os::windows::fs::OpenOptionsExt;

        let tmp = Temp::new();
        let cfg = Settings::default();
        let ep = EndpointKey::from_settings(&cfg, ProviderId::Ollama).unwrap();
        let origin = SavedOrigin::from_route(&ChatRoute {
            endpoint: ep,
            model: "qwen3.5:4b".into(),
            is_override: false,
        });
        let now = Store::now_ms();
        let mk = |id: &str, body: &str| SavedConversation {
            id: id.into(),
            title: body.into(),
            created_at: now,
            updated_at: now,
            pinned: false,
            origin: origin.clone(),
            messages: vec![
                SavedMessage {
                    role: Role::User,
                    content: body.into(),
                    attachment_names: vec![],
                },
                SavedMessage {
                    role: Role::Assistant,
                    content: "ok".into(),
                    attachment_names: vec![],
                },
            ],
        };
        tmp.0.chat_history_upsert(mk("c1", "before"), 30).unwrap();
        let path = tmp.0.dir.join("chat-history.json");
        let before = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(tmp.0.chat_history_upsert(mk("c2", "blocked"), 30).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(&tmp.0.dir).unwrap().count(), 1);
        drop(lock);
        tmp.0.chat_history_upsert(mk("c2", "after"), 30).unwrap();
        assert_eq!(tmp.0.chat_history_list(30).unwrap().len(), 2);
    }

    #[test]
    fn ch05_upgrade_from_1_3_keeps_history_off_and_strips_sensitive_data_from_disk() {
        use orbit_core::chat::{Attachment, AttachmentKind, ChatMessage, Role};
        use orbit_core::chat_history::{
            derive_title, sanitize_messages, SavedConversation, SavedOrigin,
        };
        use orbit_core::chat_route::{ChatRoute, EndpointKey};
        use orbit_core::settings::ProviderId;

        const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

        let tmp = Temp::new();
        let store = &tmp.0;
        let v13_settings = json!({
            "provider": "custom",
            "model": "mock/v13",
            "customUrl": "http://127.0.0.1:18080/secret-path-999/v1",
            "history": true
        });
        fs::write(store.dir.join("settings.json"), v13_settings.to_string()).unwrap();

        // Upgraded profile keeps conversation history off by default.
        let cfg = store.load_settings();
        assert!(cfg.history);
        assert!(!cfg.chat_history);
        assert_eq!(cfg.chat_history_retention_days, 30);

        // Opt in and save a conversation that had raw image, PDF, and text attachments.
        let ep_secret = EndpointKey::from_settings(&cfg, ProviderId::Custom).unwrap();
        let origin = SavedOrigin::from_route(&ChatRoute {
            endpoint: ep_secret.clone(),
            model: "mock/v13".into(),
            is_override: false,
        });
        let raw_messages = vec![
            ChatMessage {
                role: Role::User,
                content: "Summarize these files".into(),
                attachments: Some(vec![
                    Attachment {
                        kind: AttachmentKind::Image,
                        name: "screen.png".into(),
                        mime: "image/png".into(),
                        data: PNG.into(),
                    },
                    Attachment {
                        kind: AttachmentKind::Pdf,
                        name: "report.pdf".into(),
                        mime: "application/pdf".into(),
                        data: "JVBERi0xLjQgc2VjcmV0LXBkZg==".into(),
                    },
                    Attachment {
                        kind: AttachmentKind::Text,
                        name: "notes.txt".into(),
                        mime: "text/plain".into(),
                        data: "TOP_SECRET_TEXT_BODY_MARKER".into(),
                    },
                ]),
            },
            ChatMessage {
                role: Role::Assistant,
                content: "Summary ready".into(),
                attachments: None,
            },
        ];
        let sanitized = sanitize_messages(&raw_messages).unwrap();
        let now = Store::now_ms();
        let conv = SavedConversation {
            id: "c-upgrade-1".into(),
            title: derive_title(&sanitized),
            created_at: now,
            updated_at: now,
            pinned: false,
            origin,
            messages: sanitized,
        };
        store.chat_history_upsert(conv, 30).unwrap();

        // Audit on-disk chat-history.json: zero raw blobs, zero private Custom path.
        let disk = fs::read_to_string(store.dir.join("chat-history.json")).unwrap();
        assert!(!disk.contains(PNG));
        assert!(!disk.contains("JVBERi0xLjQgc2VjcmV0LXBkZg=="));
        assert!(!disk.contains("TOP_SECRET_TEXT_BODY_MARKER"));
        assert!(!disk.contains("secret-path-999"));
        assert!(disk.contains("screen.png"));

        // After restart, origin fingerprint still distinguishes two Custom paths on the same host.
        let restarted = Store {
            dir: store.dir.clone(),
            orbit_dir: None,
        };
        let loaded = restarted
            .chat_history_get("c-upgrade-1", 30)
            .unwrap()
            .unwrap();
        assert!(loaded.origin.matches_endpoint(&ep_secret));
        let mut other_cfg = cfg.clone();
        other_cfg.custom_url = "http://127.0.0.1:18080/other-path/v1".into();
        let ep_other = EndpointKey::from_settings(&other_cfg, ProviderId::Custom).unwrap();
        assert!(!loaded.origin.matches_endpoint(&ep_other));
    }
}
