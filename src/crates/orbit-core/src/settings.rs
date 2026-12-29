//! Settings: shape, defaults, validation and migration. Ported from `settings-schema.ts`.
//! Validation reads a `serde_json::Value` so it behaves like Orbit's on loosely typed files.
use crate::actions::{
    default_prompt, is_builtin, ActionKind, BuiltinOverride, BuiltinOverrides, CustomAction,
    RewriteTone, BUILTIN, MAX_CUSTOM_ACTIONS, MAX_RING_ACTIONS, MAX_SUB_ACTIONS, MAX_SUB_TOTAL,
};
use crate::profiles::ContextProfiles;
use crate::recognition::{is_allowed_model_id, RecognitionChoice, DEFAULT_MODEL_ID};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Anthropic,
    Gemini,
    Openai,
    Ollama,
    Custom,
}

pub struct ProviderInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub default_model: &'static str,
    pub keyless: bool,
}

pub const PROVIDERS: [ProviderInfo; 5] = [
    ProviderInfo {
        id: "anthropic",
        label: "Anthropic",
        default_model: "claude-haiku-5-5",
        keyless: false,
    },
    ProviderInfo {
        id: "gemini",
        label: "Google Gemini",
        default_model: "gemini-flash-lite-latest",
        keyless: false,
    },
    ProviderInfo {
        id: "openai",
        label: "OpenAI",
        default_model: "gpt-6-luna",
        keyless: false,
    },
    ProviderInfo {
        id: "ollama",
        label: "Ollama (local)",
        default_model: "qwen3.5:4b",
        keyless: true,
    },
    ProviderInfo {
        id: "custom",
        label: "Custom",
        default_model: "",
        keyless: false,
    },
];

pub fn default_model(provider: ProviderId) -> &'static str {
    let id = serde_json::to_value(provider)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.default_model)
        .unwrap_or("")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TtsProvider {
    Openai,
    Gemini,
    System,
    Elevenlabs,
    Fishaudio,
    Vieneu,
}

impl TtsProvider {
    pub fn key_name(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Gemini => "gemini",
            Self::System => "system",
            Self::Elevenlabs => "elevenlabs",
            Self::Fishaudio => "fishaudio",
            Self::Vieneu => "vieneu",
        }
    }

    pub fn from_key_name(name: &str) -> Option<Self> {
        match name {
            "openai" => Some(Self::Openai),
            "gemini" => Some(Self::Gemini),
            "system" => Some(Self::System),
            "elevenlabs" => Some(Self::Elevenlabs),
            "fishaudio" => Some(Self::Fishaudio),
            "vieneu" => Some(Self::Vieneu),
            _ => None,
        }
    }

    pub fn secret_account(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            other => Some(other.key_name()),
        }
    }
}

pub fn valid_tts_voice_id(provider: TtsProvider, voice: &str) -> bool {
    if voice.is_empty() {
        return true;
    }
    if len16(voice) > 120 || voice.chars().any(|c| c <= '\u{1f}') {
        return false;
    }
    if matches!(
        provider,
        TtsProvider::Elevenlabs | TtsProvider::Fishaudio | TtsProvider::Vieneu
    ) && (voice != voice.trim() || voice.contains(['/', '\\', '?', '#', '&', '%', '\r', '\n']))
    {
        return false;
    }
    true
}

pub fn effective_tts_voice(cfg: &Settings) -> String {
    cfg.tts_voices
        .get(cfg.tts_provider.key_name())
        .filter(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| cfg.voice.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuStyle {
    Ring,
    List,
    Arc,
    Dock,
}

pub const OLLAMA_KEEP_ALIVE: [&str; 4] = ["", "0", "15m", "1h"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PopupTextAlign {
    Start,
    Right,
    Left,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PopupTextDir {
    Auto,
    Rtl,
    Ltr,
}

pub const MIN_POPUP_FONT_SIZE: u8 = 12;
pub const MAX_POPUP_FONT_SIZE: u8 = 24;
pub const DEFAULT_POPUP_FONT_SIZE: u8 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MouseTrigger {
    Off,
    AltRight,
    CtrlRight,
    Middle,
    /// Hold the right button; a short right click still reaches the app.
    RightHold,
}

pub const MAX_AUTO_CLOSE_SECONDS: i64 = 120;
/// How long the right button is held before the menu opens (#105). Below 150 ms a plain right click opens it by mistake.
pub const MIN_HOLD_MS: u16 = 150;
pub const MAX_HOLD_MS: u16 = 600;
pub const DEFAULT_HOLD_MS: u16 = 350;
/// Menu size in percent (#133): the same menu looks big on one screen and small on another.
pub const MIN_MENU_SCALE: u16 = 70;
pub const MAX_MENU_SCALE: u16 = 150;
pub const DEFAULT_MENU_SCALE: u16 = 100;
/// Result card size the user dragged it to (#142), in logical pixels without the shadow margin; 0 means it fits its text.
pub const MIN_POPUP_WIDTH: u16 = 280;
pub const MAX_POPUP_WIDTH: u16 = 1600;
pub const MIN_POPUP_HEIGHT: u16 = 120;
pub const MAX_POPUP_HEIGHT: u16 = 1400;

fn default_chat_history_retention_days() -> u16 {
    crate::chat_history::CHAT_HISTORY_DEFAULT_RETENTION_DAYS
}

fn default_stt_model_id() -> String {
    DEFAULT_MODEL_ID.into()
}

fn default_agent_provider() -> ProviderId {
    ProviderId::Gemini
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub language: String,
    pub ui_language: String,
    pub shortcut: String,
    pub provider: ProviderId,
    pub model: String,
    /// Base address of an OpenAI-compatible server for the Custom provider, for example `http://localhost:1234/v1`.
    pub custom_url: String,
    /// How long Ollama keeps the model loaded after an answer; empty is Ollama's own default.
    pub ollama_keep_alive: String,
    pub auto_start: bool,
    pub speak_shortcut: String,
    pub translate_shortcut: String,
    #[serde(default)]
    pub stt_provider: RecognitionChoice,
    #[serde(default = "default_stt_model_id")]
    pub stt_model_id: String,
    pub tts_provider: TtsProvider,
    pub voice: String,
    #[serde(default)]
    pub tts_voices: BTreeMap<String, String>,
    pub rate: f64,
    pub history: bool,
    /// Opt-in local conversation history (1.4.0, separate from action `history`). Off by default.
    #[serde(default)]
    pub chat_history: bool,
    /// Retention days for unpinned saved conversations (`7`, `30`, `90`, or `0` = keep until deleted).
    #[serde(default = "default_chat_history_retention_days")]
    pub chat_history_retention_days: u16,
    pub custom_actions: Vec<CustomAction>,
    pub builtin_overrides: BuiltinOverrides,
    #[serde(default)]
    pub context_profiles: ContextProfiles,
    #[serde(default)]
    pub mcp: crate::mcp::McpSettings,
    pub theme: Theme,
    pub popup_follow_pointer: bool,
    pub popup_auto_close_seconds: i64,
    pub menu_style: MenuStyle,
    #[serde(default)]
    pub smart_ring: bool,
    pub check_updates: bool,
    pub rewrite_tone: RewriteTone,
    pub highlight_pointer: bool,
    pub save_screenshots: bool,
    pub voice_commands: bool,
    pub voice_shortcut: String,
    pub chat_shortcut: String,
    pub voice_read_answer: bool,
    pub agent_shortcut: String,
    pub agent_control: bool,
    #[serde(default = "default_agent_provider")]
    pub agent_provider: ProviderId,
    #[serde(default)]
    pub agent_model: String,
    pub popup_font_size: u8,
    pub popup_text_align: PopupTextAlign,
    pub popup_text_dir: PopupTextDir,
    pub selection_button: bool,
    pub mouse_trigger: MouseTrigger,
    pub hold_ms: u16,
    /// Hold right button only: letting go runs the action under the pointer, anywhere else closes the menu (#124).
    pub hold_release: bool,
    pub menu_scale: u16,
    pub popup_width: u16,
    pub popup_height: u16,
    /// Fork: the character in a corner of the screen.
    pub companion: bool,
    pub companion_skin: String,
    pub companion_size: u16,
    /// Where the user dropped the companion (physical pixels); `companion::AUTO` until it is moved.
    pub companion_x: i32,
    pub companion_y: i32,
    /// Fork: tell the model the app and window in front, and offer the screen to the chat. Off by default: window titles
    /// can name files, mails or sites, so the user turns it on after a notice.
    pub share_context: bool,
    #[serde(default)]
    pub request_preview: crate::privacy::PreviewMode,
    #[serde(default)]
    pub excluded_apps: Vec<String>,
    /// Fork: a command in a companion panel answer is typed and run (Enter pressed) without the user's click. Off by default;
    /// risky commands (`companion::risky_command`) always wait for the click and are never run with Enter.
    pub companion_auto_run: bool,
    /// Fork (FK-10): each companion panel question carries a picture of the window the user is in. Off by default; turned
    /// on after a notice. Never with a password box in focus.
    pub companion_see_window: bool,
    /// Fork (FK-10 step 5): opens the companion's panel over the app in front, without the mouse.
    pub companion_shortcut: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "English".into(),
            ui_language: "system".into(),
            shortcut: "Control+Alt+Space".into(),
            provider: ProviderId::Gemini,
            model: String::new(),
            custom_url: String::new(),
            ollama_keep_alive: String::new(),
            auto_start: false,
            speak_shortcut: "Control+Alt+R".into(),
            translate_shortcut: "Control+Alt+T".into(),
            stt_provider: RecognitionChoice::Gemini,
            stt_model_id: default_stt_model_id(),
            tts_provider: TtsProvider::Gemini,
            voice: String::new(),
            tts_voices: BTreeMap::new(),
            rate: 1.0,
            history: false,
            chat_history: false,
            chat_history_retention_days: crate::chat_history::CHAT_HISTORY_DEFAULT_RETENTION_DAYS,
            custom_actions: vec![],
            builtin_overrides: BuiltinOverrides::new(),
            context_profiles: ContextProfiles::default(),
            mcp: crate::mcp::McpSettings::default(),
            theme: Theme::System,
            popup_follow_pointer: true,
            popup_auto_close_seconds: 10,
            menu_style: MenuStyle::Ring,
            smart_ring: false,
            check_updates: true,
            rewrite_tone: RewriteTone::Default,
            highlight_pointer: true,
            save_screenshots: false,
            voice_commands: false,
            voice_shortcut: "Control+Alt+M".into(),
            chat_shortcut: "Alt+Q".into(),
            voice_read_answer: false,
            agent_shortcut: "Control+Alt+A".into(),
            agent_control: false,
            agent_provider: default_agent_provider(),
            agent_model: String::new(),
            popup_font_size: DEFAULT_POPUP_FONT_SIZE,
            popup_text_align: PopupTextAlign::Start,
            popup_text_dir: PopupTextDir::Auto,
            selection_button: false,
            mouse_trigger: MouseTrigger::Off,
            hold_ms: DEFAULT_HOLD_MS,
            hold_release: false,
            menu_scale: DEFAULT_MENU_SCALE,
            popup_width: 0,
            popup_height: 0,
            companion: false,
            companion_skin: crate::companion::DEFAULT_SKIN.into(),
            companion_size: crate::companion::DEFAULT_SIZE,
            companion_x: crate::companion::AUTO,
            companion_y: crate::companion::AUTO,
            share_context: false,
            request_preview: crate::privacy::PreviewMode::Standard,
            excluded_apps: Vec::new(),
            companion_auto_run: false,
            companion_see_window: false,
            companion_shortcut: "Alt+Shift+Space".into(),
        }
    }
}

const FALLBACK_SPEAK: &str = "Control+Alt+Shift+R";
const FALLBACK_TRANSLATE: &str = "Control+Alt+Shift+T";
const FALLBACK_VOICE: &str = "Control+Alt+Shift+M";
const FALLBACK_AGENT: &str = "Control+Alt+Shift+A";
const FALLBACK_CHAT: &str = "Alt+Shift+Q";
const FALLBACK_COMPANION: &str = "Control+Alt+Shift+Space";

/// The key a shortcut moves to when its default is taken: by another of Orbit's own shortcuts (`migrate_settings`), or
/// on Linux by the desktop (Ubuntu opens a terminal with Ctrl+Alt+T). `None` for the ring, which has no fallback.
pub fn fallback_shortcut(role: &str) -> Option<&'static str> {
    Some(match role {
        "speak" => FALLBACK_SPEAK,
        "translate" => FALLBACK_TRANSLATE,
        "voice" => FALLBACK_VOICE,
        "agent" => FALLBACK_AGENT,
        "chat" => FALLBACK_CHAT,
        "companion" => FALLBACK_COMPANION,
        _ => return None,
    })
}

struct Re {
    key: Regex,
    fkey: Regex,
    language: Regex,
    model: Regex,
    custom_url: Regex,
    action_id: Regex,
}

fn re() -> &'static Re {
    static R: OnceLock<Re> = OnceLock::new();
    R.get_or_init(|| Re {
        key: Regex::new(r"^(?:[A-Z0-9]|F(?:[1-9]|1\d|2[0-4])|Space|Tab|Backspace|Delete|Insert|Home|End|PageUp|PageDown|Up|Down|Left|Right|[`\-=\[\];',./\\])$").unwrap(),
        fkey: Regex::new(r"^F(?:[1-9]|1\d|2[0-4])$").unwrap(),
        language: Regex::new(r"^[\p{L}\p{M} \-()]{2,40}$").unwrap(),
        model: Regex::new(r"^[A-Za-z0-9._:/@+~\-]{1,200}$").unwrap(),
        custom_url: Regex::new(r"^https?://(?:\[[0-9A-Fa-f:.]+\]|[A-Za-z0-9](?:[A-Za-z0-9.\-]*[A-Za-z0-9])?)(?::\d{1,5})?(?:/[A-Za-z0-9._~%\-/]*)?$").unwrap(),
        action_id: Regex::new(r"^[a-z0-9][a-z0-9-]{0,31}$").unwrap(),
    })
}

