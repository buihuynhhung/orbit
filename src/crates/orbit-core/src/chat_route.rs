//! In-memory Chat conversation routing and lifecycle rules (1.3.0 MS-01).
//! Pure logic: no OS, UI, persistence, credentials or network dependencies.
use crate::destination::{destination, Destination};
use crate::privacy::Route;
use crate::settings::{default_model, normalize_custom_url, valid_model, ProviderId, Settings};

/// Why a Chat route selection or resolution cannot proceed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    MissingEndpoint,
    InvalidEndpoint,
    MissingModel,
    InvalidModel,
    MissingOrigin,
}

/// Destination identity for a conversation, separate from the chosen model ID.
///
/// Captures provider, scheme, host, port and any Custom base path so two paths
/// on one approved host are treated as distinct destinations. The Custom base
/// path stays private to avoid exposing private URL paths in display labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointKey {
    provider: ProviderId,
    scheme: String,
    destination: Destination,
    port: u16,
    base_path: String,
}

impl EndpointKey {
    /// Resolve the destination endpoint for `provider` using `cfg`.
    /// Rejects missing or malformed Custom endpoints without falling back.
    pub fn from_settings(cfg: &Settings, provider: ProviderId) -> Result<Self, RouteError> {
        match provider {
            ProviderId::Anthropic | ProviderId::Gemini | ProviderId::Openai => Ok(Self {
                provider,
                scheme: "https".into(),
                destination: destination(provider, ""),
                port: 443,
                base_path: String::new(),
            }),
            ProviderId::Ollama => Ok(Self {
                provider,
                scheme: "http".into(),
                destination: destination(provider, ""),
                port: 11434,
                base_path: String::new(),
            }),
            ProviderId::Custom => Self::from_custom_url(&cfg.custom_url),
        }
    }

    fn from_custom_url(raw: &str) -> Result<Self, RouteError> {
        let normalized = normalize_custom_url(raw).map_err(|_| RouteError::InvalidEndpoint)?;
        if normalized.is_empty() {
            return Err(RouteError::MissingEndpoint);
        }
        let (scheme_raw, rest) = normalized
            .split_once("://")
            .ok_or(RouteError::InvalidEndpoint)?;
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(RouteError::InvalidEndpoint);
        }
        let (authority, path) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, ""),
        };
        if authority.is_empty() {
            return Err(RouteError::InvalidEndpoint);
        }
        let dest = destination(ProviderId::Custom, &normalized);
        if dest.host.is_empty() {
            return Err(RouteError::InvalidEndpoint);
        }
        let port = parse_port(&dest.host, &scheme).ok_or(RouteError::InvalidEndpoint)?;
        Ok(Self {
            provider: ProviderId::Custom,
            scheme,
            destination: dest,
            port,
            base_path: path.to_owned(),
        })
    }

    pub fn provider(&self) -> ProviderId {
        self.provider
    }

    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    pub fn destination(&self) -> &Destination {
        &self.destination
    }

    pub fn host(&self) -> &str {
        &self.destination.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_local(&self) -> bool {
        self.destination.local
    }

    /// Stable SHA-256 fingerprint of `(provider, scheme, host, port, base_path)`
    /// so saved conversations can detect endpoint or Custom path changes across
    /// restarts without persisting private URL paths in plaintext.
    pub fn fingerprint(&self) -> String {
        let provider = serde_json::to_value(self.provider)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let canonical = format!(
            "{provider}\0{}\0{}\0{}\0{}",
            self.scheme, self.destination.host, self.port, self.base_path
        );
        format!(
            "ep:{}",
            crate::chat_history::sha256_hex(canonical.as_bytes())
        )
    }
}

fn parse_port(host: &str, scheme: &str) -> Option<u16> {
    let explicit = if let Some(after_bracket) = host.strip_prefix('[') {
        let (_, tail) = after_bracket.split_once(']')?;
        tail.strip_prefix(':')
    } else {
        host.rsplit_once(':').map(|(_, p)| p)
    };
    match explicit {
        Some(raw) => {
            let port: u16 = raw.parse().ok()?;
            (port > 0).then_some(port)
        }
        None => Some(if scheme == "http" { 80 } else { 443 }),
    }
}

