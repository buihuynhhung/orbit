//! Rust-owned Chat provider and model catalog (1.3.0 MS-02).
//!
//! Opening the selector reads local Settings and key presence only.
//! Only an explicit user refresh queries a configured Ollama or Custom model endpoint,
//! never sending conversation content or starting model downloads.
use orbit_core::chat_route::{EndpointKey, RouteError};
use orbit_core::settings::{
    default_model, normalize_custom_url, valid_model, ProviderId, Settings, PROVIDERS,
};
use orbit_providers::{ollama, openai, ErrorKind};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;

const ALL_PROVIDERS: [ProviderId; 5] = [
    ProviderId::Gemini,
    ProviderId::Openai,
    ProviderId::Anthropic,
    ProviderId::Ollama,
    ProviderId::Custom,
];

const REFRESH_TIMEOUT: Duration = Duration::from_secs(10);

fn provider_slug(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Anthropic => "anthropic",
        ProviderId::Gemini => "gemini",
        ProviderId::Openai => "openai",
        ProviderId::Ollama => "ollama",
        ProviderId::Custom => "custom",
    }
}

fn provider_label(provider: ProviderId) -> &'static str {
    let slug = provider_slug(provider);
    PROVIDERS
        .iter()
        .find(|p| p.id == slug)
        .map(|p| p.label)
        .unwrap_or(slug)
}

/// Canonical fingerprint of a provider's configured endpoint, used internally to
/// detect URL/path changes and mint opaque IPC identifiers without exposing paths.
fn endpoint_fingerprint(cfg: &Settings, provider: ProviderId) -> String {
    match provider {
        ProviderId::Custom => normalize_custom_url(&cfg.custom_url).unwrap_or_default(),
        ProviderId::Ollama => ollama::DEFAULT_URL.into(),
        _ => EndpointKey::from_settings(cfg, provider)
            .map(|e| format!("{}://{}:{}", e.scheme(), e.host(), e.port()))
            .unwrap_or_default(),
    }
}

/// Opaque identifier sent to the WebView. Never exposes credentials or private URL paths.
fn opaque_id(provider: ProviderId, fingerprint: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(provider_slug(provider).as_bytes());
    hasher.update(b":");
    hasher.update(fingerprint.as_bytes());
    format!("p:{:x}", hasher.finalize())
}

/// Default model for a specific provider without ever leaking another provider's model ID.
fn provider_default_model(cfg: &Settings, provider: ProviderId) -> String {
    if cfg.provider == provider {
        let trimmed = cfg.model.trim();
        if !trimmed.is_empty() && valid_model(trimmed) {
            return trimmed.to_owned();
        }
    }
    default_model(provider).to_owned()
}