const MODIFIERS: [&str; 6] = ["Control", "Ctrl", "Alt", "Shift", "Super", "Meta"];
const STRONG: [&str; 5] = ["Control", "Ctrl", "Alt", "Super", "Meta"];

pub fn normalize_accelerator(s: &str) -> String {
    let mut parts: Vec<&str> = s.split('+').collect();
    let key = parts.pop().unwrap_or("").to_uppercase();
    let mut mods: Vec<String> = parts
        .iter()
        .map(|m| match *m {
            "Ctrl" => "Control".to_string(),
            "Meta" => "Super".to_string(),
            o => o.to_string(),
        })
        .map(|m| m.to_uppercase())
        .collect();
    mods.sort();
    mods.push(key);
    mods.join("+")
}

fn popup_chords() -> [String; 5] {
    [
        "Control+Alt+C",
        "Control+Alt+D",
        "Control+Alt+F",
        "Control+Alt+S",
        "Control+Alt+V",
    ]
    .map(normalize_accelerator)
}

pub fn is_accelerator(s: &str) -> bool {
    let parts: Vec<&str> = s.split('+').collect();
    if parts.len() < 2 {
        return false;
    }
    let key = parts[parts.len() - 1];
    let mods = &parts[..parts.len() - 1];
    if !re().key.is_match(key) {
        return false;
    }
    let uniq: HashSet<&&str> = mods.iter().collect();
    if uniq.len() != mods.len() {
        return false;
    }
    if !mods.iter().all(|m| MODIFIERS.contains(m)) {
        return false;
    }
    mods.iter().any(|m| STRONG.contains(m))
}

/// The chat shortcut may also be one function key (F1 to F24). Letters and digits alone are never allowed.
pub fn is_chat_accelerator(s: &str) -> bool {
    re().fkey.is_match(s) || is_accelerator(s)
}

