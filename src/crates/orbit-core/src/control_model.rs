//! Control model route and capability rules for Computer control (1.8.0).
//! Kept independent from Chat and per-action routing.
use crate::destination::{destination, Destination};
use crate::settings::{default_model, ProviderId, Settings, PROVIDERS};

pub const ROUTE_CHANGED: &str =
    "The control model changed during the task. Start the task again to use the new model.";
pub const NO_VISION: &str =
    "The selected control model cannot read screenshots. Choose a model that supports images in Settings, under Voice.";
pub const CHOOSE_MODEL: &str = "Choose a control model in Settings, under Voice.";
pub const OLLAMA_MISSING: &str =
    "This Ollama model is not installed. Choose another control model in Settings, under Voice.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlRoute {
    pub provider: ProviderId,
    pub model: String,
    /// Normalized Custom server URL; empty for all other providers.
    pub endpoint: String,
}

/// Resolves the active Computer control route from settings without touching Chat or action routes.
pub fn control_route(cfg: &Settings) -> Result<ControlRoute, &'static str> {
    let provider = cfg.agent_provider;
    let trimmed = cfg.agent_model.trim();
    let model = if trimmed.is_empty() {
        default_model(provider).to_string()
    } else {
        trimmed.to_string()
    };
    let endpoint = if provider == ProviderId::Custom {
        let url = cfg.custom_url.trim().to_string();
        if url.is_empty() || model.is_empty() {
            return Err(CHOOSE_MODEL);
        }
        url
    } else {
        String::new()
    };
    if model.is_empty() {
        return Err(CHOOSE_MODEL);
    }
    Ok(ControlRoute {
        provider,
        model,
        endpoint,
    })
}

/// Declared screenshot capability. `None` means probe locally (Ollama `/api/show`).
pub fn declared_vision(provider: ProviderId) -> Option<bool> {
    match provider {
        ProviderId::Gemini | ProviderId::Openai | ProviderId::Anthropic => Some(true),
        ProviderId::Custom => Some(false),
        ProviderId::Ollama => None,
    }
}

pub fn key_account(provider: ProviderId) -> Option<&'static str> {
    match provider {
        ProviderId::Gemini => Some("gemini"),
        ProviderId::Openai => Some("openai"),
        ProviderId::Anthropic => Some("anthropic"),
        ProviderId::Custom => Some("custom"),
        ProviderId::Ollama => None,
    }
}

pub fn key_required(provider: ProviderId) -> bool {
    !matches!(provider, ProviderId::Ollama | ProviderId::Custom)
}

pub fn provider_id_str(provider: ProviderId) -> &'static str {
    match provider {
        ProviderId::Anthropic => "anthropic",
        ProviderId::Gemini => "gemini",
        ProviderId::Openai => "openai",
        ProviderId::Ollama => "ollama",
        ProviderId::Custom => "custom",
    }
}

pub fn provider_label(provider: ProviderId) -> &'static str {
    let id = provider_id_str(provider);
    PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.label)
        .unwrap_or(id)
}

pub fn route_destination(route: &ControlRoute) -> Destination {
    destination(route.provider, &route.endpoint)
}

/// Human-readable destination label without credentials or private URL paths.
pub fn route_label(route: &ControlRoute) -> String {
    let dest = route_destination(route);
    format!(
        "{} · {} · {}",
        provider_label(route.provider),
        route.model,
        dest.host
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_every_provider_resolve_without_using_chat_route() {
        let mut cfg = Settings {
            provider: ProviderId::Anthropic,
            model: "chat-only-model".into(),
            ..Settings::default()
        };
        let r = control_route(&cfg).unwrap();
        assert_eq!(r.provider, ProviderId::Gemini);
        assert_eq!(r.model, "gemini-flash-lite-latest");
        assert!(r.endpoint.is_empty());
        assert_eq!(declared_vision(r.provider), Some(true));
        assert!(key_required(r.provider));
        assert_eq!(key_account(r.provider), Some("gemini"));
        assert!(!route_destination(&r).local);

        cfg.agent_provider = ProviderId::Openai;
        let r = control_route(&cfg).unwrap();
        assert_eq!(r.provider, ProviderId::Openai);
        assert_eq!(r.model, default_model(ProviderId::Openai));
        assert_eq!(declared_vision(r.provider), Some(true));
        assert!(key_required(r.provider));
        assert_eq!(key_account(r.provider), Some("openai"));

        cfg.agent_provider = ProviderId::Anthropic;
        let r = control_route(&cfg).unwrap();
        assert_eq!(r.provider, ProviderId::Anthropic);
        assert_eq!(r.model, default_model(ProviderId::Anthropic));
        assert_eq!(declared_vision(r.provider), Some(true));
        assert!(key_required(r.provider));
        assert_eq!(key_account(r.provider), Some("anthropic"));

        cfg.agent_provider = ProviderId::Ollama;
        let r = control_route(&cfg).unwrap();
        assert_eq!(r.provider, ProviderId::Ollama);
        assert_eq!(r.model, default_model(ProviderId::Ollama));
        assert_eq!(declared_vision(r.provider), None);
        assert!(!key_required(r.provider));
        assert_eq!(key_account(r.provider), None);
        assert!(route_destination(&r).local);
    }

    #[test]
    fn custom_requires_url_and_model_and_never_exposes_private_path_or_keys() {
        let mut cfg = Settings {
            agent_provider: ProviderId::Custom,
            ..Settings::default()
        };
        assert_eq!(control_route(&cfg).unwrap_err(), CHOOSE_MODEL);

        cfg.custom_url = "https://user:secret-key@example.org:8443/private/v1".into();
        assert_eq!(control_route(&cfg).unwrap_err(), CHOOSE_MODEL);

        cfg.agent_model = " local-coder ".into();
        let r = control_route(&cfg).unwrap();
        assert_eq!(r.model, "local-coder");
        assert_eq!(r.endpoint, cfg.custom_url);
        assert_eq!(declared_vision(r.provider), Some(false));
        assert!(!key_required(r.provider));
        assert_eq!(key_account(r.provider), Some("custom"));
        assert!(!route_destination(&r).local);

        let label = route_label(&r);
        assert_eq!(label, "Custom · local-coder · example.org:8443");
        assert!(!label.contains("secret-key"));
        assert!(!label.contains("/private"));
    }

    #[test]
    fn local_custom_endpoint_marks_destination_local() {
        let cfg = Settings {
            agent_provider: ProviderId::Custom,
            agent_model: "qwen2.5".into(),
            custom_url: "http://127.0.0.1:1234/v1".into(),
            ..Settings::default()
        };
        let r = control_route(&cfg).unwrap();
        assert!(route_destination(&r).local);
        assert_eq!(route_label(&r), "Custom · qwen2.5 · 127.0.0.1:1234");
    }
}