fn clean_models(mut models: Vec<String>) -> Vec<String> {
    models.retain(|m| valid_model(m));
    models.sort();
    models.dedup();
    models.truncate(1000);
    models
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshTarget {
    pub gen: u64,
    pub provider: ProviderId,
    pub opaque_id: String,
    pub fingerprint: String,
    pub base_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshResult {
    pub gen: u64,
    pub provider: ProviderId,
    pub opaque_id: String,
    pub fingerprint: String,
    pub outcome: Result<Vec<String>, RefreshError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshError {
    pub status: &'static str,
    pub message: String,
    pub fix: Option<&'static str>,
    pub retry: bool,
}

impl RefreshError {
    fn safe(status: &'static str, message: &str, fix: Option<&'static str>, retry: bool) -> Self {
        Self {
            status,
            message: message.into(),
            fix,
            retry,
        }
    }
}

#[derive(Debug, Default)]
pub struct ChatModelCatalog {
    /// Active opaque token -> (provider, endpoint fingerprint) for the current Settings snapshot.
    tokens: HashMap<String, (ProviderId, String)>,
    /// Cached model lists from explicit refreshes, keyed by opaque provider+endpoint token.
    cached: HashMap<String, Vec<String>>,
    /// Monotonic generation counter to discard out-of-order refresh completions.
    refresh_gen: u64,
    pending: Option<(u64, ProviderId, String)>,
}

impl ChatModelCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a local-only catalog snapshot for the Chat selector.
    /// Reads only `cfg`, `has_key` and previously cached refresh results for matching endpoints.
    pub fn snapshot(&mut self, cfg: &Settings, has_key: impl Fn(&str) -> bool) -> Value {
        self.tokens.clear();
        let mut providers = Vec::with_capacity(ALL_PROVIDERS.len());
        let mut default_provider_id = String::new();

        for provider in ALL_PROVIDERS {
            let slug = provider_slug(provider);
            let fp = endpoint_fingerprint(cfg, provider);
            let id = opaque_id(provider, &fp);
            self.tokens.insert(id.clone(), (provider, fp.clone()));
            if cfg.provider == provider {
                default_provider_id = id.clone();
            }

            let endpoint = EndpointKey::from_settings(cfg, provider);
            let def_model = provider_default_model(cfg, provider);
            let cached = self.cached.get(&id).cloned();

            let mut models = cached.clone().unwrap_or_default();
            if !def_model.is_empty() && !models.contains(&def_model) {
                models.insert(0, def_model.clone());
            }

            let (available, status, reason, fix, supports_refresh) = match provider {
                ProviderId::Gemini | ProviderId::Openai | ProviderId::Anthropic => {
                    if has_key(slug) {
                        (true, "ready", None, None, false)
                    } else {
                        (
                            false,
                            "missing_key",
                            Some("Add an API key in Settings, AI provider."),
                            Some("settings"),
                            false,
                        )
                    }
                }
                ProviderId::Ollama => (true, "local", None, None, true),
                ProviderId::Custom => match &endpoint {
                    Ok(_) => (true, "ready", None, None, true),
                    Err(RouteError::MissingEndpoint) => (
                        false,
                        "missing_url",
                        Some("Set the server address in Settings, AI provider."),
                        Some("settings"),
                        false,
                    ),
                    Err(_) => (
                        false,
                        "invalid_url",
                        Some("Check the server address in Settings, AI provider."),
                        Some("settings"),
                        false,
                    ),
                },
            };

            let (host, port, local) = match endpoint {
                Ok(ep) => (ep.host().to_owned(), Some(ep.port()), ep.is_local()),
                Err(_) => (String::new(), None, false),
            };

            providers.push(json!({
                "id": id,
                "label": provider_label(provider),
                "host": host,
                "port": port,
                "local": local,
                "available": available,
                "status": status,
                "reason": reason,
                "fix": fix,
                "supportsRefresh": supports_refresh,
                "manualModel": available,
                "defaultModel": def_model,
                "models": models,
                "refreshed": cached.is_some(),
            }));
        }

        json!({
            "defaultProviderId": default_provider_id,
            "defaultModel": provider_default_model(cfg, cfg.provider),
            "providers": providers,
        })
    }

    /// Validate an opaque provider identifier and model name sent by the WebView.
    /// Rejects forged tokens, arbitrary URLs and invalid model names.
    pub fn resolve_choice(
        &self,
        cfg: &Settings,
        opaque_provider_id: &str,
        raw_model: &str,
    ) -> Result<(ProviderId, String), &'static str> {
        let Some((provider, expected_fp)) = self.tokens.get(opaque_provider_id) else {
            return Err("Unknown provider selection.");
        };
        let current_fp = endpoint_fingerprint(cfg, *provider);
        if &current_fp != expected_fp {
            return Err("The provider endpoint changed. Refresh and try again.");
        }
        EndpointKey::from_settings(cfg, *provider)
            .map_err(|_| "That provider is not configured.")?;
        let trimmed = raw_model.trim();
        let model = if trimmed.is_empty() {
            let fallback = provider_default_model(cfg, *provider);
            if fallback.is_empty() {
                return Err("Pick or enter a model name first.");
            }
            fallback
        } else if valid_model(trimmed) {
            trimmed.to_owned()
        } else {
            return Err("That model name is not valid.");
        };
        Ok((*provider, model))
    }

    /// Start an explicit model refresh for a validated opaque provider token.
    /// Rejects forged tokens, unsupported providers or unconfigured endpoints without touching the network.
    pub fn begin_refresh(
        &mut self,
        cfg: &Settings,
        opaque_provider_id: &str,
    ) -> Result<RefreshTarget, RefreshError> {
        let Some((provider, expected_fp)) = self.tokens.get(opaque_provider_id).copied_pair()
        else {
            return Err(RefreshError::safe(
                "invalid",
                "Unknown provider selection.",
                None,
                false,
            ));
        };
        let current_fp = endpoint_fingerprint(cfg, provider);
        if current_fp != expected_fp {
            return Err(RefreshError::safe(
                "stale",
                "The provider endpoint changed. Refresh and try again.",
                None,
                true,
            ));
        }
        let base_url = match provider {
            ProviderId::Ollama => ollama::DEFAULT_URL.to_owned(),
            ProviderId::Custom => {
                EndpointKey::from_settings(cfg, ProviderId::Custom).map_err(|_| {
                    RefreshError::safe(
                        "missing_url",
                        "Set the server address in Settings, AI provider.",
                        Some("settings"),
                        false,
                    )
                })?;
                current_fp.clone()
            }
            ProviderId::Gemini | ProviderId::Openai | ProviderId::Anthropic => {
                return Err(RefreshError::safe(
                    "unsupported",
                    "This provider uses a manual model name.",
                    None,
                    false,
                ));
            }
        };
        self.refresh_gen += 1;
        let gen = self.refresh_gen;
        self.pending = Some((gen, provider, current_fp.clone()));
        Ok(RefreshTarget {
            gen,
            provider,
            opaque_id: opaque_provider_id.to_owned(),
            fingerprint: current_fp,
            base_url,
        })
    }

    /// Apply a completed explicit refresh if it is still the latest request for the current endpoint.
    /// Discards out-of-order results or results belonging to an older provider/URL.
    pub fn finish_refresh(&mut self, cfg: &Settings, result: RefreshResult) -> Value {
        let is_current_pending = self.pending.as_ref().is_some_and(|(g, p, fp)| {
            *g == result.gen && *p == result.provider && *fp == result.fingerprint
        });
        let current_fp = endpoint_fingerprint(cfg, result.provider);
        if !is_current_pending || current_fp != result.fingerprint {
            return json!({"ok": false, "stale": true});
        }
        self.pending = None;
        match result.outcome {
            Ok(models) => {
                let cleaned = clean_models(models);
                if cleaned.is_empty() {
                    return json!({
                        "ok": false,
                        "providerId": result.opaque_id,
                        "status": "empty",
                        "error": "No valid models were returned by this server.",
                        "retry": true,
                        "fix": "settings",
                    });
                }
                self.cached
                    .insert(result.opaque_id.clone(), cleaned.clone());
                json!({
                    "ok": true,
                    "providerId": result.opaque_id,
                    "status": "ready",
                    "models": cleaned,
                })
            }
            Err(err) => json!({
                "ok": false,
                "providerId": result.opaque_id,
                "status": err.status,
                "error": err.message,
                "retry": err.retry,
                "fix": err.fix,
            }),
        }
    }
}

trait PairCopy {
    fn copied_pair(self) -> Option<(ProviderId, String)>;
}

impl PairCopy for Option<&(ProviderId, String)> {
    fn copied_pair(self) -> Option<(ProviderId, String)> {
        self.map(|(p, s)| (*p, s.clone()))
    }
}

/// Query a configured model listing endpoint for an explicit refresh.
/// Never sends messages, files, app context or starts a model download.
pub async fn fetch_models(target: RefreshTarget, api_key: Option<String>) -> RefreshResult {
    fetch_models_with_timeout(target, api_key, REFRESH_TIMEOUT).await
}

async fn fetch_models_with_timeout(
    target: RefreshTarget,
    api_key: Option<String>,
    timeout: Duration,
) -> RefreshResult {
    let outcome = match target.provider {
        ProviderId::Ollama => {
            match tokio::time::timeout(timeout, ollama::installed(&target.base_url)).await {
                Ok(Some(models)) if models.is_empty() => Err(RefreshError::safe(
                    "empty",
                    "No Ollama models are installed yet.",
                    Some("settings"),
                    true,
                )),
                Ok(Some(models)) => Ok(models),
                Ok(None) => Err(RefreshError::safe(
                    "offline",
                    "Ollama is not running on this computer.",
                    Some("settings"),
                    true,
                )),
                Err(_) => Err(RefreshError::safe(
                    "timeout",
                    "Timed out while checking Ollama models.",
                    None,
                    true,
                )),
            }
        }
        ProviderId::Custom => {
            match tokio::time::timeout(
                timeout,
                openai::list_models(&target.base_url, api_key.as_deref()),
            )
            .await
            {
                Ok(Ok(models)) => Ok(models),
                Ok(Err(e)) => {
                    let (status, fix, retry, msg) = match e.kind {
                        ErrorKind::Auth | ErrorKind::NoKey => (
                            "auth",
                            Some("settings"),
                            false,
                            "The server rejected the API key. Check Settings, AI provider.",
                        ),
                        ErrorKind::Timeout => (
                            "timeout",
                            None,
                            true,
                            "Timed out while loading models from the server.",
                        ),
                        ErrorKind::Network => (
                            "offline",
                            Some("settings"),
                            true,
                            "Could not reach the configured server.",
                        ),
                        _ => (
                            "error",
                            Some("settings"),
                            true,
                            "The server did not return a readable model list.",
                        ),
                    };
                    Err(RefreshError::safe(status, msg, fix, retry))
                }
                Err(_) => Err(RefreshError::safe(
                    "timeout",
                    "Timed out while loading models from the server.",
                    None,
                    true,
                )),
            }
        }
        _ => Err(RefreshError::safe(
            "unsupported",
            "This provider uses a manual model name.",
            None,
            false,
        )),
    };

    RefreshResult {
        gen: target.gen,
        provider: target.provider,
        opaque_id: target.opaque_id,
        fingerprint: target.fingerprint,
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn mock_server(
        response: &'static str,
        delay: Duration,
    ) -> (String, tokio::task::JoinHandle<String>) {
        let listener = match TcpListener::bind("[::1]:0").await {
            Ok(l) => l,
            Err(_) => TcpListener::bind("127.0.0.1:0").await.unwrap(),
        };
        let addr = listener.local_addr().unwrap();
        let base = if addr.is_ipv6() {
            format!("http://[::1]:{}", addr.port())
        } else {
            format!("http://127.0.0.1:{}", addr.port())
        };
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let _ = sock.write_all(response.as_bytes()).await;
            let _ = sock.shutdown().await;
            let mut drain = [0u8; 64];
            let _ = tokio::time::timeout(Duration::from_millis(200), sock.read(&mut drain)).await;
            String::from_utf8_lossy(&raw).to_string()
        });
        (base, handle)
    }

    #[test]
    fn ms02_covers_all_providers_key_presence_and_never_reuses_other_provider_model() {
        let cfg = Settings {
            provider: ProviderId::Gemini,
            model: "gemini-2.5-pro".into(),
            custom_url: "http://127.0.0.1:18080/secret-tenant/v1".into(),
            ..Default::default()
        };
        let mut catalog = ChatModelCatalog::new();
        let snap = catalog.snapshot(&cfg, |p| p == "gemini" || p == "openai");
        let list = snap["providers"].as_array().unwrap();
        assert_eq!(list.len(), 5);

        let by_label = |label: &str| {
            list.iter()
                .find(|p| p["label"].as_str() == Some(label))
                .unwrap()
        };

        let gemini = by_label("Google Gemini");
        assert_eq!(gemini["available"], json!(true));
        assert_eq!(gemini["defaultModel"], json!("gemini-2.5-pro"));
        assert_eq!(gemini["supportsRefresh"], json!(false));
        assert_eq!(gemini["manualModel"], json!(true));

        let openai = by_label("OpenAI");
        assert_eq!(openai["available"], json!(true));
        // Must never inherit Gemini's model name.
        assert_eq!(
            openai["defaultModel"],
            json!(default_model(ProviderId::Openai))
        );
        assert_ne!(openai["defaultModel"], json!("gemini-2.5-pro"));

        let anthropic = by_label("Anthropic");
        assert_eq!(anthropic["available"], json!(false));
        assert_eq!(anthropic["status"], json!("missing_key"));
        assert_eq!(anthropic["fix"], json!("settings"));
        assert_eq!(
            anthropic["defaultModel"],
            json!(default_model(ProviderId::Anthropic))
        );

        let ollama = by_label("Ollama (local)");
        assert_eq!(ollama["available"], json!(true));
        assert_eq!(ollama["local"], json!(true));
        assert_eq!(ollama["supportsRefresh"], json!(true));
        assert_eq!(
            ollama["defaultModel"],
            json!(default_model(ProviderId::Ollama))
        );

        let custom = by_label("Custom");
        assert_eq!(custom["available"], json!(true));
        assert_eq!(custom["host"], json!("127.0.0.1:18080"));
        assert_eq!(custom["local"], json!(true));
        assert_eq!(custom["supportsRefresh"], json!(true));
        assert_eq!(custom["defaultModel"], json!(""));

        // Private URL path must never appear anywhere in the IPC payload.
        let serialized = snap.to_string();
        assert!(!serialized.contains("secret-tenant"));
        assert!(!serialized.contains("/v1"));

        // Custom without URL is unavailable and points to Settings.
        let mut no_url = cfg.clone();
        no_url.custom_url.clear();
        let snap2 = catalog.snapshot(&no_url, |_| false);
        let custom2 = snap2["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap();
        assert_eq!(custom2["available"], json!(false));
        assert_eq!(custom2["status"], json!("missing_url"));
        assert_eq!(custom2["fix"], json!("settings"));
    }

    #[test]
    fn ms02_rejects_forged_identifiers_arbitrary_urls_and_invalid_models() {
        let cfg = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/v1".into(),
            model: "mock/fast".into(),
            ..Default::default()
        };
        let mut catalog = ChatModelCatalog::new();
        let snap = catalog.snapshot(&cfg, |_| true);
        let custom_id = snap["defaultProviderId"].as_str().unwrap().to_owned();

        // Forged IDs and arbitrary URLs are rejected.
        assert!(catalog
            .resolve_choice(&cfg, "p:forged", "mock/fast")
            .is_err());
        assert!(catalog
            .resolve_choice(&cfg, "http://evil.example/v1", "mock/fast")
            .is_err());
        assert!(catalog.begin_refresh(&cfg, "p:forged").is_err());
        assert!(catalog
            .begin_refresh(&cfg, "http://evil.example/v1")
            .is_err());

        // Invalid model names are rejected.
        assert!(catalog
            .resolve_choice(&cfg, &custom_id, "bad model name")
            .is_err());
        assert!(catalog
            .resolve_choice(&cfg, &custom_id, "bad\nmodel")
            .is_err());

        // Valid opaque ID + valid manual model succeeds.
        assert_eq!(
            catalog
                .resolve_choice(&cfg, &custom_id, "mock/manual-1")
                .unwrap(),
            (ProviderId::Custom, "mock/manual-1".into())
        );

        // Changing custom_url invalidates old opaque token.
        let mut changed = cfg.clone();
        changed.custom_url = "http://127.0.0.1:18080/v2".into();
        assert!(catalog
            .resolve_choice(&changed, &custom_id, "mock/fast")
            .is_err());
        assert!(catalog.begin_refresh(&changed, &custom_id).is_err());
    }

    #[tokio::test]
    async fn ms02_explicit_refresh_handles_success_empty_malformed_timeout_and_hides_secrets() {
        // 1. Custom success with secret key & private path: verifies GET /models only, no leaks.
        let (base, req_handle) = mock_server(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"data\":[{\"id\":\"mock/b\"},{\"id\":\"bad model\"},{\"id\":\"mock/a\"}]}",
            Duration::ZERO,
        )
        .await;
        let cfg = Settings {
            provider: ProviderId::Custom,
            custom_url: format!("{base}/private-path/v1"),
            ..Default::default()
        };
        let mut catalog = ChatModelCatalog::new();
        let snap = catalog.snapshot(&cfg, |_| false);
        let custom_id = snap["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let target = catalog.begin_refresh(&cfg, &custom_id).unwrap();
        let res = fetch_models_with_timeout(
            target,
            Some("sk-super-secret-token".into()),
            Duration::from_secs(2),
        )
        .await;
        let raw_req = req_handle.await.unwrap();
        assert!(raw_req.starts_with("GET /private-path/v1/models "));
        assert!(
            raw_req.contains("authorization: Bearer sk-super-secret-token")
                || raw_req.contains("Authorization: Bearer sk-super-secret-token")
        );
        let out = catalog.finish_refresh(&cfg, res);
        assert_eq!(out["ok"], json!(true));
        // Invalid model filtered out, valid models sorted.
        assert_eq!(out["models"], json!(["mock/a", "mock/b"]));
        let out_str = out.to_string();
        assert!(!out_str.contains("sk-super-secret-token"));
        assert!(!out_str.contains("private-path"));

        // 2. Empty model list.
        let (empty_base, _) = mock_server(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"data\":[]}",
            Duration::ZERO,
        )
        .await;
        let cfg_empty = Settings {
            provider: ProviderId::Custom,
            custom_url: format!("{empty_base}/v1"),
            ..Default::default()
        };
        let snap_empty = catalog.snapshot(&cfg_empty, |_| false);
        let id_empty = snap_empty["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let target = catalog.begin_refresh(&cfg_empty, &id_empty).unwrap();
        let res = fetch_models_with_timeout(target, None, Duration::from_secs(2)).await;
        let out = catalog.finish_refresh(&cfg_empty, res);
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["retry"], json!(true));

        // 3. Malformed JSON response.
        let (bad_base, _) = mock_server(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\nnot-json",
            Duration::ZERO,
        )
        .await;
        let cfg_bad = Settings {
            provider: ProviderId::Custom,
            custom_url: format!("{bad_base}/v1"),
            ..Default::default()
        };
        let snap_bad = catalog.snapshot(&cfg_bad, |_| false);
        let id_bad = snap_bad["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let target = catalog.begin_refresh(&cfg_bad, &id_bad).unwrap();
        let res = fetch_models_with_timeout(target, None, Duration::from_secs(2)).await;
        let out = catalog.finish_refresh(&cfg_bad, res);
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["retry"], json!(true));

        // 4. Timeout.
        let (slow_base, _) = mock_server(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"data\":[{\"id\":\"late\"}]}",
            Duration::from_millis(400),
        )
        .await;
        let cfg_slow = Settings {
            provider: ProviderId::Custom,
            custom_url: format!("{slow_base}/secret-slow/v1"),
            ..Default::default()
        };
        let snap_slow = catalog.snapshot(&cfg_slow, |_| false);
        let id_slow = snap_slow["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let target = catalog.begin_refresh(&cfg_slow, &id_slow).unwrap();
        let res = fetch_models_with_timeout(
            target,
            Some("sk-secret-2".into()),
            Duration::from_millis(80),
        )
        .await;
        let out = catalog.finish_refresh(&cfg_slow, res);
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["status"], json!("timeout"));
        assert_eq!(out["retry"], json!(true));
        assert!(!out.to_string().contains("secret-slow"));
        assert!(!out.to_string().contains("sk-secret-2"));

        // 5. Ollama installed models & offline handling (direct /api/tags only, no pull).
        let (ollama_base, ollama_req) = mock_server(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"models\":[{\"name\":\"qwen3.5:4b\"},{\"name\":\"llama3.2:latest\"}]}",
            Duration::ZERO,
        )
        .await;
        let ollama_target = RefreshTarget {
            gen: 1,
            provider: ProviderId::Ollama,
            opaque_id: "p:ollama".into(),
            fingerprint: ollama_base.clone(),
            base_url: ollama_base,
        };
        let ollama_res =
            fetch_models_with_timeout(ollama_target, None, Duration::from_secs(2)).await;
        assert!(ollama_req.await.unwrap().starts_with("GET /api/tags "));
        assert_eq!(
            ollama_res.outcome.unwrap(),
            vec!["qwen3.5:4b".to_string(), "llama3.2:latest".to_string()]
        );
    }

    #[test]
    fn ms02_discards_out_of_order_and_stale_url_refreshes() {
        let cfg_a = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/a".into(),
            ..Default::default()
        };
        let mut catalog = ChatModelCatalog::new();
        let snap_a = catalog.snapshot(&cfg_a, |_| false);
        let id_a = snap_a["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let ollama_id = snap_a["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Ollama (local)")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();

        // Start refresh 1 (Custom A), then start refresh 2 (Ollama) before 1 returns.
        let t1 = catalog.begin_refresh(&cfg_a, &id_a).unwrap();
        let t2 = catalog.begin_refresh(&cfg_a, &ollama_id).unwrap();

        let late_r1 = RefreshResult {
            gen: t1.gen,
            provider: t1.provider,
            opaque_id: t1.opaque_id,
            fingerprint: t1.fingerprint,
            outcome: Ok(vec!["stale-model".into()]),
        };
        assert_eq!(
            catalog.finish_refresh(&cfg_a, late_r1)["stale"],
            json!(true)
        );

        // Refresh 2 is still current and succeeds.
        let r2 = RefreshResult {
            gen: t2.gen,
            provider: t2.provider,
            opaque_id: t2.opaque_id,
            fingerprint: t2.fingerprint,
            outcome: Ok(vec!["qwen3.5:4b".into()]),
        };
        assert_eq!(catalog.finish_refresh(&cfg_a, r2)["ok"], json!(true));

        // Start refresh 3 on Custom A, then Settings changes to Custom B before completion.
        let t3 = catalog.begin_refresh(&cfg_a, &id_a).unwrap();
        let cfg_b = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/b".into(),
            ..Default::default()
        };
        let r3 = RefreshResult {
            gen: t3.gen,
            provider: t3.provider,
            opaque_id: t3.opaque_id,
            fingerprint: t3.fingerprint,
            outcome: Ok(vec!["wrong-endpoint-model".into()]),
        };
        assert_eq!(catalog.finish_refresh(&cfg_b, r3)["stale"], json!(true));
        // Cache for Custom B must remain clean.
        let snap_b = catalog.snapshot(&cfg_b, |_| false);
        let custom_b = snap_b["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Custom")
            .unwrap();
        assert_eq!(custom_b["models"], json!([]));
    }
}