fn is_ctrl(c: char) -> bool {
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

fn str_trim(v: Option<&Value>) -> String {
    v.and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn provider_known(id: &str) -> bool {
    PROVIDERS.iter().any(|p| p.id == id)
}

/// The provider/model a given action runs with: its own choice, else the global one.
pub fn action_route(cfg: &Settings, action_id: &str) -> (ProviderId, String) {
    let own = cfg
        .custom_actions
        .iter()
        .find(|c| c.id == action_id)
        .map(|c| (c.provider.clone(), c.model.clone()))
        .or_else(|| {
            cfg.builtin_overrides
                .get(action_id)
                .map(|b| (b.provider.clone(), b.model.clone()))
        });
    let (p, m) = own.unwrap_or((None, None));
    let provider = p
        .and_then(|p| serde_json::from_value::<ProviderId>(Value::String(p)).ok())
        .unwrap_or(cfg.provider);
    // A model name belongs to one provider: switching provider without naming a model means that provider's default.
    let model = m.unwrap_or_else(|| {
        if provider == cfg.provider {
            cfg.model.clone()
        } else {
            String::new()
        }
    });
    (provider, model)
}

/// Effective destinations for text not yet captured or pasted.
#[derive(Debug, PartialEq, Eq)]
pub enum SpeechRoute {
    Read {
        playback: TtsProvider,
        translation: Option<(ProviderId, String, Option<String>)>,
    },
    Voice {
        provider: ProviderId,
        model: String,
        url: Option<String>,
        playback: Option<TtsProvider>,
    },
}

impl SpeechRoute {
    pub fn read(cfg: &Settings, translate: bool) -> Self {
        Self::Read {
            playback: cfg.tts_provider,
            translation: translate.then(|| {
                let (provider, model) = action_route(cfg, "translate");
                let url = (provider == ProviderId::Custom).then(|| cfg.custom_url.clone());
                (provider, model, url)
            }),
        }
    }

    pub fn voice(cfg: &Settings) -> Self {
        Self::Voice {
            provider: cfg.provider,
            model: cfg.model.clone(),
            url: (cfg.provider == ProviderId::Custom).then(|| cfg.custom_url.clone()),
            playback: cfg.voice_read_answer.then_some(cfg.tts_provider),
        }
    }

    pub fn matches(&self, current: &Settings) -> bool {
        match self {
            Self::Read { translation, .. } => self == &Self::read(current, translation.is_some()),
            Self::Voice {
                provider,
                model,
                url,
                playback,
            } => {
                *provider == current.provider
                    && *model == current.model
                    && url.as_ref().is_none_or(|v| v == &current.custom_url)
                    && playback
                        .is_none_or(|p| !current.voice_read_answer || p == current.tts_provider)
            }
        }
    }
}

/// Optional per-action provider/model; empty strings mean "use the global one" and are dropped.
fn validate_route(o: &Map<String, Value>) -> Result<(Option<String>, Option<String>), String> {
    let mut provider = None;
    let mut model = None;
    if let Some(p) = o.get("provider") {
        if p.as_str() != Some("") {
            match p.as_str() {
                Some(s) if provider_known(s) => provider = Some(s.to_string()),
                _ => return Err("Unknown provider.".into()),
            }
        }
    }
    if let Some(m) = o.get("model") {
        let m = m.as_str().map(str::trim).unwrap_or("");
        if !m.is_empty() && !re().model.is_match(m) {
            return Err("Model name has invalid characters.".into());
        }
        if !m.is_empty() {
            model = Some(m.to_string());
        }
    }
    Ok((provider, model))
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn validate_custom_actions(input: Option<&Value>) -> Result<Vec<CustomAction>, String> {
    let Some(input) = input else {
        return Ok(vec![]);
    };
    let Some(arr) = input.as_array() else {
        return Err("Custom actions must be a list.".into());
    };
    if arr.len() > MAX_CUSTOM_ACTIONS + MAX_SUB_TOTAL {
        return Err(format!("At most {MAX_CUSTOM_ACTIONS} custom actions."));
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    let empty = Map::new();
    for raw in arr {
        let o = raw.as_object().unwrap_or(&empty);
        let id = o.get("id").and_then(Value::as_str).unwrap_or("");
        let label = str_trim(o.get("label"));
        let prompt = str_trim(o.get("prompt"));
        if !re().action_id.is_match(id) || is_builtin(id) {
            return Err("Custom action has an invalid id.".into());
        }
        if !seen.insert(id.to_string()) {
            return Err("Custom action ids must be unique.".into());
        }
        if label.is_empty() || len16(&label) > 20 || label.chars().any(is_ctrl) {
            return Err("Action name must be 1-20 characters.".into());
        }
        let kind = match o.get("kind").and_then(Value::as_str) {
            None | Some("prompt") => ActionKind::Prompt,
            Some("website") => ActionKind::Website,
            Some("app") => ActionKind::App,
            Some("keys") => ActionKind::Keys,
            Some(_) => return Err("Custom action has an invalid type.".into()),
        };
        let prompt = match kind {
            ActionKind::Prompt => prompt,
            ActionKind::Website => {
                website(&prompt).ok_or("Enter a website address that starts with https://")?
            }
            ActionKind::App => {
                program(&prompt).ok_or("Enter the full path of the program to run.")?
            }
            ActionKind::Keys => crate::agent::user_combo(&prompt)
                .ok_or("Enter keys such as Ctrl+Shift+T or Win+D.")?,
        };
        if prompt.is_empty()
            || len16(&prompt) > 500
            || prompt
                .chars()
                .any(|c| is_ctrl(c) && !matches!(c, '\t' | '\n' | '\r'))
        {
            return Err("Action prompt must be 1-500 characters.".into());
        }
        // A website or program never reaches a model, so it keeps no route.
        let (provider, model) = match kind {
            ActionKind::Prompt => validate_route(o)?,
            _ => (None, None),
        };
        // No icon, or the type's own, is stored as none so it follows a later change of type.
        let icon = match o.get("icon") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_str() {
                Some(i) if i == crate::icons::default_icon(kind) => None,
                Some(i) if crate::icons::svg(i).is_some() => Some(i.to_string()),
                _ => return Err("Action icon is not valid.".into()),
            },
        };
        out.push(CustomAction {
            id: id.into(),
            label,
            prompt,
            kind,
            provider,
            model,
            icon,
            parent: o
                .get("parent")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
                .map(str::to_string),
        });
    }
    check_parents(&out)?;
    Ok(out)
}

/// #133: at most 12 own actions on the menu (#149: the visible total is checked with the built-ins); sub-options sit under a built-in or a top-level custom action, one level deep.
fn check_parents(list: &[CustomAction]) -> Result<(), String> {
    let top: Vec<&str> = list
        .iter()
        .filter(|c| c.parent.is_none())
        .map(|c| c.id.as_str())
        .collect();
    if top.len() > MAX_CUSTOM_ACTIONS {
        return Err(format!("At most {MAX_CUSTOM_ACTIONS} custom actions."));
    }
    let subs: Vec<&str> = list.iter().filter_map(|c| c.parent.as_deref()).collect();
    if subs.len() > MAX_SUB_TOTAL {
        return Err(format!("At most {MAX_SUB_TOTAL} sub-actions."));
    }
    for p in &subs {
        if !is_builtin(p) && !top.contains(p) {
            return Err("Sub-action is under an action that does not exist.".into());
        }
        if subs.iter().filter(|q| *q == p).count() > MAX_SUB_ACTIONS {
            return Err(format!(
                "At most {MAX_SUB_ACTIONS} sub-actions under one action."
            ));
        }
    }
    Ok(())
}

/// An https address as typed; a bare name such as `example.com` gets `https://`. Any other scheme is refused.
pub fn website(s: &str) -> Option<String> {
    let url = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let host = url.strip_prefix("https://")?;
    let ok = !host.is_empty()
        && !host.starts_with('/')
        && !url.chars().any(|c| c.is_whitespace() || is_ctrl(c));
    ok.then_some(url)
}

/// The full path of a program, without the quotes "Copy as path" adds. On Windows only an .exe.
fn program(s: &str) -> Option<String> {
    let p = s
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(s)
        .trim();
    let exe = !cfg!(windows) || p.to_ascii_lowercase().ends_with(".exe");
    let ok = std::path::Path::new(p).is_absolute() && exe && !p.chars().any(is_ctrl);
    ok.then(|| p.to_string())
}

/// Keeps only real differences from the defaults, so an untouched action stores nothing and a reset one disappears.
pub fn validate_builtin_overrides(input: Option<&Value>) -> Result<BuiltinOverrides, String> {
    let Some(input) = input else {
        return Ok(BuiltinOverrides::new());
    };
    let Some(map) = input.as_object() else {
        return Err("Built-in action changes must be an object.".into());
    };
    let mut out = BuiltinOverrides::new();
    let empty = Map::new();
    for (id, raw) in map {
        let Some((_, base_label)) = BUILTIN.iter().find(|(b, _)| b == id) else {
            return Err("Unknown built-in action.".into());
        };
        let o = raw.as_object().unwrap_or(&empty);
        let mut e = BuiltinOverride::default();
        if o.contains_key("label") {
            let label = str_trim(o.get("label"));
            if label.is_empty() || len16(&label) > 20 || label.chars().any(is_ctrl) {
                return Err("Action name must be 1-20 characters.".into());
            }
            if label != *base_label {
                e.label = Some(label);
            }
        }
        if o.contains_key("prompt") {
            let prompt = str_trim(o.get("prompt"));
            if prompt.is_empty()
                || len16(&prompt) > 500
                || prompt
                    .chars()
                    .any(|c| is_ctrl(c) && !matches!(c, '\t' | '\n' | '\r'))
            {
                return Err("Action prompt must be 1-500 characters.".into());
            }
            if Some(prompt.as_str()) != default_prompt(id) {
                e.prompt = Some(prompt);
            }
        }
        let (provider, model) = validate_route(o)?;
        e.provider = provider;
        e.model = model;
        if o.get("hidden") == Some(&Value::Bool(true)) {
            e.hidden = Some(true);
        }
        if e != BuiltinOverride::default() {
            out.insert(id.clone(), e);
        }
    }
    Ok(out)
}

/// A model id as providers write them (`llama3.2`, `qwen2.5:7b`, `meta-llama/Llama-3.1-8B-Instruct`, OpenRouter aliases such as `~anthropic/claude-sonnet-latest`).
pub fn valid_model(m: &str) -> bool {
    re().model.is_match(m)
}

/// An OpenAI-compatible server address: http or https, a host, an optional port and path, no query. Returned without
/// a trailing slash or a pasted `/chat/completions`, so `{base}/chat/completions` and `{base}/models` are always right.
/// Empty stays empty (Custom not set up yet).
pub fn normalize_custom_url(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    if s.len() > 300 || !re().custom_url.is_match(s) {
        return Err("Server address must look like http://localhost:1234/v1.".into());
    }
    let s = s.trim_end_matches('/');
    let s = s.strip_suffix("/chat/completions").unwrap_or(s);
    Ok(s.trim_end_matches('/').to_string())
}

pub fn validate_key(key: &Value) -> Result<String, String> {
    let Some(k) = key.as_str() else {
        return Err("Key must be text.".into());
    };
    let k = k.trim();
    if len16(k) < 8 || len16(k) > 500 || k.chars().any(char::is_whitespace) {
        return Err("That does not look like an API key.".into());
    }
    Ok(k.to_string())
}

fn shortcut_field(o: &Map<String, Value>, name: &str, default: &str) -> String {
    match o.get(name) {
        None => default.to_string(),
        Some(v) => v.as_str().map(|s| s.trim().to_string()).unwrap_or_default(),
    }
}

pub fn validate_settings(input: &Value) -> Result<Settings, String> {
    validate_settings_with_models(input, &[])
}

pub fn validate_settings_with_models(
    input: &Value,
    allowed_models: &[&str],
) -> Result<Settings, String> {
    validate(input, Some(&[]), allowed_models)
}

// An absent pair is a legacy configuration. Never interpret an unrecognized
// selection or a model path supplied by the page as permission to use Gemini.
fn recognition_choice(
    o: &Map<String, Value>,
    allowed_models: &[&str],
) -> Option<(RecognitionChoice, String)> {
    let model = match o.get("sttModelId") {
        None => None,
        Some(v) => {
            let id = v.as_str()?;
            if !is_allowed_model_id(id, allowed_models) {
                return None;
            }
            Some(id.to_string())
        }
    };
    let provider = match o.get("sttProvider") {
        None if model.is_none() => RecognitionChoice::Gemini,
        Some(v) if v == "gemini" => RecognitionChoice::Gemini,
        Some(v) if v == "local" => RecognitionChoice::Local,
        _ => return None,
    };
    Some((provider, model.unwrap_or_else(default_stt_model_id)))
}

fn validate(
    input: &Value,
    previous_actions: Option<&[CustomAction]>,
    allowed_models: &[&str],
) -> Result<Settings, String> {
    let empty = Map::new();
    let o = input.as_object().unwrap_or(&empty);
    let d = Settings::default();
    let language = str_trim(o.get("language"));
    let shortcut = str_trim(o.get("shortcut"));
    let provider_s = o.get("provider").and_then(Value::as_str).unwrap_or("");
    let model = str_trim(o.get("model"));

    if !re().language.is_match(&language) {
        return Err("Language must be 2-40 letters (for example French).".into());
    }
    if !is_accelerator(&shortcut) {
        return Err("Shortcut needs a modifier (Ctrl, Alt or Win) plus a key.".into());
    }
    if !provider_known(provider_s) {
        return Err("Unknown provider.".into());
    }
    let provider: ProviderId = serde_json::from_value(Value::String(provider_s.into()))
        .map_err(|_| "Unknown provider.".to_string())?;
    if !model.is_empty() && !valid_model(&model) {
        return Err("Model name has invalid characters.".into());
    }
    let custom_url =
        normalize_custom_url(o.get("customUrl").and_then(Value::as_str).unwrap_or(""))?;
    let ollama_keep_alive = str_trim(o.get("ollamaKeepAlive"));
    if !OLLAMA_KEEP_ALIVE.contains(&ollama_keep_alive.as_str()) {
        return Err("Keep model loaded has an unknown value.".into());
    }
    let chords = popup_chords();
    let in_popup = |n: &str| chords.iter().any(|c| c == n);
    let shortcut_norm = normalize_accelerator(&shortcut);

    let speak = str_trim(o.get("speakShortcut"));
    if !is_accelerator(&speak) {
        return Err("Read-aloud shortcut needs a modifier (Ctrl, Alt or Win) plus a key.".into());
    }
    let speak_n = normalize_accelerator(&speak);
    if speak_n == shortcut_norm {
        return Err("The two shortcuts must be different.".into());
    }
    if in_popup(&speak_n) {
        return Err("That shortcut is used by the result popup.".into());
    }

    let translate = shortcut_field(o, "translateShortcut", &d.translate_shortcut);
    if !is_accelerator(&translate) {
        return Err(
            "Translate-and-read shortcut needs a modifier (Ctrl, Alt or Win) plus a key.".into(),
        );
    }
    let translate_n = normalize_accelerator(&translate);
    if translate_n == shortcut_norm || translate_n == speak_n {
        return Err("The three shortcuts must be different.".into());
    }
    if in_popup(&translate_n) {
        return Err("That shortcut is used by the result popup.".into());
    }

    let voice_sc = shortcut_field(o, "voiceShortcut", &d.voice_shortcut);
    if !is_accelerator(&voice_sc) {
        return Err("Voice shortcut needs a modifier (Ctrl, Alt or Win) plus a key.".into());
    }
    let voice_n = normalize_accelerator(&voice_sc);
    if [&shortcut_norm, &speak_n, &translate_n].contains(&&voice_n) {
        return Err("The four shortcuts must be different.".into());
    }
    if in_popup(&voice_n) {
        return Err("That shortcut is used by the result popup.".into());
    }

    let agent_sc = shortcut_field(o, "agentShortcut", &d.agent_shortcut);
    if !is_accelerator(&agent_sc) {
        return Err(
            "Computer control shortcut needs a modifier (Ctrl, Alt or Win) plus a key.".into(),
        );
    }
    let agent_n = normalize_accelerator(&agent_sc);
    if [&shortcut_norm, &speak_n, &translate_n, &voice_n].contains(&&agent_n) {
        return Err("The five shortcuts must be different.".into());
    }
    if in_popup(&agent_n) {
        return Err("That shortcut is used by the result popup.".into());
    }

    let chat_sc = shortcut_field(o, "chatShortcut", &d.chat_shortcut);
    if !is_chat_accelerator(&chat_sc) {
        return Err("Chat shortcut needs a function key (F1 to F24), or a modifier (Ctrl, Alt or Win) plus a key.".into());
    }
    let chat_n = normalize_accelerator(&chat_sc);
    if [&shortcut_norm, &speak_n, &translate_n, &voice_n, &agent_n].contains(&&chat_n) {
        return Err("The six shortcuts must be different.".into());
    }
    if in_popup(&chat_n) {
        return Err("That shortcut is used by the result popup.".into());
    }

    let companion_sc = shortcut_field(o, "companionShortcut", &d.companion_shortcut);
    if !is_accelerator(&companion_sc) {
        return Err("Companion shortcut needs a modifier (Ctrl, Alt or Win) plus a key.".into());
    }
    let companion_n = normalize_accelerator(&companion_sc);
    if [
        &shortcut_norm,
        &speak_n,
        &translate_n,
        &voice_n,
        &agent_n,
        &chat_n,
    ]
    .contains(&&companion_n)
    {
        return Err("The seven shortcuts must be different.".into());
    }
    if in_popup(&companion_n) {
        return Err("That shortcut is used by the result popup.".into());
    }

    let voice = str_trim(o.get("voice"));
    if len16(&voice) > 120 || voice.chars().any(|c| c <= '\u{1f}') {
        return Err("Voice name is invalid.".into());
    }

    let rate = o.get("rate").and_then(Value::as_f64);
    let rate = match rate {
        Some(r) if r.is_finite() && (0.5..=2.0).contains(&r) => r,
        _ => return Err("Speed must be between 0.5 and 2.".into()),
    };

    let ui_language = match o.get("uiLanguage") {
        None => d.ui_language.clone(),
        Some(v) => match v.as_str() {
            Some(s) if s == "system" || crate::i18n::UiLang::parse(s).is_some() => s.to_string(),
            _ => return Err("Interface language is not supported.".into()),
        },
    };

    let theme = match o.get("theme") {
        None => Theme::System,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "Theme must be System, Light or Dark.".to_string())?,
    };

    let custom = validate_custom_actions(o.get("customActions"))?;
    let builtins = validate_builtin_overrides(o.get("builtinOverrides"))?;
    let hidden = builtins.values().filter(|b| b.hidden == Some(true)).count();
    if hidden >= BUILTIN.len() && custom.is_empty() {
        return Err("Keep at least one action.".into());
    }
    let top = custom.iter().filter(|c| c.parent.is_none()).count();
    if BUILTIN.len() - hidden.min(BUILTIN.len()) + top > MAX_RING_ACTIONS {
        return Err(format!("At most {MAX_RING_ACTIONS} actions on the menu."));
    }

    let mut context_profiles: ContextProfiles = match o.get("contextProfiles") {
        None => ContextProfiles::default(),
        Some(value) if value.is_object() => {
            // Serde also accepts positional arrays for structs. Require named fields on disk and IPC.
            if value["profiles"]
                .as_array()
                .is_some_and(|items| items.iter().any(|p| !p.is_object()))
            {
                return Err("Invalid context profiles.".into());
            }
            ContextProfiles::deserialize(value).map_err(|_| "Invalid context profiles.")?
        }
        Some(_) => return Err("Invalid context profiles.".into()),
    };
    context_profiles.validate(&custom, previous_actions)?;

    let mcp = crate::mcp::validate_mcp_settings(o.get("mcp"))?;

    let secs = match o.get("popupAutoCloseSeconds") {
        None => d.popup_auto_close_seconds,
        Some(v) => match v
            .as_i64()
            .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        {
            Some(n) if (0..=MAX_AUTO_CLOSE_SECONDS).contains(&n) => n,
            _ => {
                return Err(format!(
                    "Auto-close must be a whole number from 0 to {MAX_AUTO_CLOSE_SECONDS} seconds."
                ))
            }
        },
    };
    let flag = |name: &str, default: bool| match o.get(name) {
        None => default,
        Some(v) => *v == Value::Bool(true),
    };
    let menu_style = match o.get("menuStyle") {
        None => d.menu_style,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "Menu style must be Ring, Stack, Arc or Dock.".to_string())?,
    };
    let rewrite_tone = match o.get("rewriteTone") {
        None => d.rewrite_tone,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "Rewrite tone must be Default, Formal, Casual or Short.".to_string())?,
    };
    let (stt_provider, stt_model_id) = recognition_choice(o, allowed_models)
        .ok_or("Choose a valid speech recognition provider and model.")?;
    let tts_provider = o
        .get("ttsProvider")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or(d.tts_provider);
    if !valid_tts_voice_id(tts_provider, &voice) {
        return Err("Voice name is invalid.".into());
    }
    let mut tts_voices = BTreeMap::new();
    if let Some(raw_voices) = o.get("ttsVoices") {
        let Some(map) = raw_voices.as_object() else {
            return Err("Voice name is invalid.".into());
        };
        for (k, v) in map {
            let Some(provider) = TtsProvider::from_key_name(k) else {
                return Err("Voice name is invalid.".into());
            };
            let Some(s) = v.as_str() else {
                return Err("Voice name is invalid.".into());
            };
            let trimmed = s.trim();
            if !valid_tts_voice_id(provider, trimmed) {
                return Err("Voice name is invalid.".into());
            }
            if !trimmed.is_empty() {
                tts_voices.insert(k.clone(), trimmed.to_string());
            }
        }
    }
    let popup_font_size = match o.get("popupFontSize") {
        None => d.popup_font_size,
        Some(v) => match v
            .as_i64()
            .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        {
            Some(n) if (MIN_POPUP_FONT_SIZE as i64..=MAX_POPUP_FONT_SIZE as i64).contains(&n) => {
                n as u8
            }
            _ => {
                return Err(format!(
                    "Font size must be between {MIN_POPUP_FONT_SIZE} and {MAX_POPUP_FONT_SIZE}."
                ))
            }
        },
    };
    let popup_text_align = match o.get("popupTextAlign") {
        None => d.popup_text_align,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "Text alignment is not valid.".to_string())?,
    };
    let popup_text_dir = match o.get("popupTextDir") {
        None => d.popup_text_dir,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "Text direction is not valid.".to_string())?,
    };
    let mouse_trigger = match o.get("mouseTrigger") {
        None => d.mouse_trigger,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "Mouse shortcut is not valid.".to_string())?,
    };
    let hold_ms = match o.get("holdMs") {
        None => d.hold_ms,
        Some(v) => match v.as_u64() {
            Some(n) if (MIN_HOLD_MS as u64..=MAX_HOLD_MS as u64).contains(&n) => n as u16,
            _ => return Err("Hold time is not valid.".into()),
        },
    };
    let menu_scale = match o.get("menuScale") {
        None => d.menu_scale,
        Some(v) => match v.as_u64() {
            Some(n) if (MIN_MENU_SCALE as u64..=MAX_MENU_SCALE as u64).contains(&n) => n as u16,
            _ => return Err("Menu size is not valid.".into()),
        },
    };
    let size = |key: &str, min: u16, max: u16| -> Result<u16, String> {
        match o.get(key) {
            None => Ok(0),
            Some(v) => match v.as_u64() {
                Some(0) => Ok(0),
                Some(n) if (min as u64..=max as u64).contains(&n) => Ok(n as u16),
                _ => Err("Answer box size is not valid.".into()),
            },
        }
    };
    let popup_width = size("popupWidth", MIN_POPUP_WIDTH, MAX_POPUP_WIDTH)?;
    let popup_height = size("popupHeight", MIN_POPUP_HEIGHT, MAX_POPUP_HEIGHT)?;
    let companion_skin = match o.get("companionSkin") {
        None => d.companion_skin.clone(),
        Some(v) => match v.as_str() {
            Some(s) if crate::companion::valid_skin(s) => s.to_string(),
            _ => return Err("Character is not valid.".into()),
        },
    };
    let companion_size = match o.get("companionSize") {
        None => d.companion_size,
        Some(v) => match v.as_u64() {
            Some(n)
                if (crate::companion::MIN_SIZE as u64..=crate::companion::MAX_SIZE as u64)
                    .contains(&n) =>
            {
                n as u16
            }
            _ => return Err("Character size is not valid.".into()),
        },
    };
    let spot = |key: &str| -> i32 {
        o.get(key)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(crate::companion::AUTO)
    };

    let chat_history_retention_days = match o.get("chatHistoryRetentionDays") {
        None => d.chat_history_retention_days,
        Some(v) => match v
            .as_u64()
            .or_else(|| {
                v.as_f64()
                    .filter(|f| f.fract() == 0.0 && *f >= 0.0)
                    .map(|f| f as u64)
            })
            .and_then(|n| u16::try_from(n).ok())
        {
            Some(days) if crate::chat_history::valid_retention_days(days) => days,
            _ => return Err("Chat history retention is not valid.".into()),
        },
    };

    Ok(Settings {
        language,
        ui_language,
        shortcut,
        provider,
        model,
        custom_url,
        ollama_keep_alive,
        auto_start: flag("autoStart", false),
        speak_shortcut: speak,
        translate_shortcut: translate,
        stt_provider,
        stt_model_id,
        tts_provider,
        voice,
        tts_voices,
        rate: (rate * 100.0).round() / 100.0,
        history: flag("history", false),
        chat_history: flag("chatHistory", false),
        chat_history_retention_days,
        custom_actions: custom,
        builtin_overrides: builtins,
        context_profiles,
        mcp,
        theme,
        popup_follow_pointer: flag("popupFollowPointer", d.popup_follow_pointer),
        popup_auto_close_seconds: secs,
        menu_style,
        smart_ring: match o.get("smartRing") {
            None => d.smart_ring,
            Some(v) => v.as_bool().ok_or("Smart Ring must be on or off.")?,
        },
        check_updates: flag("checkUpdates", d.check_updates),
        rewrite_tone,
        highlight_pointer: flag("highlightPointer", d.highlight_pointer),
        save_screenshots: flag("saveScreenshots", d.save_screenshots),
        voice_commands: flag("voiceCommands", false),
        voice_shortcut: voice_sc,
        chat_shortcut: chat_sc,
        voice_read_answer: flag("voiceReadAnswer", false),
        agent_shortcut: agent_sc,
        agent_control: flag("agentControl", false),
        agent_provider: match o.get("agentProvider") {
            None => d.agent_provider,
            Some(v) => {
                let s = v
                    .as_str()
                    .filter(|s| provider_known(s))
                    .ok_or("Unknown control model provider.")?;
                serde_json::from_value(Value::String(s.into()))
                    .map_err(|_| "Unknown control model provider.".to_string())?
            }
        },
        agent_model: {
            if o.get("agentModel").is_some_and(|v| !v.is_string()) {
                return Err("Control model name has invalid characters.".into());
            }
            let m = str_trim(o.get("agentModel"));
            if !m.is_empty() && !valid_model(&m) {
                return Err("Control model name has invalid characters.".into());
            }
            m
        },
        popup_font_size,
        popup_text_align,
        popup_text_dir,
        selection_button: flag("selectionButton", d.selection_button),
        mouse_trigger,
        hold_ms,
        hold_release: flag("holdRelease", false),
        menu_scale,
        popup_width,
        popup_height,
        companion: flag("companion", d.companion),
        companion_skin,
        companion_size,
        companion_x: spot("companionX"),
        companion_y: spot("companionY"),
        share_context: flag("shareContext", d.share_context),
        excluded_apps: crate::privacy::validate_exclusions(o.get("excludedApps"))?,
        request_preview: match o.get("requestPreview") {
            Some(value) => {
                serde_json::from_value(value.clone()).map_err(|_| "Invalid preview mode.")?
            }
            None => d.request_preview,
        },
        companion_auto_run: flag("companionAutoRun", d.companion_auto_run),
        companion_see_window: flag("companionSeeWindow", d.companion_see_window),
        companion_shortcut: companion_sc,
    })
}