/// Whether full Chat follows global Settings or holds an explicit in-memory choice.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ChatSelection {
    #[default]
    FollowSettings,
    Explicit {
        provider: ProviderId,
        model: String,
    },
}

/// Effective Chat route resolved against a Settings snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRoute {
    pub endpoint: EndpointKey,
    pub model: String,
    pub is_override: bool,
}

impl ChatRoute {
    /// Build a Privacy Center `Route` for this Chat selection using global privacy settings.
    pub fn to_privacy_route(&self, cfg: &Settings) -> Route {
        Route::resolve_for(cfg, self.endpoint.provider(), &self.model)
    }
}

/// Result of changing the active Chat selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionOutcome {
    /// Same destination (or no prior turns): eligible history stays usable.
    SameDestination { route: ChatRoute },
    /// Destination changed after prior turns: earlier turns remain behind a boundary.
    DestinationChanged {
        from: EndpointKey,
        to: ChatRoute,
        local_to_remote: bool,
    },
}

/// Result of reconciling an open Chat session after Settings are saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsSync {
    Ready {
        route: ChatRoute,
    },
    DestinationChanged {
        from: EndpointKey,
        to: ChatRoute,
        local_to_remote: bool,
    },
    Unavailable {
        error: RouteError,
        origin: Option<EndpointKey>,
    },
}

/// Result of importing a completed Companion conversation into Chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionImport {
    Matched {
        route: ChatRoute,
    },
    DestinationChanged {
        from: EndpointKey,
        to: ChatRoute,
        local_to_remote: bool,
    },
    Unavailable {
        origin: EndpointKey,
        error: RouteError,
    },
}

/// Dispatch decision for the next Chat send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendPlan {
    Send {
        route: ChatRoute,
        include_history: bool,
    },
    /// Next request starts with empty context unless MS-05 explicitly approves transfer.
    BoundaryCrossed {
        from: EndpointKey,
        to: ChatRoute,
        local_to_remote: bool,
    },
}

/// In-memory routing and lifecycle state for full Chat.
/// Never persisted to settings, history, approvals or credentials.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConversationState {
    selection: ChatSelection,
    origin: Option<EndpointKey>,
    transfer_approved: bool,
}

impl ConversationState {
    /// First open, New chat or restart: follow global Settings with no origin or transfer permission.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset for New chat: return to global defaults and clear origin and transfer state.
    pub fn reset_new_chat(&mut self) {
        self.selection = ChatSelection::FollowSettings;
        self.origin = None;
        self.transfer_approved = false;
    }

    pub fn selection(&self) -> &ChatSelection {
        &self.selection
    }

    pub fn origin(&self) -> Option<&EndpointKey> {
        self.origin.as_ref()
    }

    pub fn transfer_approved(&self) -> bool {
        self.transfer_approved
    }

    /// Hide and reopen Chat: preserve the current selection and origin for this session.
    pub fn resolve(&self, cfg: &Settings) -> Result<ChatRoute, RouteError> {
        match &self.selection {
            ChatSelection::FollowSettings => resolve_route(cfg, cfg.provider, &cfg.model, false),
            ChatSelection::Explicit { provider, model } => {
                resolve_route(cfg, *provider, model, true)
            }
        }
    }

    /// Explicitly choose a provider and model for the current Chat conversation.
    /// Rejects malformed models or unavailable endpoints without mutating state.
    pub fn select(
        &mut self,
        cfg: &Settings,
        provider: ProviderId,
        model: &str,
    ) -> Result<SelectionOutcome, RouteError> {
        let model = normalize_selected_model(provider, model)?;
        let route = resolve_route(cfg, provider, &model, true)?;
        self.selection = ChatSelection::Explicit {
            provider,
            model: route.model.clone(),
        };
        self.transfer_approved = false;
        Ok(classify_transition(self.origin.as_ref(), route))
    }

    /// Return from an explicit override to following global Settings.
    pub fn follow_settings(&mut self, cfg: &Settings) -> Result<SelectionOutcome, RouteError> {
        let route = resolve_route(cfg, cfg.provider, &cfg.model, false)?;
        self.selection = ChatSelection::FollowSettings;
        self.transfer_approved = false;
        Ok(classify_transition(self.origin.as_ref(), route))
    }

