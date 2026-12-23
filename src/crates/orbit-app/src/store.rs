//! Settings and key files. Orbit-RS writes to `%APPDATA%\orbit-rs`; until sign-off it reads Orbit's `%APPDATA%\orbit` as a fallback.
//! A portable copy keeps everything in `data` next to the executable and reads neither of those folders.
use crate::sys::secrets::Secrets;
use orbit_core::history::{
    delete_entry, parse_history, prune_old, push_entry, HistoryEntry, HISTORY_DAYS, MAX_ENTRIES,
};
use orbit_core::settings::{migrate_settings, settings_for_disk, try_migrate_settings, Settings};
use serde_json::Value;
use std::io::{self, Write};
use std::path::PathBuf;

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

    pub fn load_settings(&self) -> Settings {
        self.settings_document()
            .ok()
            .flatten()
            .map(|v| migrate_settings(&v))
            .unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> io::Result<()> {
        let previous = self
            .settings_document()?
            .unwrap_or_else(|| serde_json::json!({}));
        if try_migrate_settings(&previous).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Cannot safely update the existing settings file.",
            ));
        }
        let bytes = serde_json::to_vec_pretty(&settings_for_disk(s, &previous))?;
        std::fs::create_dir_all(&self.dir)?;
        let (stage, mut file) = self.stage_settings()?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&stage, self.dir.join("settings.json"))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&stage);
        }
        result
    }

    // Only settings.json is committed. Never reuse another process's or an
    // interrupted save's temporary file, even if the process ID is recycled.
    fn stage_settings(&self) -> io::Result<(PathBuf, std::fs::File)> {
        for n in 0..128 {
            let path = self
                .dir
                .join(format!(".settings.{}.{n}.tmp", std::process::id()));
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

    fn approved_hosts(&self) -> Vec<String> {
        read_json(&self.dir.join("approved-destinations.json"))
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn destination_approved(&self, host: &str) -> bool {
        self.approved_hosts().iter().any(|h| h == host)
    }

    pub fn approve_destination(&self, host: &str) {
        let mut hosts = self.approved_hosts();
        if hosts.iter().any(|h| h == host) {
            return;
        }
        hosts.push(host.to_string());
        // If this fails Orbit asks again next time, which is the safe side.
        if std::fs::create_dir_all(&self.dir).is_ok() {
            let _ = std::fs::write(
                self.dir.join("approved-destinations.json"),
                serde_json::json!(hosts).to_string(),
            );
        }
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
mod recoverable {
    use super::*;
    use serde_json::json;
    use std::fs;

    struct Temp(Store);
    impl Temp {
        fn new() -> Self {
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
        let (path, mut stage) = tmp.0.stage_settings().unwrap();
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
}