/// Files from before `ollamaKeepAlive` existed (1.0.3 and older) ran Ollama's empty model as `llama3.2`. Those users have
/// that model installed and not the new default, so it is written down for them.
fn keep_old_ollama_default(raw: &mut Map<String, Value>) {
    const OLD: &str = "llama3.2";
    let empty = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").trim().is_empty();
    if raw.get("provider") == Some(&json!("ollama")) {
        if empty(raw.get("model")) {
            raw.insert("model".into(), json!(OLD));
        }
        return; // actions on Ollama without a model follow the global one
    }
    for (key, v) in raw.iter_mut() {
        let actions: Vec<&mut Value> = match (key.as_str(), v) {
            ("customActions", Value::Array(a)) => a.iter_mut().collect(),
            ("builtinOverrides", Value::Object(o)) => o.values_mut().collect(),
            _ => continue,
        };
        for a in actions.into_iter().filter_map(Value::as_object_mut) {
            if a.get("provider") == Some(&json!("ollama")) && empty(a.get("model")) {
                a.insert("model".into(), json!(OLD));
            }
        }
    }
}

/// Apply a partial Settings page save to the last committed values. Geometry
/// comes in pairs. Ignore incomplete pairs rather than moving one axis.
pub fn validate_settings_with_current(
    input: &Value,
    current: &Settings,
) -> Result<Settings, String> {
    validate_settings_with_current_and_models(input, current, &[])
}

pub fn validate_settings_with_current_and_models(
    input: &Value,
    current: &Settings,
    allowed_models: &[&str],
) -> Result<Settings, String> {
    let Some(patch) = input.as_object() else {
        return validate_settings_with_models(input, allowed_models);
    };
    let mut merged = serde_json::to_value(current).unwrap();
    for (key, value) in patch {
        let pair = match key.as_str() {
            "popupWidth" | "popupHeight" => Some(("popupWidth", "popupHeight")),
            "companionX" | "companionY" => Some(("companionX", "companionY")),
            _ => None,
        };
        if pair.is_some_and(|(x, y)| !patch.contains_key(x) || !patch.contains_key(y)) {
            continue;
        }
        if key == "contextProfiles" || key == "ttsVoices" || key == "mcp" {
            if let Some(fields) = value.as_object() {
                merged[key].as_object_mut().unwrap().extend(fields.clone());
                continue;
            }
        }
        if merged.get(key).is_some() {
            merged[key] = value.clone();
        }
    }
    // Validate unrelated edits without accepting the internal sentinel from IPC.
    let preserve_invalid = current.stt_provider == RecognitionChoice::Invalid
        && !patch.contains_key("sttProvider")
        && !patch.contains_key("sttModelId");
    if preserve_invalid {
        merged["sttProvider"] = json!("local");
    }
    let mut next = validate(&merged, Some(&current.custom_actions), allowed_models)?;
    if preserve_invalid {
        next.stt_provider = RecognitionChoice::Invalid;
    }
    Ok(next)
}

/// Preserve opaque disk fields without exposing them to the webview or accepting
/// them from IPC. Match actions by stable ID so deletion and reordering work.
pub fn settings_for_disk(next: &Settings, previous: &Value) -> Value {
    let mut out = serde_json::to_value(next).unwrap();
    // Preserve both the raw values and absent fields until explicit reselection.
    if next.stt_provider == RecognitionChoice::Invalid {
        for key in ["sttProvider", "sttModelId"] {
            if let Some(value) = previous.get(key) {
                out[key] = value.clone();
            } else {
                out.as_object_mut().unwrap().remove(key);
            }
        }
    }
    fn retain_extra(dst: &mut Value, src: &Value, known: &[&str]) {
        if let Some(fields) = src.as_object() {
            for (key, value) in fields {
                if !known.contains(&key.as_str()) && dst.get(key).is_none() {
                    dst[key] = value.clone();
                }
            }
        }
    }
    retain_extra(&mut out, previous, &[]);
    let profiles = &mut out["contextProfiles"];
    let stored = &previous["contextProfiles"];
    retain_extra(profiles, stored, &[]);
    if let Some(old) = stored["profiles"].as_array() {
        for profile in profiles["profiles"].as_array_mut().unwrap() {
            if let Some(src) = old.iter().find(|p| p["id"] == profile["id"]) {
                retain_extra(profile, src, &[]);
            }
        }
    }
    let mcp_out = &mut out["mcp"];
    let mcp_stored = &previous["mcp"];
    retain_extra(mcp_out, mcp_stored, &[]);
    if let Some(old) = mcp_stored["servers"].as_array() {
        for server in mcp_out["servers"].as_array_mut().unwrap() {
            if let Some(src) = old.iter().find(|s| s["id"] == server["id"]) {
                retain_extra(server, src, &["toolPermissions"]);
            }
        }
    }
    if let Some(old) = previous["customActions"].as_array() {
        for action in out["customActions"].as_array_mut().unwrap() {
            if let Some(src) = old.iter().find(|a| a["id"] == action["id"]) {
                retain_extra(
                    action,
                    src,
                    &["kind", "parent", "icon", "provider", "model"],
                );
            }
        }
    }
    if let Some(old) = previous["builtinOverrides"].as_object() {
        for (id, src) in old {
            let mut item = out["builtinOverrides"]
                .get(id)
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            retain_extra(
                &mut item,
                src,
                &["label", "prompt", "hidden", "provider", "model"],
            );
            if item.as_object().is_some_and(|m| !m.is_empty()) {
                out["builtinOverrides"][id] = item;
            }
        }
    }
    out
}

/// Settings from a saved file: defaults fill what is missing; if a default shortcut now clashes with one the
/// user chose, the clashing one gets its fallback, never the whole file reset.
pub fn migrate_settings(file: &Value) -> Settings {
    migrate_settings_with_models(file, &[])
}

pub fn migrate_settings_with_models(file: &Value, allowed_models: &[&str]) -> Settings {
    try_migrate_settings_with_models(file, allowed_models).unwrap_or_else(|| Settings {
        stt_provider: RecognitionChoice::Invalid,
        ..Settings::default()
    })
}

/// Loading may fall back to defaults. Never silently persist that fallback over an invalid file.
pub fn try_migrate_settings(file: &Value) -> Option<Settings> {
    try_migrate_settings_with_models(file, &[])
}