    /// Reconcile in-memory Chat state after Settings are saved.
    ///
    /// - Following Settings refreshes to the new global default.
    /// - An explicit choice is preserved if still valid, and never silently
    ///   falls back to another provider or model when invalidated.
    /// - Existing conversation `origin` is never rewritten silently.
    pub fn on_settings_saved(&mut self, next_cfg: &Settings) -> SettingsSync {
        self.transfer_approved = false;
        match self.resolve(next_cfg) {
            Err(error) => SettingsSync::Unavailable {
                error,
                origin: self.origin.clone(),
            },
            Ok(route) => match self.origin.as_ref() {
                Some(from) if from != &route.endpoint => SettingsSync::DestinationChanged {
                    from: from.clone(),
                    local_to_remote: from.is_local() && !route.endpoint.is_local(),
                    to: route,
                },
                _ => SettingsSync::Ready { route },
            },
        }
    }

    /// Import a completed Companion conversation (`Continue in chat`).
    /// Preserves the imported origin and clears any unrelated Chat override.
    pub fn import_companion(
        &mut self,
        cfg: &Settings,
        imported_origin: EndpointKey,
    ) -> CompanionImport {
        self.selection = ChatSelection::FollowSettings;
        self.transfer_approved = false;
        self.origin = Some(imported_origin.clone());
        match self.resolve(cfg) {
            Err(error) => CompanionImport::Unavailable {
                origin: imported_origin,
                error,
            },
            Ok(route) if route.endpoint == imported_origin => CompanionImport::Matched { route },
            Ok(route) => CompanionImport::DestinationChanged {
                local_to_remote: imported_origin.is_local() && !route.endpoint.is_local(),
                from: imported_origin,
                to: route,
            },
        }
    }

    /// Decide whether the next send can include existing history or crosses a destination boundary.
    pub fn plan_send(&self, cfg: &Settings, has_history: bool) -> Result<SendPlan, RouteError> {
        let route = self.resolve(cfg)?;
        if !has_history {
            return Ok(SendPlan::Send {
                route,
                include_history: false,
            });
        }
        let Some(origin) = self.origin.as_ref() else {
            return Err(RouteError::MissingOrigin);
        };
        if origin == &route.endpoint {
            Ok(SendPlan::Send {
                route,
                include_history: true,
            })
        } else {
            Ok(SendPlan::BoundaryCrossed {
                from: origin.clone(),
                local_to_remote: origin.is_local() && !route.endpoint.is_local(),
                to: route,
            })
        }
    }

    /// Record the accepted endpoint once a turn starts a conversation (or a new destination context).
    pub fn commit_origin(&mut self, endpoint: EndpointKey) {
        self.origin = Some(endpoint);
        self.transfer_approved = false;
    }
}

fn normalize_selected_model(provider: ProviderId, raw: &str) -> Result<String, RouteError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        let fallback = default_model(provider);
        if fallback.is_empty() {
            return Err(RouteError::MissingModel);
        }
        return Ok(fallback.to_owned());
    }
    if !valid_model(trimmed) {
        return Err(RouteError::InvalidModel);
    }
    Ok(trimmed.to_owned())
}

fn resolve_route(
    cfg: &Settings,
    provider: ProviderId,
    raw_model: &str,
    is_override: bool,
) -> Result<ChatRoute, RouteError> {
    let endpoint = EndpointKey::from_settings(cfg, provider)?;
    let model = normalize_selected_model(provider, raw_model)?;
    Ok(ChatRoute {
        endpoint,
        model,
        is_override,
    })
}