pub fn try_migrate_settings_with_models(file: &Value, allowed_models: &[&str]) -> Option<Settings> {
    let choice = recognition_choice(file.as_object()?, allowed_models);
    let mut raw = serde_json::to_value(Settings::default()).unwrap();
    if let (Some(r), Some(f)) = (raw.as_object_mut(), file.as_object()) {
        for (k, v) in f {
            r.insert(k.clone(), v.clone());
        }
        if !f.contains_key("ollamaKeepAlive") {
            keep_old_ollama_default(r);
        }
        // Repair only this preference if a legacy file carries an invalid value.
        if f.get("smartRing").is_some_and(|v| !v.is_boolean()) {
            r.insert("smartRing".into(), json!(false));
        }
        // Retain unrelated preferences for explicit repair. Invalid is an
        // internal sentinel and is never accepted from a settings-save patch.
        if choice.is_none() {
            r.insert("sttProvider".into(), json!("local"));
            r.insert("sttModelId".into(), json!(DEFAULT_MODEL_ID));
        }
    }
    let sp = [("speakShortcut", FALLBACK_SPEAK)];
    let tr = [("translateShortcut", FALLBACK_TRANSLATE)];
    let vo = [("voiceShortcut", FALLBACK_VOICE)];
    let ag = [("agentShortcut", FALLBACK_AGENT)];
    let ch = [("chatShortcut", FALLBACK_CHAT)];
    let co = [("companionShortcut", FALLBACK_COMPANION)];
    let cat = |parts: &[&[(&'static str, &'static str)]]| -> Vec<(&'static str, &'static str)> {
        parts.iter().flat_map(|p| p.iter().copied()).collect()
    };
    // The newest shortcuts give way before any other.
    let base: Vec<Vec<(&str, &str)>> = vec![
        vec![],
        cat(&[&vo]),
        cat(&[&sp]),
        cat(&[&sp, &vo]),
        cat(&[&tr]),
        cat(&[&tr, &vo]),
        cat(&[&sp, &tr]),
        cat(&[&sp, &tr, &vo]),
    ];
    for t in &base {
        for extra in [
            cat(&[]),
            cat(&[&co]),
            cat(&[&ch]),
            cat(&[&ch, &co]),
            cat(&[&ag]),
            cat(&[&ag, &co]),
            cat(&[&ag, &ch]),
            cat(&[&ag, &ch, &co]),
        ] {
            let mut cand = raw.clone();
            for (k, v) in t.iter().chain(extra.iter()) {
                cand[*k] = Value::String((*v).into());
            }
            if let Ok(mut s) = validate(&cand, None, allowed_models) {
                if choice.is_none() {
                    s.stt_provider = RecognitionChoice::Invalid;
                }
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_selection_checks_model_custom_path_and_enabled_playback() {
        let mut cfg = Settings {
            provider: ProviderId::Custom,
            model: "one".into(),
            custom_url: "https://example.org/one".into(),
            ..Settings::default()
        };
        let route = SpeechRoute::voice(&cfg);
        cfg.custom_url = "https://example.org/two".into();
        assert!(!route.matches(&cfg));
        cfg.custom_url = "https://example.org/one".into();
        cfg.model = "two".into();
        assert!(!route.matches(&cfg));
        cfg.model = "one".into();
        cfg.tts_provider = TtsProvider::System;
        assert!(route.matches(&cfg));
        cfg.voice_read_answer = true;
        let spoken = SpeechRoute::voice(&cfg);
        cfg.tts_provider = TtsProvider::Gemini;
        assert!(!spoken.matches(&cfg));
        cfg.voice_read_answer = false;
        // The text request may proceed silently. PendingAnswer independently
        // revokes playback for the rest of the turn when auto-read is disabled.
        assert!(spoken.matches(&cfg));
    }

    #[test]
    fn manual_speech_uses_effective_translation_route_and_custom_path() {
        let mut cfg = migrate_settings(&json!({
            "customUrl":"https://example.org/a",
            "builtinOverrides":{"translate":{"provider":"custom","model":"one"}}
        }));
        assert_eq!(action_route(&cfg, "translate").0, ProviderId::Custom);
        let route = SpeechRoute::read(&cfg, true);
        cfg.rate = 1.5;
        cfg.provider = ProviderId::Ollama;
        assert!(route.matches(&cfg));
        cfg.custom_url = "https://example.org/b".into();
        assert!(!route.matches(&cfg));
        cfg.custom_url = "https://example.org/a".into();
        cfg.builtin_overrides.get_mut("translate").unwrap().model = Some("two".into());
        assert!(!route.matches(&cfg));
        cfg.builtin_overrides.clear();
        assert!(!route.matches(&cfg));
    }

    #[test]
    fn ov02_migration_and_partial_saves_keep_routes_independent() {
        let defaults = Settings::default();
        assert_eq!(json!(defaults)["sttProvider"], "gemini");
        assert!(!defaults.voice_commands && !defaults.voice_read_answer && !defaults.agent_control);
        let old = json!({
            "provider":"ollama","model":"chat","ttsProvider":"system","voice":"speaker","rate":1.3,
            "voiceShortcut":"Control+Alt+F8","chatHistory":true,"history":true,
            "builtinOverrides":{"fix":{"provider":"openai","model":"fixer"}}
        });
        let cfg = try_migrate_settings(&old).unwrap();
        let migrated = json!(cfg);
        for (key, value) in old.as_object().unwrap() {
            assert_eq!(&migrated[key], value, "{key}");
        }
        assert_eq!(migrated["sttProvider"], "gemini");
        let local = validate_settings_with_current(
            &json!({"sttProvider":"local","sttModelId":DEFAULT_MODEL_ID}),
            &cfg,
        )
        .unwrap();
        let saved = validate_settings_with_current(&json!({"theme":"dark"}), &local).unwrap();
        let mut expected = migrated;
        expected["theme"] = json!("dark");
        expected["sttProvider"] = json!("local");
        expected["sttModelId"] = json!(DEFAULT_MODEL_ID);
        assert_eq!(json!(saved), expected);
    }

    #[test]
    fn ov02_unknown_or_malformed_recognition_routes_never_enable_cloud() {
        for patch in [
            json!({"sttProvider":"invalid"}),
            json!({"sttProvider":"future"}),
            json!({"sttProvider":null}),
            json!({"sttProvider":{"local":null}}),
            json!({"sttModelId":null}),
            json!({"sttModelId":15}),
            json!({"sttModelId":"../weights"}),
            json!({"sttModelId":"future"}),
        ] {
            assert!(validate_settings_with_current(&patch, &Settings::default()).is_err());
            assert_eq!(json!(migrate_settings(&patch))["sttProvider"], "invalid");
        }
        assert_eq!(
            json!(migrate_settings(
                &json!({"sttProvider":"local","provider":"bad"})
            ))["sttProvider"],
            "invalid"
        );
    }

    #[test]
    fn ov03_multiple_approved_model_ids_round_trip_and_reject_unknown() {
        let allowed = [DEFAULT_MODEL_ID, "whisper-base-int8"];
        let selected = validate_settings_with_current_and_models(
            &json!({"sttProvider":"local","sttModelId":"whisper-base-int8"}),
            &Settings::default(),
            &allowed,
        )
        .unwrap();
        assert_eq!(selected.stt_provider, RecognitionChoice::Local);
        assert_eq!(selected.stt_model_id, "whisper-base-int8");

        let partial = validate_settings_with_current_and_models(
            &json!({"theme":"dark"}),
            &selected,
            &allowed,
        )
        .unwrap();
        assert_eq!(partial.stt_model_id, "whisper-base-int8");

        let migrated = try_migrate_settings_with_models(&json!(partial), &allowed).unwrap();
        assert_eq!(migrated, partial);

        // Switching back to Gemini keeps the selected approved model ID.
        let gemini = validate_settings_with_current_and_models(
            &json!({"sttProvider":"gemini","sttModelId":"whisper-base-int8"}),
            &partial,
            &allowed,
        )
        .unwrap();
        assert_eq!(gemini.stt_provider, RecognitionChoice::Gemini);
        assert_eq!(gemini.stt_model_id, "whisper-base-int8");

        // Unknown or unsafe IDs still fail validation and fail closed on migration.
        for bad in ["future", "../escape", "con"] {
            let patch = json!({"sttProvider":"local","sttModelId":bad});
            assert!(validate_settings_with_current_and_models(
                &patch,
                &Settings::default(),
                &allowed
            )
            .is_err());
            assert_eq!(
                migrate_settings_with_models(&patch, &allowed).stt_provider,
                RecognitionChoice::Invalid
            );
        }
    }

    #[test]
    fn ov05_tts_providers_and_per_provider_voices_round_trip() {
        let base = Settings::default();
        let saved = validate_settings_with_current(
            &json!({
                "ttsProvider": "elevenlabs",
                "voice": "21m00Tcm4TlvDq8ikWAM",
                "ttsVoices": {
                    "elevenlabs": "21m00Tcm4TlvDq8ikWAM",
                    "fishaudio": "7f92f8afb8ec43bf81429cc1c9199cb1",
                    "vieneu": "ngoc-huyen"
                }
            }),
            &base,
        )
        .unwrap();
        assert_eq!(saved.tts_provider, TtsProvider::Elevenlabs);
        assert_eq!(effective_tts_voice(&saved), "21m00Tcm4TlvDq8ikWAM");

        // Switching provider via partial save preserves every other provider's saved voice ID.
        let switched = validate_settings_with_current(
            &json!({"ttsProvider": "fishaudio", "voice": "7f92f8afb8ec43bf81429cc1c9199cb1"}),
            &saved,
        )
        .unwrap();
        assert_eq!(
            switched.tts_voices.get("elevenlabs").map(String::as_str),
            Some("21m00Tcm4TlvDq8ikWAM")
        );
        assert_eq!(
            effective_tts_voice(&switched),
            "7f92f8afb8ec43bf81429cc1c9199cb1"
        );

        let migrated = try_migrate_settings(&json!(switched)).unwrap();
        assert_eq!(migrated, switched);

        // Reject invalid voice IDs and unknown provider keys in ttsVoices.
        for bad in [
            json!({"ttsProvider": "elevenlabs", "voice": "../evil"}),
            json!({"ttsProvider": "fishaudio", "voice": "id?query=1"}),
            json!({"ttsVoices": {"unknown": "abc"}}),
            json!({"ttsVoices": {"vieneu": "bad/path"}}),
            json!({"ttsVoices": "not-an-object"}),
        ] {
            assert!(validate_settings_with_current(&bad, &base).is_err());
        }
    }

    #[test]
    fn every_shortcut_but_the_ring_has_a_fallback() {
        assert_eq!(fallback_shortcut("translate"), Some("Control+Alt+Shift+T"));
        assert_eq!(fallback_shortcut("chat"), Some("Alt+Shift+Q"));
        assert_eq!(fallback_shortcut("ring"), None);
        // The fallbacks never clash with the defaults.
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        for (role, key) in [
            ("speak", "speakShortcut"),
            ("translate", "translateShortcut"),
            ("voice", "voiceShortcut"),
            ("agent", "agentShortcut"),
            ("chat", "chatShortcut"),
            ("companion", "companionShortcut"),
        ] {
            v[key] = json!(fallback_shortcut(role).unwrap());
            assert!(validate_settings(&v).is_ok(), "{role}");
        }
    }

    fn valid() -> Value {
        serde_json::to_value(Settings::default()).unwrap()
    }

    #[test]
    fn context_profiles_are_opt_in_on_install_and_upgrade() {
        let disabled = json!({"enabled":false,"profiles":[]});
        assert_eq!(valid()["contextProfiles"], disabled);
        let old = migrate_settings(&json!({"language":"French"}));
        assert_eq!(old.language, "French");
        assert_eq!(
            serde_json::to_value(old).unwrap()["contextProfiles"],
            disabled
        );
    }

    #[test]
    fn context_profiles_reject_invalid_assignments_and_action_lists() {
        let profile =
            json!({"id":"a","name":"Coding","applications":["editor","ide"],"actionIds":["fix"]});
        let mut other =
            json!({"id":"b","name":"Chat","applications":[" EDITOR "],"actionIds":["explain"]});
        let check = |profiles: Value| {
            validate_settings_with_current(
                &json!({"contextProfiles":{"profiles":profiles}}),
                &Settings::default(),
            )
        };
        assert!(check(json!([profile, other])).is_err());
        other["applications"] = json!([]);
        assert!(check(json!([profile, other])).is_ok());
        other["id"] = json!("a");
        assert!(check(json!([profile, other])).is_err());
        for (key, bad) in [
            ("id", json!(" ")),
            ("name", json!("")),
            ("applications", json!([""])),
            ("actionIds", json!([])),
            ("actionIds", json!(["fix", "fix"])),
            ("actionIds", json!(["ocr"])),
            ("actionIds", json!(["missing"])),
        ] {
            let mut invalid = profile.clone();
            invalid[key] = bad;
            assert!(check(json!([invalid])).is_err(), "{key}");
        }
        for bad in [
            Value::Null,
            json!([]),
            json!({"enabled":"yes"}),
            json!({"profiles":false}),
            json!({"profiles":[["id","name",["app"],["fix"]]]}),
        ] {
            assert!(validate_settings_with_current(
                &json!({"contextProfiles":bad}),
                &Settings::default()
            )
            .is_err());
        }
    }

    #[test]
    fn smart_ring_is_opt_in_and_only_accepts_boolean_patches() {
        let legacy = migrate_settings(&json!({"menuStyle":"dock","companion":true}));
        let mut previous = json!(legacy);
        previous.as_object_mut().unwrap().remove("smartRing");
        assert_eq!(
            serde_json::from_value::<Settings>(previous).unwrap(),
            legacy
        );
        for cfg in [Settings::default(), legacy.clone()] {
            assert_eq!(json!(cfg)["smartRing"], false);
        }
        let enabled = validate_settings_with_current(&json!({"smartRing":true}), &legacy).unwrap();
        let reloaded = try_migrate_settings(&json!(enabled)).unwrap();
        let patched = validate_settings_with_current(&json!({"menuScale":110}), &reloaded).unwrap();
        assert_eq!(json!(patched)["smartRing"], true);
        assert_eq!(patched.menu_style, MenuStyle::Dock);
        assert!(patched.companion);
        let off = validate_settings_with_current(&json!({"smartRing":false}), &patched).unwrap();
        assert_eq!(json!(off)["smartRing"], false);
        for v in [json!("true"), json!(1), json!(null), json!({}), json!([])] {
            let bad = json!({"smartRing":v, "menuStyle":"arc"});
            assert!(validate_settings_with_current(&bad, &enabled).is_err());
            let repaired = try_migrate_settings(&bad).unwrap();
            assert_eq!(json!(repaired)["smartRing"], false);
            assert_eq!(repaired.menu_style, MenuStyle::Arc);
        }
    }

    #[test]
    fn ring_first_defaults_preserve_saved_companion_choices() {
        for fresh in [Settings::default(), migrate_settings(&json!({}))] {
            assert!(!fresh.companion);
            assert_eq!(fresh.menu_style, MenuStyle::Ring);
            assert_eq!(fresh.shortcut, "Control+Alt+Space");
            assert!(!fresh.agent_control && !fresh.voice_commands && !fresh.companion_see_window);
        }
        for enabled in [true, false] {
            let saved = migrate_settings(
                &json!({"companion":enabled,"shortcut":"Control+Shift+Space","menuStyle":"list"}),
            );
            let patched =
                validate_settings_with_current(&json!({"history":false}), &saved).unwrap();
            assert_eq!(patched.companion, enabled);
            assert_eq!(patched.shortcut, saved.shortcut);
            assert_eq!(patched.menu_style, MenuStyle::List);
        }
    }

    #[test]
    fn defaults_validate_and_round_trip() {
        let s = validate_settings(&valid()).unwrap();
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn companion_auto_run_is_off_until_turned_on() {
        assert!(!Settings::default().companion_auto_run);
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v.as_object_mut().unwrap().remove("companionAutoRun");
        assert!(!validate_settings(&v).unwrap().companion_auto_run);
        v["companionAutoRun"] = json!(true);
        assert!(validate_settings(&v).unwrap().companion_auto_run);
    }

    #[test]
    fn companion_shortcut_is_checked_like_the_others() {
        assert_eq!(Settings::default().companion_shortcut, "Alt+Shift+Space");
        let mut v = valid();
        v["companionShortcut"] = json!("Control+Alt+Space");
        assert_eq!(
            validate_settings(&v).unwrap_err(),
            "The seven shortcuts must be different."
        );
        v["companionShortcut"] = json!("K");
        assert!(validate_settings(&v).is_err());
        v["companionShortcut"] = json!("Control+Alt+K");
        assert_eq!(
            validate_settings(&v).unwrap().companion_shortcut,
            "Control+Alt+K"
        );
        // A file from before has none: the default fills it. One that took the default key moves the new one aside.
        let mut old = valid();
        old.as_object_mut().unwrap().remove("companionShortcut");
        assert_eq!(migrate_settings(&old).companion_shortcut, "Alt+Shift+Space");
        old["chatShortcut"] = json!("Alt+Shift+Space");
        let m = migrate_settings(&old);
        assert_eq!(
            (m.chat_shortcut.as_str(), m.companion_shortcut.as_str()),
            ("Alt+Shift+Space", "Control+Alt+Shift+Space")
        );
    }

    #[test]
    fn companion_see_window_is_off_until_turned_on() {
        assert!(!Settings::default().companion_see_window);
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v.as_object_mut().unwrap().remove("companionSeeWindow");
        assert!(!validate_settings(&v).unwrap().companion_see_window);
        v["companionSeeWindow"] = json!(true);
        assert!(validate_settings(&v).unwrap().companion_see_window);
    }

    #[test]
    fn share_context_is_off_until_turned_on() {
        assert!(!Settings::default().share_context);
        let mut v = valid();
        v.as_object_mut().unwrap().remove("shareContext");
        assert!(!validate_settings(&v).unwrap().share_context);
        v["shareContext"] = json!(true);
        assert!(validate_settings(&v).unwrap().share_context);
    }

    #[test]
    fn json_field_names_match_orbit() {
        let v = valid();
        for k in [
            "uiLanguage",
            "speakShortcut",
            "popupAutoCloseSeconds",
            "builtinOverrides",
            "voiceReadAnswer",
            "chatShortcut",
            "agentControl",
        ] {
            assert!(v.get(k).is_some(), "{k}");
        }
        assert_eq!(v["provider"], "gemini");
        assert_eq!(v["menuStyle"], "ring");
    }

    #[test]
    fn accelerator_grammar() {
        assert!(is_accelerator("Control+Alt+Space"));
        assert!(is_accelerator("Alt+Q"));
        assert!(!is_accelerator("Q"));
        assert!(!is_accelerator("Shift+Q"));
        assert!(!is_accelerator("Control+Control+Q"));
        assert!(!is_accelerator("Control+Foo"));
        assert!(is_accelerator("Control+F24"));
        assert!(!is_accelerator("Control+F25"));
        assert!(is_chat_accelerator("F9"));
        assert!(!is_chat_accelerator("Q"));
    }

    #[test]
    fn normalizing_ignores_order_and_case() {
        assert_eq!(
            normalize_accelerator("Alt+Ctrl+r"),
            normalize_accelerator("Control+Alt+R")
        );
    }

    #[test]
    fn rejects_bad_values() {
        let mut v = valid();
        v["language"] = json!("x");
        assert!(validate_settings(&v).is_err());
        let mut v = valid();
        v["provider"] = json!("nope");
        assert_eq!(validate_settings(&v).unwrap_err(), "Unknown provider.");
        let mut v = valid();
        v["rate"] = json!(3);
        assert!(validate_settings(&v).is_err());
        let mut v = valid();
        v["popupAutoCloseSeconds"] = json!(121);
        assert!(validate_settings(&v).is_err());
        let mut v = valid();
        v["speakShortcut"] = json!("Control+Alt+Space");
        assert_eq!(
            validate_settings(&v).unwrap_err(),
            "The two shortcuts must be different."
        );
        let mut v = valid();
        v["speakShortcut"] = json!("Control+Alt+V");
        assert_eq!(
            validate_settings(&v).unwrap_err(),
            "That shortcut is used by the result popup."
        );
    }

    #[test]
    fn opt_in_flags_need_a_real_true() {
        let mut v = valid();
        v["voiceCommands"] = json!("yes");
        v["agentControl"] = json!(1);
        let s = validate_settings(&v).unwrap();
        assert!(!s.voice_commands && !s.agent_control);
    }

    #[test]
    fn rate_is_rounded() {
        let mut v = valid();
        v["rate"] = json!(1.2345);
        assert_eq!(validate_settings(&v).unwrap().rate, 1.23);
    }

    #[test]
    fn migration_fills_defaults_and_keeps_user_choices() {
        let s = migrate_settings(&json!({ "language": "French", "provider": "openai" }));
        assert_eq!(s.language, "French");
        assert_eq!(s.provider, ProviderId::Openai);
        assert_eq!(s.chat_shortcut, "Alt+Q");
    }

    #[test]
    fn migration_gives_way_on_a_clash_without_resetting() {
        // A file whose ring shortcut equals the new default chat shortcut.
        let s = migrate_settings(&json!({ "language": "French", "shortcut": "Alt+Q" }));
        assert_eq!(s.shortcut, "Alt+Q");
        assert_eq!(s.chat_shortcut, "Alt+Shift+Q");
        assert_eq!(s.language, "French");
    }

    #[test]
    fn migration_of_garbage_disables_recognition_and_defaults_other_settings() {
        assert_eq!(
            migrate_settings(&json!(null)),
            Settings {
                stt_provider: RecognitionChoice::Invalid,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn custom_actions_validation() {
        let ok = json!([{ "id": "poem", "label": " Poem ", "prompt": "Write a poem", "provider": "openai", "model": "" }]);
        let v = validate_custom_actions(Some(&ok)).unwrap();
        assert_eq!(v[0].label, "Poem");
        assert_eq!(v[0].provider.as_deref(), Some("openai"));
        assert_eq!(v[0].model, None);
        assert!(validate_custom_actions(Some(
            &json!([{ "id": "fix", "label": "A", "prompt": "p" }])
        ))
        .is_err());
        assert!(validate_custom_actions(Some(
            &json!([{ "id": "Bad Id", "label": "A", "prompt": "p" }])
        ))
        .is_err());
        let dup = json!([{ "id": "a", "label": "A", "prompt": "p" }, { "id": "a", "label": "B", "prompt": "p" }]);
        assert!(validate_custom_actions(Some(&dup)).is_err());
        let many = |n: usize| -> Value {
            (0..n)
                .map(|i| json!({ "id": format!("a{i}"), "label": "A", "prompt": "p" }))
                .collect()
        };
        assert!(validate_custom_actions(Some(&many(12))).is_ok()); // #149: the menu total is checked with the built-ins
        assert!(validate_custom_actions(Some(&many(13))).is_err());
    }

    #[test]
    fn sub_actions_need_a_real_parent_and_stay_in_limits() {
        let one = |id: &str, parent: Value| json!({ "id": id, "label": "A", "prompt": "p", "parent": parent });
        let ok = json!([
            one("a", Value::Null),
            one("b", json!("a")),
            one("c", json!("translate")),
            one("d", json!(""))
        ]);
        let v = validate_custom_actions(Some(&ok)).unwrap();
        let parents: Vec<_> = v.iter().map(|c| c.parent.as_deref()).collect();
        assert_eq!(parents, [None, Some("a"), Some("translate"), None]);
        for bad in [
            json!([one("b", json!("nope"))]),
            json!([
                one("a", Value::Null),
                one("b", json!("a")),
                one("c", json!("b"))
            ]), // no nesting
            json!([one("b", json!("b"))]),
        ] {
            assert_eq!(
                validate_custom_actions(Some(&bad)).unwrap_err(),
                "Sub-action is under an action that does not exist."
            );
        }
        let seven: Vec<Value> = (0..7)
            .map(|i| one(&format!("s{i}"), json!("fix")))
            .collect();
        assert_eq!(
            validate_custom_actions(Some(&Value::Array(seven))).unwrap_err(),
            "At most 6 sub-actions under one action."
        );
        // Sub-options do not count against the 4 actions on the menu.
        let mut many: Vec<Value> = (0..4).map(|i| one(&format!("t{i}"), Value::Null)).collect();
        many.extend((0..6).map(|i| one(&format!("s{i}"), json!("t0"))));
        assert_eq!(
            validate_custom_actions(Some(&Value::Array(many)))
                .unwrap()
                .len(),
            10
        );
    }

    #[test]
    fn websites_and_programs_are_checked_and_keep_no_route() {
        let one = |kind: &str, target: &str| {
            validate_custom_actions(Some(&json!([{ "id": "a", "label": "A", "prompt": target, "kind": kind, "provider": "openai" }])))
                .map(|v| (v[0].kind, v[0].prompt.clone(), v[0].provider.clone()))
        };
        assert_eq!(
            one("website", " example.com/a?b=1 ").unwrap(),
            (
                ActionKind::Website,
                "https://example.com/a?b=1".into(),
                None
            )
        );
        for bad in [
            "http://example.com",
            "file:///C:/x.exe",
            "https://",
            "https:///x",
            "a b.com",
            "",
        ] {
            assert!(one("website", bad).is_err(), "{bad}");
        }
        let exe = if cfg!(windows) {
            r"C:\Program Files\App\app.exe"
        } else {
            "/usr/bin/gedit"
        };
        let quoted = format!("\"{exe}\"");
        assert_eq!(
            one("app", &quoted).unwrap(),
            (ActionKind::App, exe.into(), None)
        );
        for bad in ["app.exe", "notepad", "", "\"\""] {
            assert!(one("app", bad).is_err(), "{bad}");
        }
        if cfg!(windows) {
            assert!(one("app", r"C:\x\run.bat").is_err());
        }
        assert_eq!(
            one("keys", " Ctrl + Shift + T ").unwrap(),
            (ActionKind::Keys, "ctrl+shift+t".into(), None)
        );
        assert_eq!(one("keys", "Win+D").unwrap().1, "win+d");
        for bad in ["", "ctrl+", "notepad", "ctrl+f99"] {
            assert!(one("keys", bad).is_err(), "{bad}");
        }
        assert!(one("shell", "x").is_err());
        let with_icon = |kind: &str, target: &str, icon: Value| {
            validate_custom_actions(Some(
                &json!([{ "id": "a", "label": "A", "prompt": target, "kind": kind, "icon": icon }]),
            ))
            .map(|v| v[0].icon.clone())
        };
        assert_eq!(
            with_icon("keys", "win+d", json!("desktop"))
                .unwrap()
                .as_deref(),
            Some("desktop")
        );
        assert_eq!(with_icon("keys", "win+d", json!("keyboard")).unwrap(), None); // the type's own icon
        assert_eq!(with_icon("prompt", "p", Value::Null).unwrap(), None);
        for bad in [json!("nope"), json!(3), json!("<svg onload=x>")] {
            assert_eq!(
                with_icon("prompt", "p", bad).unwrap_err(),
                "Action icon is not valid."
            );
        }
        let custom = validate_custom_actions(Some(
            &json!([{ "id": "w", "label": "W", "prompt": "example.com", "kind": "website" }]),
        ))
        .unwrap();
        let ring = crate::actions::ring_actions(&custom, &Default::default());
        assert_eq!(ring.last().unwrap().icon, crate::icons::svg("globe"));
        assert!(ring[0].icon.is_none());
        assert_eq!(one("prompt", "p").unwrap().0, ActionKind::Prompt);
        // A prompt action is stored exactly as before: no "kind" key.
        let v = validate_custom_actions(Some(&json!([{ "id": "a", "label": "A", "prompt": "p" }])))
            .unwrap();
        assert!(serde_json::to_value(&v[0]).unwrap().get("kind").is_none());
    }

    #[test]
    fn overrides_keep_only_differences() {
        let v = validate_builtin_overrides(Some(&json!({ "fix": { "label": "Fix", "prompt": default_prompt("fix").unwrap() }, "explain": { "label": "Explique" } }))).unwrap();
        assert!(!v.contains_key("fix"));
        assert_eq!(v["explain"].label.as_deref(), Some("Explique"));
        assert!(validate_builtin_overrides(Some(&json!({ "nope": {} }))).is_err());
    }

    #[test]
    fn hiding_everything_is_refused() {
        let mut v = valid();
        let all: Map<String, Value> = BUILTIN
            .iter()
            .map(|(id, _)| ((*id).to_string(), json!({ "hidden": true })))
            .collect();
        v["builtinOverrides"] = Value::Object(all);
        assert_eq!(
            validate_settings(&v).unwrap_err(),
            "Keep at least one action."
        );
    }

    #[test]
    fn hidden_builtins_free_menu_slots() {
        let mut v = valid();
        let hide = |n: usize| -> Map<String, Value> {
            BUILTIN[..n]
                .iter()
                .map(|(id, _)| ((*id).to_string(), json!({ "hidden": true })))
                .collect()
        };
        let own: Vec<Value> = (0..8)
            .map(|i| json!({ "id": format!("c{i}"), "label": "A", "prompt": "B" }))
            .collect();
        v["customActions"] = Value::Array(own);
        v["builtinOverrides"] = Value::Object(hide(4)); // 4 built-ins + 8 own = 12
        assert_eq!(validate_settings(&v).unwrap().custom_actions.len(), 8);
        v["builtinOverrides"] = Value::Object(hide(3)); // 5 + 8 = 13
        assert_eq!(
            validate_settings(&v).unwrap_err(),
            "At most 12 actions on the menu."
        );
    }

    #[test]
    fn key_validation() {
        assert!(validate_key(&json!("sk-12345678")).is_ok());
        assert!(validate_key(&json!("short")).is_err());
        assert!(validate_key(&json!("has space 12345")).is_err());
        assert!(validate_key(&json!(5)).is_err());
    }

    #[test]
    fn action_route_prefers_the_actions_own_choice() {
        let mut s = Settings {
            provider: ProviderId::Gemini,
            model: "g-model".into(),
            ..Default::default()
        };
        assert_eq!(
            action_route(&s, "fix"),
            (ProviderId::Gemini, "g-model".into())
        );
        s.builtin_overrides
            .entry("fix".into())
            .or_default()
            .provider = Some("openai".into());
        assert_eq!(action_route(&s, "fix"), (ProviderId::Openai, String::new()));
        s.builtin_overrides.get_mut("fix").unwrap().model = Some("gpt-x".into());
        assert_eq!(
            action_route(&s, "fix"),
            (ProviderId::Openai, "gpt-x".into())
        );
        s.custom_actions.push(CustomAction {
            id: "poem".into(),
            label: "P".into(),
            prompt: "p".into(),
            model: Some("g2".into()),
            ..Default::default()
        });
        assert_eq!(action_route(&s, "poem"), (ProviderId::Gemini, "g2".into()));
    }

    #[test]
    fn default_models() {
        assert_eq!(
            default_model(ProviderId::Gemini),
            "gemini-flash-lite-latest"
        );
        assert_eq!(default_model(ProviderId::Openai), "gpt-6-luna");
        assert_eq!(default_model(ProviderId::Ollama), "qwen3.5:4b");
    }

    #[test]
    fn custom_provider_is_known_and_has_no_default_model() {
        assert!(provider_known("custom"));
        assert_eq!(default_model(ProviderId::Custom), "");
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v["provider"] = json!("custom");
        v["customUrl"] = json!("http://localhost:1234/v1/");
        let s = validate_settings(&v).unwrap();
        assert_eq!(s.provider, ProviderId::Custom);
        assert_eq!(s.custom_url, "http://localhost:1234/v1");
    }

    #[test]
    fn ollama_keep_alive_takes_only_the_offered_values() {
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        for ok in OLLAMA_KEEP_ALIVE {
            v["ollamaKeepAlive"] = json!(ok);
            assert_eq!(validate_settings(&v).unwrap().ollama_keep_alive, ok);
        }
        v["ollamaKeepAlive"] = json!("-1");
        assert!(validate_settings(&v).is_err());
        v.as_object_mut().unwrap().remove("ollamaKeepAlive"); // a settings file from an older Orbit
        assert_eq!(migrate_settings(&v).ollama_keep_alive, "");
    }

    #[test]
    fn older_files_keep_llama_as_the_empty_ollama_model() {
        let old = |v: Value| migrate_settings(&v);
        assert_eq!(old(json!({"provider": "ollama"})).model, "llama3.2");
        let own = old(json!({"provider": "ollama", "model": "mistral"}));
        assert_eq!(own.model, "mistral");
        assert_eq!(old(json!({"provider": "openai"})).model, "");
        let new = old(json!({"provider": "ollama", "ollamaKeepAlive": ""}));
        assert_eq!(new.model, "");
        let per_action = old(json!({
            "provider": "gemini",
            "builtinOverrides": {"fix": {"provider": "ollama"}, "explain": {"provider": "openai"}},
            "customActions": [{"id": "c1", "label": "A", "prompt": "B", "provider": "ollama"}],
        }));
        let route = |id| action_route(&per_action, id);
        assert_eq!(route("fix"), (ProviderId::Ollama, "llama3.2".into()));
        assert_eq!(route("c1"), (ProviderId::Ollama, "llama3.2".into()));
        assert_eq!(route("explain"), (ProviderId::Openai, String::new()));
    }

    #[test]
    fn custom_url_is_normalized_or_refused() {
        for (raw, want) in [
            ("", ""),
            ("  http://localhost:1234/v1  ", "http://localhost:1234/v1"),
            ("http://192.168.1.5:8080/v1/", "http://192.168.1.5:8080/v1"),
            (
                "https://ai.example.com/v1/chat/completions",
                "https://ai.example.com/v1",
            ),
            ("http://[::1]:11434/v1", "http://[::1]:11434/v1"),
            ("http://127.0.0.1:8000", "http://127.0.0.1:8000"),
            (
                "https://openrouter.ai/api/v1",
                "https://openrouter.ai/api/v1",
            ),
        ] {
            assert_eq!(normalize_custom_url(raw).unwrap(), want, "{raw}");
        }
        for bad in [
            "localhost:1234",
            "ftp://x/v1",
            "http://a b/v1",
            "http://",
            "http://x/v1?key=1",
            "javascript:alert(1)",
        ] {
            assert!(normalize_custom_url(bad).is_err(), "{bad}");
        }
        assert!(normalize_custom_url(&format!("http://x/{}", "a".repeat(300))).is_err());
    }

    #[test]
    fn model_names_allow_slashes_and_long_ids() {
        for ok in [
            "llama3.2",
            "qwen2.5:7b-instruct-q4_K_M",
            "meta-llama/Llama-3.1-8B-Instruct",
            "org/model@rev+1",
            "openai/gpt-4o-mini",
            "~anthropic/claude-sonnet-latest",
        ] {
            assert!(valid_model(ok), "{ok}");
        }
        assert!(valid_model(&"a".repeat(200)));
        let too_long = "a".repeat(201);
        for bad in ["", "a b", "x\"y", too_long.as_str()] {
            assert!(!valid_model(bad), "{bad}");
        }
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v["model"] = json!("meta-llama/Llama-3.1-8B-Instruct");
        assert!(validate_settings(&v).is_ok());
    }

    #[test]
    fn persian_ui_language_validates() {
        let mut v = valid();
        v["uiLanguage"] = json!("fa");
        assert_eq!(validate_settings(&v).unwrap().ui_language, "fa");

        let mut bad = valid();
        bad["uiLanguage"] = json!("xx");
        assert_eq!(
            validate_settings(&bad).unwrap_err(),
            "Interface language is not supported."
        );
    }

    #[test]
    fn popup_text_style_validates_and_rejects_bad_bounds() {
        let mut v = valid();
        v["popupFontSize"] = json!(18);
        v["popupTextAlign"] = json!("justify");
        v["popupTextDir"] = json!("rtl");
        let s = validate_settings(&v).unwrap();
        assert_eq!(s.popup_font_size, 18);
        assert_eq!(s.popup_text_align, PopupTextAlign::Justify);
        assert_eq!(s.popup_text_dir, PopupTextDir::Rtl);

        for bad_size in [11, 25] {
            let mut bad = valid();
            bad["popupFontSize"] = json!(bad_size);
            assert!(validate_settings(&bad).is_err());
        }
        let mut bad_align = valid();
        bad_align["popupTextAlign"] = json!("middle");
        assert_eq!(
            validate_settings(&bad_align).unwrap_err(),
            "Text alignment is not valid."
        );
        let mut bad_dir = valid();
        bad_dir["popupTextDir"] = json!("top");
        assert_eq!(
            validate_settings(&bad_dir).unwrap_err(),
            "Text direction is not valid."
        );

        let migrated = migrate_settings(&json!({ "language": "French" }));
        assert_eq!(migrated.popup_font_size, DEFAULT_POPUP_FONT_SIZE);
        assert_eq!(migrated.popup_text_align, PopupTextAlign::Start);
        assert_eq!(migrated.popup_text_dir, PopupTextDir::Auto);
    }

    #[test]
    fn recoverable_extras_follow_action_ids_without_reviving_removed_fields() {
        let raw = json!({
            "customActions":[
                {"id":"poem","label":"Poem","prompt":"Write","future":1,"provider":"openai"},
                {"id":"rhyme","label":"Rhyme","prompt":"Write","future":2},
                {"id":"unused","label":"Remove","prompt":"Write","future":3}
            ],
            "builtinOverrides":{"translate":{"label":"Local","future":"extra"}}
        });
        let mut settings = try_migrate_settings(&raw).unwrap();
        settings.custom_actions.pop();
        settings.custom_actions.reverse();
        settings.custom_actions[1].provider = None;
        settings.builtin_overrides.clear();
        let saved = settings_for_disk(&settings, &raw);
        assert_eq!(saved["customActions"].as_array().unwrap().len(), 2);
        assert_eq!(saved["customActions"][0]["future"], 2);
        assert_eq!(saved["customActions"][1]["future"], 1);
        assert!(saved["customActions"][1].get("provider").is_none());
        assert_eq!(
            saved["builtinOverrides"]["translate"],
            json!({"future":"extra"})
        );
        assert_eq!(try_migrate_settings(&saved), Some(settings));
    }

    #[test]
    fn recoverable_partial_save_keeps_unrelated_choices() {
        let current = Settings {
            history: true,
            language: "French".into(),
            popup_width: 600,
            popup_height: 420,
            companion_x: -80,
            companion_y: 88,
            ..Settings::default()
        };
        let next = validate_settings_with_current(
            &json!({"theme":"dark","popupWidth":420,"companionY":40}),
            &current,
        )
        .unwrap();
        assert_eq!(
            next,
            Settings {
                theme: Theme::Dark,
                ..current
            }
        );
    }

    #[test]
    fn settings_save_without_popup_style_preserves_stored_values() {
        let stored = Settings {
            popup_font_size: 20,
            popup_text_align: PopupTextAlign::Justify,
            popup_text_dir: PopupTextDir::Rtl,
            ..Default::default()
        };

        let mut payload = valid();
        let obj = payload.as_object_mut().unwrap();
        obj.remove("popupFontSize");
        obj.remove("popupTextAlign");
        obj.remove("popupTextDir");

        let saved = validate_settings_with_current(&payload, &stored).unwrap();
        assert_eq!(saved.popup_font_size, 20);
        assert_eq!(saved.popup_text_align, PopupTextAlign::Justify);
        assert_eq!(saved.popup_text_dir, PopupTextDir::Rtl);

        let mut explicit = payload.clone();
        explicit["popupFontSize"] = json!(14);
        explicit["popupTextAlign"] = json!("left");
        explicit["popupTextDir"] = json!("ltr");
        let updated = validate_settings_with_current(&explicit, &stored).unwrap();
        assert_eq!(updated.popup_font_size, 14);
        assert_eq!(updated.popup_text_align, PopupTextAlign::Left);
        assert_eq!(updated.popup_text_dir, PopupTextDir::Ltr);
    }

    #[test]
    fn hold_time_defaults_and_rejects_out_of_range() {
        assert_eq!(
            validate_settings(&valid()).unwrap().hold_ms,
            DEFAULT_HOLD_MS
        );
        for ok in [150, 200, 600] {
            let mut v = valid();
            v["holdMs"] = json!(ok);
            assert_eq!(validate_settings(&v).unwrap().hold_ms, ok);
        }
        for bad in [
            json!(149),
            json!(601),
            json!(-1),
            json!(200.5),
            json!("200"),
        ] {
            let mut v = valid();
            v["holdMs"] = bad;
            assert_eq!(
                validate_settings(&v).unwrap_err(),
                "Hold time is not valid."
            );
        }
    }

    #[test]
    fn menu_size_defaults_and_rejects_out_of_range() {
        assert_eq!(
            validate_settings(&valid()).unwrap().menu_scale,
            DEFAULT_MENU_SCALE
        );
        for ok in [70, 125, 150] {
            let mut v = valid();
            v["menuScale"] = json!(ok);
            assert_eq!(validate_settings(&v).unwrap().menu_scale, ok);
        }
        for bad in [json!(69), json!(151), json!(-1), json!(1.5), json!("100")] {
            let mut v = valid();
            v["menuScale"] = bad;
            assert_eq!(
                validate_settings(&v).unwrap_err(),
                "Menu size is not valid."
            );
        }
    }

    #[test]
    fn popup_size_validates_and_survives_a_settings_page_save() {
        let mut v = valid();
        v["popupWidth"] = json!(520);
        v["popupHeight"] = json!(0);
        let s = validate_settings(&v).unwrap();
        assert_eq!((s.popup_width, s.popup_height), (520, 0));
        for (k, bad) in [
            ("popupWidth", 279),
            ("popupWidth", 1601),
            ("popupHeight", 119),
        ] {
            let mut v = valid();
            v[k] = json!(bad);
            assert_eq!(
                validate_settings(&v).unwrap_err(),
                "Answer box size is not valid."
            );
        }
        // The Settings page sends no size: the dragged size stays.
        let current = Settings {
            popup_width: 600,
            popup_height: 500,
            ..Settings::default()
        };
        let mut page = valid();
        page.as_object_mut().unwrap().remove("popupWidth");
        page.as_object_mut().unwrap().remove("popupHeight");
        let next = validate_settings_with_current(&page, &current).unwrap();
        assert_eq!((next.popup_width, next.popup_height), (600, 500));
    }

    #[test]
    fn arc_and_dock_are_menu_styles() {
        for (raw, want) in [
            ("ring", MenuStyle::Ring),
            ("list", MenuStyle::List),
            ("arc", MenuStyle::Arc),
            ("dock", MenuStyle::Dock),
        ] {
            let mut v = valid();
            v["menuStyle"] = json!(raw);
            assert_eq!(validate_settings(&v).unwrap().menu_style, want);
        }
        let mut bad = valid();
        bad["menuStyle"] = json!("pie");
        assert_eq!(
            validate_settings(&bad).unwrap_err(),
            "Menu style must be Ring, Stack, Arc or Dock."
        );
    }

    #[test]
    fn hold_release_is_opt_in() {
        assert!(!Settings::default().hold_release);
        let mut v = valid();
        v["holdRelease"] = json!(true);
        assert!(validate_settings(&v).unwrap().hold_release);
        v["holdRelease"] = json!(false);
        assert!(!validate_settings(&v).unwrap().hold_release);
    }

    #[test]
    fn mouse_trigger_and_selection_button_validate_opt_in() {
        let def = Settings::default();
        assert!(!def.selection_button);
        assert_eq!(def.mouse_trigger, MouseTrigger::Off);

        for (raw, expected) in [
            ("off", MouseTrigger::Off),
            ("alt-right", MouseTrigger::AltRight),
            ("ctrl-right", MouseTrigger::CtrlRight),
            ("middle", MouseTrigger::Middle),
            ("right-hold", MouseTrigger::RightHold),
        ] {
            let mut v = valid();
            v["mouseTrigger"] = json!(raw);
            v["selectionButton"] = json!(true);
            let s = validate_settings(&v).unwrap();
            assert_eq!(s.mouse_trigger, expected);
            assert!(s.selection_button);
        }

        let mut bad = valid();
        bad["mouseTrigger"] = json!("bogus");
        assert_eq!(
            validate_settings(&bad).unwrap_err(),
            "Mouse shortcut is not valid."
        );

        let migrated = migrate_settings(&json!({ "language": "French" }));
        assert!(!migrated.hold_release);
        assert!(!migrated.selection_button);
        assert_eq!(migrated.mouse_trigger, MouseTrigger::Off);
    }

    #[test]
    fn ch01_chat_history_settings_default_off_and_validate_retention() {
        let def = Settings::default();
        assert!(!def.chat_history);
        assert_eq!(
            def.chat_history_retention_days,
            crate::chat_history::CHAT_HISTORY_DEFAULT_RETENTION_DAYS
        );

        // Upgrading from 1.3.x keeps chat_history off even when action history is on.
        let migrated = migrate_settings(&json!({ "history": true, "provider": "ollama" }));
        assert!(migrated.history);
        assert!(!migrated.chat_history);
        assert_eq!(migrated.chat_history_retention_days, 30);

        for days in [0u16, 7, 30, 90] {
            let next = validate_settings_with_current(
                &json!({ "chatHistory": true, "chatHistoryRetentionDays": days }),
                &migrated,
            )
            .unwrap();
            assert!(next.chat_history);
            assert_eq!(next.chat_history_retention_days, days);
            assert!(next.history);
        }

        for invalid in [json!(14), json!(-1), json!("30"), json!(null)] {
            assert!(validate_settings_with_current(
                &json!({ "chatHistoryRetentionDays": invalid }),
                &migrated,
            )
            .is_err());
        }
    }

    #[test]
    fn invalid_control_model_types_do_not_reset_the_selected_model() {
        let current = Settings {
            agent_model: "chosen-model".into(),
            ..Settings::default()
        };
        for invalid in [json!(null), json!(42), json!({}), json!([])] {
            assert!(
                validate_settings_with_current(&json!({"agentModel": invalid}), &current).is_err()
            );
        }
    }

    #[test]
    fn control_model_settings_stay_independent_of_chat_and_actions() {
        let def = Settings::default();
        assert_eq!(def.agent_provider, ProviderId::Gemini);
        assert_eq!(def.agent_model, "");

        // A 1.7.0-shaped settings file without the new fields keeps Gemini default and preserves everything else.
        let mut legacy = valid();
        legacy["provider"] = json!("anthropic");
        legacy["model"] = json!("claude-test");
        legacy["customUrl"] = json!("http://localhost:1234/v1");
        legacy["builtinOverrides"] = json!({ "translate": { "hidden": true } });
        legacy["contextProfiles"] = json!({ "profiles": [] });
        let migrated = migrate_settings(&legacy);
        assert_eq!(migrated.agent_provider, ProviderId::Gemini);
        assert_eq!(migrated.agent_model, "");
        assert_eq!(migrated.provider, ProviderId::Anthropic);
        assert_eq!(migrated.model, "claude-test");
        assert_eq!(migrated.custom_url, "http://localhost:1234/v1");

        // Changing the control model leaves chat, custom URL, overrides and profiles unchanged.
        let patched = validate_settings_with_current(
            &json!({ "agentProvider": "openai", "agentModel": " gpt-x " }),
            &migrated,
        )
        .unwrap();
        assert_eq!(patched.agent_provider, ProviderId::Openai);
        assert_eq!(patched.agent_model, "gpt-x");
        assert_eq!(patched.provider, migrated.provider);
        assert_eq!(patched.model, migrated.model);
        assert_eq!(patched.custom_url, migrated.custom_url);
        assert_eq!(patched.builtin_overrides, migrated.builtin_overrides);
        assert_eq!(patched.context_profiles, migrated.context_profiles);

        // Changing the chat provider/model leaves the control model unchanged.
        let chat_patched = validate_settings_with_current(
            &json!({ "provider": "ollama", "model": "qwen3.5:4b" }),
            &patched,
        )
        .unwrap();
        assert_eq!(chat_patched.agent_provider, ProviderId::Openai);
        assert_eq!(chat_patched.agent_model, "gpt-x");
        assert_eq!(chat_patched.provider, ProviderId::Ollama);
        assert_eq!(chat_patched.model, "qwen3.5:4b");

        for bad in [
            json!({ "agentProvider": "unknown" }),
            json!({ "agentProvider": 123 }),
            json!({ "agentProvider": null }),
        ] {
            assert_eq!(
                validate_settings_with_current(&bad, &patched).unwrap_err(),
                "Unknown control model provider."
            );
        }
        assert_eq!(
            validate_settings_with_current(&json!({ "agentModel": "bad model!" }), &patched)
                .unwrap_err(),
            "Control model name has invalid characters."
        );
    }

    #[test]
    fn mcp_settings_migrate_round_trip_and_preserve_unknown_fields() {
        let old = json!({
            "provider": "gemini",
            "agentProvider": "openai",
            "agentModel": "gpt-6-luna"
        });
        let migrated = try_migrate_settings(&old).unwrap();
        assert!(migrated.mcp.servers.is_empty());

        let patched = validate_settings_with_current(
            &json!({
                "mcp": {
                    "servers": [{
                        "id": "notes-a",
                        "name": "Notes A",
                        "url": "http://127.0.0.1:9001/mcp/",
                        "enabled": true,
                        "timeoutSecs": 45,
                        "toolPermissions": { "write_note": "ask", "read_note": "allow", "blocked": "deny" }
                    }]
                }
            }),
            &migrated,
        )
        .unwrap();
        assert_eq!(patched.mcp.servers.len(), 1);
        assert_eq!(patched.mcp.servers[0].url, "http://127.0.0.1:9001/mcp");
        assert_eq!(
            patched.mcp.permission_for("notes-a", "blocked"),
            crate::mcp::ToolPermission::Deny
        );
        assert!(!patched.mcp.servers[0]
            .tool_permissions
            .contains_key("blocked"));

        let disk_prev = json!({
            "mcp": {
                "futureTop": true,
                "servers": [{
                    "id": "notes-a",
                    "futureServer": "kept"
                }]
            }
        });
        let saved = settings_for_disk(&patched, &disk_prev);
        assert_eq!(saved["mcp"]["futureTop"], true);
        assert_eq!(saved["mcp"]["servers"][0]["futureServer"], "kept");

        assert!(validate_settings_with_current(
            &json!({ "mcp": { "servers": [{ "id": "bad!", "name": "X", "url": "http://127.0.0.1:9001" }] } }),
            &patched
        )
        .is_err());
    }
}