fn classify_transition(origin: Option<&EndpointKey>, route: ChatRoute) -> SelectionOutcome {
    match origin {
        Some(from) if from != &route.endpoint => SelectionOutcome::DestinationChanged {
            from: from.clone(),
            local_to_remote: from.is_local() && !route.endpoint.is_local(),
            to: route,
        },
        _ => SelectionOutcome::SameDestination { route },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::action_route;

    fn custom_settings(url: &str, model: &str) -> Settings {
        Settings {
            provider: ProviderId::Custom,
            custom_url: url.into(),
            model: model.into(),
            ..Default::default()
        }
    }

    #[test]
    fn ms01_endpoint_identity_separates_scheme_host_port_path_and_model() {
        let a = EndpointKey::from_settings(
            &custom_settings("http://127.0.0.1:18080/v1", "model-a"),
            ProviderId::Custom,
        )
        .unwrap();
        let same_trailing = EndpointKey::from_settings(
            &custom_settings("http://127.0.0.1:18080/v1/", "model-b"),
            ProviderId::Custom,
        )
        .unwrap();
        let same_suffix = EndpointKey::from_settings(
            &custom_settings("http://127.0.0.1:18080/v1/chat/completions", "model-b"),
            ProviderId::Custom,
        )
        .unwrap();
        let diff_scheme = EndpointKey::from_settings(
            &custom_settings("https://127.0.0.1:18080/v1", "model-a"),
            ProviderId::Custom,
        )
        .unwrap();
        let diff_host = EndpointKey::from_settings(
            &custom_settings("http://localhost:18080/v1", "model-a"),
            ProviderId::Custom,
        )
        .unwrap();
        let diff_port = EndpointKey::from_settings(
            &custom_settings("http://127.0.0.1:18081/v1", "model-a"),
            ProviderId::Custom,
        )
        .unwrap();
        let diff_path = EndpointKey::from_settings(
            &custom_settings("http://127.0.0.1:18080/v2", "model-a"),
            ProviderId::Custom,
        )
        .unwrap();

        assert_eq!(a, same_trailing);
        assert_eq!(a, same_suffix);
        assert_ne!(a, diff_scheme);
        assert_ne!(a, diff_host);
        assert_ne!(a, diff_port);
        assert_ne!(a, diff_path);
        // Same approved host, different base paths must still differ.
        assert_eq!(a.host(), diff_path.host());
        assert!(a.is_local());
        assert_eq!(a.port(), 18080);
    }

    #[test]
    fn ms01_lifecycle_open_reopen_model_change_destination_change_and_new_chat() {
        let cfg = Settings {
            provider: ProviderId::Ollama,
            model: "qwen3.5:4b".into(),
            ..Default::default()
        };
        let mut state = ConversationState::new();
        assert_eq!(state.selection(), &ChatSelection::FollowSettings);
        assert!(state.origin().is_none());

        // First open sends with global default.
        let plan = state.plan_send(&cfg, false).unwrap();
        let SendPlan::Send {
            route,
            include_history,
        } = plan
        else {
            panic!("expected direct send");
        };
        assert!(!include_history);
        assert!(!route.is_override);
        assert_eq!(route.model, "qwen3.5:4b");
        state.commit_origin(route.endpoint.clone());

        // Same destination, different model keeps eligible history.
        let outcome = state
            .select(&cfg, ProviderId::Ollama, "llama3.2:latest")
            .unwrap();
        let SelectionOutcome::SameDestination { route: model_route } = outcome else {
            panic!("expected same destination");
        };
        assert!(model_route.is_override);
        assert_eq!(model_route.model, "llama3.2:latest");
        assert!(matches!(
            state.plan_send(&cfg, true).unwrap(),
            SendPlan::Send {
                include_history: true,
                ..
            }
        ));

        // Hide and reopen preserves explicit selection and origin.
        let reopened = state.resolve(&cfg).unwrap();
        assert_eq!(reopened, model_route);
        assert_eq!(state.origin(), Some(&route.endpoint));

        // Change provider (local Ollama -> remote OpenAI) crosses destination boundary.
        let switched = state
            .select(&cfg, ProviderId::Openai, "gpt-6-luna")
            .unwrap();
        let SelectionOutcome::DestinationChanged {
            from,
            to,
            local_to_remote,
        } = switched
        else {
            panic!("expected destination boundary");
        };
        assert_eq!(from, route.endpoint);
        assert_eq!(to.endpoint.provider(), ProviderId::Openai);
        assert!(local_to_remote);
        assert!(matches!(
            state.plan_send(&cfg, true).unwrap(),
            SendPlan::BoundaryCrossed {
                local_to_remote: true,
                ..
            }
        ));

        // New chat clears override, origin and transfer permission.
        state.reset_new_chat();
        assert_eq!(state.selection(), &ChatSelection::FollowSettings);
        assert!(state.origin().is_none());
        assert!(!state.transfer_approved());
        let after_new = state.resolve(&cfg).unwrap();
        assert_eq!(after_new.endpoint.provider(), ProviderId::Ollama);
        assert_eq!(after_new.model, "qwen3.5:4b");
    }

    #[test]
    fn ms01_settings_save_refreshes_default_preserves_valid_override_and_flags_changed_origin() {
        let cfg = custom_settings("http://127.0.0.1:18080/v1", "mock/fast");

        // Case 1: Following Settings refreshes and flags boundary when destination changes.
        let mut following = ConversationState::new();
        let initial = following.resolve(&cfg).unwrap();
        following.commit_origin(initial.endpoint.clone());

        let next_same_dest = custom_settings("http://127.0.0.1:18080/v1", "mock/smart");
        assert!(matches!(
            following.on_settings_saved(&next_same_dest),
            SettingsSync::Ready { route } if route.model == "mock/smart" && !route.is_override
        ));

        let next_diff_path = custom_settings("http://127.0.0.1:18080/v2", "mock/smart");
        assert!(matches!(
            following.on_settings_saved(&next_diff_path),
            SettingsSync::DestinationChanged {
                local_to_remote: false,
                ..
            }
        ));
        // Origin of earlier messages is never silently rewritten.
        assert_eq!(following.origin(), Some(&initial.endpoint));

        // Case 2: Valid explicit override survives unrelated global provider change.
        let mut explicit = ConversationState::new();
        explicit
            .select(&cfg, ProviderId::Anthropic, "claude-haiku-5-5")
            .unwrap();
        let anthropic_ep = explicit.resolve(&cfg).unwrap().endpoint;
        explicit.commit_origin(anthropic_ep.clone());

        let mut next_global = cfg.clone();
        next_global.provider = ProviderId::Gemini;
        next_global.model = "gemini-flash-lite-latest".into();
        let sync = explicit.on_settings_saved(&next_global);
        let SettingsSync::Ready { route } = sync else {
            panic!("expected explicit override to stay ready");
        };
        assert!(route.is_override);
        assert_eq!(route.endpoint, anthropic_ep);
        assert_eq!(route.model, "claude-haiku-5-5");

        // Case 3: Removing Custom URL invalidates explicit Custom override without silent fallback.
        let mut custom_explicit = ConversationState::new();
        custom_explicit
            .select(&cfg, ProviderId::Custom, "mock/fast")
            .unwrap();
        let mut cleared = cfg.clone();
        cleared.custom_url.clear();
        assert!(matches!(
            custom_explicit.on_settings_saved(&cleared),
            SettingsSync::Unavailable {
                error: RouteError::MissingEndpoint,
                ..
            }
        ));
        assert_eq!(
            custom_explicit.selection(),
            &ChatSelection::Explicit {
                provider: ProviderId::Custom,
                model: "mock/fast".into(),
            }
        );
    }

    #[test]
    fn ms01_companion_handoff_preserves_origin_and_never_inherits_unrelated_chat_override() {
        let cfg = Settings {
            provider: ProviderId::Gemini,
            model: "gemini-flash-lite-latest".into(),
            ..Default::default()
        };
        let mut state = ConversationState::new();
        // Chat had an unrelated OpenAI override before Continue in chat.
        state
            .select(&cfg, ProviderId::Openai, "gpt-6-luna")
            .unwrap();

        let matching_origin = EndpointKey::from_settings(&cfg, ProviderId::Gemini).unwrap();
        let matched = state.import_companion(&cfg, matching_origin.clone());
        let CompanionImport::Matched { route } = matched else {
            panic!("expected matched companion import");
        };
        assert!(!route.is_override);
        assert_eq!(route.endpoint, matching_origin);
        assert_eq!(state.selection(), &ChatSelection::FollowSettings);
        assert_eq!(state.origin(), Some(&matching_origin));

        // Different origin (e.g. Companion ran on Ollama, Settings now point to Gemini).
        let ollama_origin = EndpointKey::from_settings(&cfg, ProviderId::Ollama).unwrap();
        let crossed = state.import_companion(&cfg, ollama_origin.clone());
        let CompanionImport::DestinationChanged {
            from,
            to,
            local_to_remote,
        } = crossed
        else {
            panic!("expected boundary on mismatched companion origin");
        };
        assert_eq!(from, ollama_origin);
        assert_eq!(to.endpoint.provider(), ProviderId::Gemini);
        assert!(local_to_remote);
        assert_eq!(state.origin(), Some(&ollama_origin));
        assert!(matches!(
            state.plan_send(&cfg, true).unwrap(),
            SendPlan::BoundaryCrossed {
                local_to_remote: true,
                ..
            }
        ));
    }

    #[test]
    fn ms01_rejects_malformed_or_unavailable_selections_and_leaves_settings_and_actions_intact() {
        let mut cfg = Settings {
            provider: ProviderId::Gemini,
            model: "gemini-flash-lite-latest".into(),
            ..Default::default()
        };
        cfg.builtin_overrides
            .entry("fix".into())
            .or_default()
            .provider = Some("ollama".into());
        let cfg_before = cfg.clone();

        let mut state = ConversationState::new();
        // Custom without URL is rejected and does not mutate state.
        assert_eq!(
            state.select(&cfg, ProviderId::Custom, "mock/fast"),
            Err(RouteError::MissingEndpoint)
        );
        assert_eq!(state.selection(), &ChatSelection::FollowSettings);

        // Malformed URL or embedded credentials are rejected.
        let bad_url = custom_settings("http://user:secret@example.com/v1", "m");
        assert_eq!(
            EndpointKey::from_settings(&bad_url, ProviderId::Custom),
            Err(RouteError::InvalidEndpoint)
        );
        let zero_port = custom_settings("http://127.0.0.1:0/v1", "m");
        assert_eq!(
            EndpointKey::from_settings(&zero_port, ProviderId::Custom),
            Err(RouteError::InvalidEndpoint)
        );

        // Malformed model IDs are rejected without mutating state.
        assert_eq!(
            state.select(&cfg, ProviderId::Openai, "bad model with spaces"),
            Err(RouteError::InvalidModel)
        );
        assert_eq!(
            state.select(&cfg, ProviderId::Openai, "bad\nmodel"),
            Err(RouteError::InvalidModel)
        );
        assert_eq!(state.selection(), &ChatSelection::FollowSettings);

        // Custom with URL but empty model is rejected.
        let no_model_custom = custom_settings("http://127.0.0.1:18080/v1", "");
        assert_eq!(
            state.select(&no_model_custom, ProviderId::Custom, ""),
            Err(RouteError::MissingModel)
        );

        // History with no recorded origin is refused.
        assert_eq!(state.plan_send(&cfg, true), Err(RouteError::MissingOrigin));

        // Global settings, action overrides and privacy routes stay untouched.
        let selected = state
            .select(&cfg, ProviderId::Openai, "gpt-6-luna")
            .unwrap();
        let SelectionOutcome::SameDestination { route } = selected else {
            panic!("expected same destination before first turn");
        };
        let privacy_route = route.to_privacy_route(&cfg);
        assert_eq!(privacy_route.provider, ProviderId::Openai);
        assert_eq!(privacy_route.model, "gpt-6-luna");
        assert_eq!(cfg, cfg_before);
        assert_eq!(action_route(&cfg, "fix").0, ProviderId::Ollama);
        assert_eq!(Route::resolve(&cfg, None).provider, ProviderId::Gemini);
    }

    #[test]
    fn ms01_follow_settings_returns_to_default_and_respects_origin_boundary() {
        let cfg = Settings {
            provider: ProviderId::Ollama,
            model: "qwen3.5:4b".into(),
            ..Default::default()
        };
        let mut state = ConversationState::new();
        let openai = state
            .select(&cfg, ProviderId::Openai, "gpt-6-luna")
            .unwrap();
        let SelectionOutcome::SameDestination { route } = openai else {
            panic!("expected initial selection");
        };
        state.commit_origin(route.endpoint.clone());

        let back = state.follow_settings(&cfg).unwrap();
        let SelectionOutcome::DestinationChanged {
            from,
            to,
            local_to_remote,
        } = back
        else {
            panic!("expected boundary returning from OpenAI to Ollama");
        };
        assert_eq!(from, route.endpoint);
        assert_eq!(to.endpoint.provider(), ProviderId::Ollama);
        assert!(!to.is_override);
        assert!(!local_to_remote);
    }
}
