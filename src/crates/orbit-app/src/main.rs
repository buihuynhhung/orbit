//! Orbit (Rust): tray app, ring menu, result card. Phase 1 core flow.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod agent_run;
mod chat_models;
mod chat_saves;
mod chat_tools;
mod chat_win;
mod companion_voice;
mod companion_win;
mod keymap;
mod mcp_host;
#[cfg(test)]
mod menu_tests;
mod model_catalog;
mod model_store;
mod overlay;
mod pipeline;
mod platform;
mod profile_lookup;
mod recognizer;
mod screen_share;
mod screen_tool;
mod settings_ipc;
mod settings_win;
mod speech;
mod store;
#[cfg(target_os = "linux")]
mod tts;
mod updater;
mod voice;

use global_hotkey::hotkey::HotKey;
#[cfg(windows)]
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use orbit_core::actions::{ring_actions, step, Action, TOOLS};
use orbit_core::kind::{badge_action, classify_selection, order_action_ids};
use orbit_core::layout::{
    menu_size, place_arc, place_dock, with_sub_room, BADGE_H, BADGE_OFFSET, BADGE_W, LIST_OFFSET,
    RING,
};
use orbit_core::place::{place_popup, Pt, Rect};
use orbit_core::settings::{
    MenuStyle, MouseTrigger, PopupTextAlign, PopupTextDir, Settings, SpeechRoute,
    MAX_POPUP_FONT_SIZE, MIN_POPUP_FONT_SIZE, MIN_POPUP_WIDTH,
};
use orbit_core::smart_ring::{self, CaptureState, Composer};
#[cfg(target_os = "linux")]
use orbit_linux as sys;
use orbit_providers::CancellationToken;
#[cfg(windows)]
use orbit_win as sys;
use overlay::{Overlay, Win};
use pipeline::{Popup, Shared};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sys::{
    capture::{Capture, SelectionProbe},
    clipboard, keys, screen, wheel,
};
use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tokio::sync::watch;
use wry::WebContext;

pub enum Ev {
    Tick,
    Wheel(i32),
    RingClick,
    DismissRing,
    DismissBadge,
    QuickOpen(i32, i32),
    HoldRelease,
    SelectionCandidate(i32, i32, bool),
    ShowBadge(u64, i32, i32, String, pipeline::Origin),
    Replaced(u64, bool),
    Hotkey(u32),
    Ipc(Win, String),
    Loaded(Win),
    Scoped(u64, Box<Ev>),
    RingFinished(u64),
    Captured(Option<String>),
    Compose(tokio::sync::oneshot::Sender<String>, Composer),
    ShowPopup(Popup, Option<CancellationToken>),
    ReviewClosed(u64),
    Partial(String),
    ClosePopup,
    AskText(
        tokio::sync::oneshot::Sender<String>,
        Option<Arc<speech::PendingSelection>>,
    ),
    Warm,
    CompanionSync,
    CompanionToggle,
    RefreshUi,
    OpenSettings,
    ToggleChat,
    ChatModels(u64, chat_models::RefreshResult),
    ChatTool(chat_tools::Proposal),
    CompanionProposal(u64, orbit_core::companion::router::Action),
    McpConnectDone(
        Option<settings_ipc::Reply>,
        String,
        u64,
        Result<
            (
                orbit_providers::mcp::McpSession,
                Vec<orbit_core::mcp::McpToolInfo>,
            ),
            orbit_providers::mcp::McpError,
        >,
    ),
    McpCallDone(u64, u64, u64, Result<Value, orbit_providers::mcp::McpError>),
    Startup,
    Speech(u64, &'static str, Value),
    SpeechText(u64, Result<String, String>, speech::Playback),
    SpeakKey(bool),
    StopSpeaking,
    SpeakText(String, bool, Box<Settings>),
    SpeakAnswer(String, speech::PendingAnswer),
    SpeakTest(speech::Playback),
    /// Linux system voices: a script for a page, answering its speechSynthesis call.
    #[cfg(target_os = "linux")]
    Tts(Win, String),
    CaptureDone,
    Transcript(u64, Result<String, orbit_providers::ProviderError>),
    VoiceTranscript(u64, Option<String>),
    VoicePlayback(u64, speech::CompanionPlayback),
    VoiceEnable(bool),
    PressVoice(bool),
    ScreenTool(String, pipeline::RingRun),
    ScreensGrabbed(String, pipeline::RingRun, Vec<sys::shots::Shot>),

    AgentRender(Value),
    AgentAsk(Value, tokio::sync::oneshot::Sender<bool>),
    AgentResolve,
    AgentClickThrough(bool),
    AgentEnded(String, bool),
    /// Test builds only: a typed task, as if it had been spoken with the computer-control shortcut.
    #[cfg(debug_assertions)]
    AgentTask(String),
    FlashPointer,
    /// FK-10: where a companion answer points, physical pixels (left, top, right, bottom); None when it was not found.
    CompanionSpot(u64, Option<(i32, i32, i32, i32)>),
    SystemTheme,
    UpdateCheck(Option<u64>),
    UpdateResult(
        Option<settings_ipc::Reply>,
        Result<Option<orbit_core::update::Release>, ()>,
    ),
    UpdateDownloaded(Result<std::path::PathBuf, String>),
    UpdateOpen,
    ApplyUpdate,
    ShowRingWithText(String),
    ShowTutorial,
    FirstRunDone,
    Chat(&'static str, Value),
    // Native only. Never serialize the reviewed question into a page event.
    ChatCompleted(u64, String, orbit_core::chat::ChatMessage, bool),
    /// Fork: a picture of the screen for the chat (PNG as base64), or None if it could not be taken.
    ChatScreen(u64, Option<String>),
    Resolve(settings_ipc::Reply, Value),
    SpeechModels(
        settings_ipc::Reply,
        model_catalog::ScanPurpose,
        model_catalog::States,
    ),
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Nav {
    Preview,
    Up,
    Down,
    Enter,
    Digit(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PopupKey {
    Copy,
    Replace,
    Follow,
    Dismiss,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Ring,
    Chat,
    TutorialNext,
    AgentEnter,
    AgentPause,
    Speak,
    Translate,
    Voice,
    Agent,
    /// FK-10 step 5: opens or closes the companion's panel.
    Companion,
    Nav(Nav),
    Popup(PopupKey),
    Esc,
}

impl Target {
    /// Bound for as long as Orbit runs, heard in every app; the others only while Orbit shows something.
    #[cfg(target_os = "linux")]
    fn global(self) -> bool {
        matches!(
            self,
            Target::Ring
                | Target::Chat
                | Target::Speak
                | Target::Translate
                | Target::Voice
                | Target::Agent
                | Target::Companion
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EscOwner {
    RingWork,
    Menu,
    Popup,
    Tutorial,
    Speech,
    Conversation,
    Voice,
    Region,
    Agent,
    AgentConfirm,
}

enum RingSource {
    Capture,
    PreCaptured(String, pipeline::Origin),
    ScreenText(String),
}

// Card geometry in DIP, as in Orbit.
const M: f64 = 24.0; // transparent margin around the card for its shadow
const W: f64 = 400.0 + 2.0 * M;
const H_MAX: f64 = 380.0;
const H_CAP: f64 = 640.0;
const H_MIN: f64 = 150.0;
const FIXED_H: f64 = 340.0; // an answer box never grows past this until the user asks for the full answer
const OFFSET: f64 = 12.0;
const W_MIN: f64 = MIN_POPUP_WIDTH as f64 + 2.0 * M; // smallest card the corner grip allows, shadow margin included

const AUTO_HIDE: Duration = Duration::from_secs(10);
const MAX_NUMBER_KEYS: usize = 9;

#[derive(Default)]
struct RingState {
    lookup: profile_lookup::Lookup,
    profile_id: Option<String>,
    items: Vec<Action>,
    index: usize,
    touched: bool,
    style: Option<MenuStyle>,
    open_id: u64,
    next_job: u64,
    job: Option<pipeline::Invocation>,
    smart: bool,
    capture: CaptureState,
    catalog: Vec<Action>,
    library: Vec<Action>,
    page: usize,
    cap: Option<pipeline::CaptureRx>,
    from_screen: bool,
    nav_ids: Vec<u32>,
    hide_at: Option<Instant>,
    wheel: orbit_core::wheel::WheelSteps,
    /// Arc and Dock: the pointer inside the window (DIP) and whether the Arc opens downward.
    origin: (f64, f64),
    down: bool,
    /// The highlighted sub-option of the highlighted action (#133), if any.
    sub: Option<usize>,
    /// Menu size setting as a factor (1.0 = 100 %), set on every open before the window is placed.
    zoom: f64,
}

impl RingState {
    fn accept_event(&self, event: Ev) -> Option<(Option<u64>, Ev)> {
        match event {
            Ev::Scoped(id, event) if self.job.as_ref().is_some_and(|j| j.accepts(id)) => {
                Some((Some(id), *event))
            }
            Ev::Scoped(..) => None,
            event => Some((None, event)),
        }
    }
    fn resolve_pick(&self, v: &Value) -> Option<(usize, Option<usize>)> {
        if v["invocation"].as_u64() != Some(self.open_id) {
            return None;
        }
        let args = v["a"].as_array()?;
        if !(2..=3).contains(&args.len()) || args.get(2).is_some_and(|x| !x.is_boolean()) {
            return None;
        }
        let parent = args[0].as_str()?;
        let i = self.items.iter().position(|a| a.id == parent)?;
        let child = if args[1].is_null() {
            None
        } else {
            let id = args[1].as_str()?;
            Some(self.items[i].subs.iter().position(|a| a.id == id)?)
        };
        Some((i, child))
    }

    fn prepare(&mut self, cfg: &Settings, profile_id: Option<String>, screen_text: Option<&str>) {
        let global = ring_actions(&cfg.custom_actions, &cfg.builtin_overrides);
        let visible = profile_id
            .as_deref()
            .and_then(|id| cfg.context_profiles.resolve_id(id, &global));
        // A profile with no visible actions must also restore automatic ordering.
        self.profile_id = visible.as_ref().and(profile_id);
        let mut items = visible.unwrap_or(global);
        if screen_text.is_none() {
            items.extend(TOOLS.iter().map(|(id, label)| Action {
                id: (*id).into(),
                label: (*label).into(),
                icon: None,
                subs: vec![],
            }));
        }
        self.smart = cfg.smart_ring;
        self.page = 0;
        self.capture = if screen_text.is_some() {
            CaptureState::Screen
        } else {
            CaptureState::Reading
        };
        self.catalog.clear();
        self.library.clear();
        if self.smart {
            self.catalog = items;
            self.rebuild_smart(screen_text.unwrap_or_default());
        } else {
            self.items = items;
        }
        self.index = 0;
        self.sub = None;
        self.touched = false;
        self.from_screen = screen_text.is_some();
        self.open_id += 1;
        if let Some(text) = screen_text.filter(|_| !self.smart) {
            self.apply_capture(self.open_id, text);
        }
    }

    fn rebuild_smart(&mut self, text: &str) {
        self.library =
            smart_ring::arrange(&self.catalog, self.capture, text, self.profile_id.is_some());
        self.items = smart_ring::page(&self.library, self.page);
    }

    fn change_page(&mut self, id: &str) -> bool {
        if !self.smart || !self.items.iter().any(|a| a.id == id) {
            return false;
        }
        let page = match id {
            "@more" => self.page + 1,
            "@back" if self.page > 0 => self.page - 1,
            _ => return false,
        };
        let items = smart_ring::page(&self.library, page);
        if items.is_empty() {
            return false;
        }
        self.items = items;
        self.page = page;
        self.touched = true;
        self.index = 0;
        self.sub = None;
        self.open_id += 1;
        self.wheel = Default::default();
        true
    }

    fn finish_capture(&mut self, text: Option<&str>) -> bool {
        if self.capture != CaptureState::Reading {
            return false;
        }
        if let Some(text) = text {
            return self.apply_capture(self.open_id, text);
        }
        self.capture = CaptureState::Unavailable;
        if self.smart && !self.touched {
            self.rebuild_smart("");
        }
        self.smart
    }

    fn apply_capture(&mut self, id: u64, text: &str) -> bool {
        if self.smart {
            if self.open_id != id || self.capture != CaptureState::Reading {
                return false;
            }
            self.capture = if text.trim().is_empty() {
                CaptureState::Empty
            } else {
                CaptureState::Selection
            };
            if !self.touched {
                self.rebuild_smart(text);
            }
            return true;
        }
        if self.profile_id.is_some() || id != self.open_id || self.touched || text.is_empty() {
            return false;
        }
        let ids: Vec<String> = self.items.iter().map(|a| a.id.clone()).collect();
        let order = order_action_ids(&ids, classify_selection(Some(text))); // only the kind is derived; the text is never logged
        let mut by_id: HashMap<String, Action> =
            self.items.drain(..).map(|a| (a.id.clone(), a)).collect();
        self.items = order.iter().filter_map(|i| by_id.remove(i)).collect();
        self.index = 0;
        self.sub = None;
        true
    }
}

struct CardState {
    generation: u64,
    owner: Option<u64>,
    replace: Option<Arc<sys::capture::SelectionSource>>,
    replacing: Option<CancellationToken>,
    review: Option<pipeline::ReviewHandle>,
    confirmation_id: u64,
    kind: &'static str,
    last_text: String,
    following: bool,
    pinned: bool,
    anchor: (f64, f64),
    cur_height: f64,
    expanded: bool,
    close_at: Option<Instant>,
    close_left: Option<Duration>,
    close_seconds: u32,
    editing: bool,
    fg: isize,
    cancel: Option<CancellationToken>,
    key_ids: Vec<u32>,
    /// A drag on the header or corner grip in progress (#141, #142).
    grab: Option<Grab>,
    /// Where the user dropped the card, in physical pixels; it stays there until it closes.
    moved: Option<(i32, i32)>,
    /// The size the user dragged the card to, shadow margin included; None fits the text.
    user_size: Option<(f64, f64)>,
}

#[derive(Clone, Copy)]
struct Grab {
    resize: bool,
    cursor: (f64, f64),
    bounds: (i32, i32, u32, u32),
}

impl Default for CardState {
    fn default() -> Self {
        CardState {
            generation: 0,
            owner: None,
            replace: None,
            replacing: None,
            confirmation_id: 0,
            review: None,
            kind: "loading",
            last_text: String::new(),
            following: false,
            pinned: false,
            anchor: (0.0, 0.0),
            cur_height: H_MAX,
            expanded: false,
            close_at: None,
            close_left: None,
            close_seconds: 0,
            editing: false,
            fg: 0,
            cancel: None,
            key_ids: vec![],
            grab: None,
            moved: None,
            user_size: None,
        }
    }
}

struct App {
    shared: Arc<Shared>,
    rt: tokio::runtime::Handle,
    #[cfg(windows)]
    mgr: GlobalHotKeyManager,
    hk: HashMap<u32, Target>,
    keys: HashMap<u32, HotKey>,
    web: WebContext,
    ring: Option<Overlay>,
    card: Option<Overlay>,
    badge: Option<Overlay>,
    badge_text: Option<(String, pipeline::Origin)>,
    badge_hide_at: Option<Instant>,
    badge_hovered: bool,
    badge_gen: u64,
    /// The action id the badge's label half runs, picked from the selection kind when it appeared.
    badge_pick: String,
    settings: Option<settings_win::SettingsWin>,
    flash: Option<Overlay>,
    flash_hide: Option<Instant>,
    spot: Option<Overlay>,
    spot_hide: Option<Instant>,
    manual: Option<Overlay>,
    manual_generation: u64,
    manual_tx: Option<tokio::sync::oneshot::Sender<String>>,
    composer: Option<Composer>,
    manual_speech: Option<Arc<speech::PendingSelection>>,
    bound: HashMap<&'static str, (String, u32)>,
    chat: Option<chat_win::ChatWin>,
    speech: speech::SpeechState,
    vc: companion_voice::Session,
    voice: voice::VoiceState,
    settings_generation: u64,
    model_revision: u64,
    model_download: Option<model_catalog::Download>,
    // While removal owns the store, defer Settings reads until its final scan.
    model_removal: Option<Vec<settings_ipc::Reply>>,
    agent: agent_run::AgentState,
    chat_tools: Option<chat_tools::Turn>,
    mcp: mcp_host::McpHost,
    upd: updater::UpdState,
    tray_menu: tray_icon::menu::Menu,
    tray_update: tray_icon::menu::MenuItem,
    region: Option<screen_tool::RegionSession>,
    screen_tool: bool,
    capturing: bool,
    tutorial: Option<Overlay>,
    tutorial_keys: Vec<u32>,
    after_tour: bool,
    shortcut_error: bool,
    tray: tray_icon::TrayIcon,
    tray_tutorial: tray_icon::menu::MenuItem,
    tray_translate: tray_icon::menu::MenuItem,
    tray_stop: tray_icon::menu::MenuItem,
    tray_chat: tray_icon::menu::MenuItem,
    theme: wry::Theme,
    ui_lang: orbit_core::i18n::UiLang,
    tray_settings: tray_icon::menu::MenuItem,
    tray_quit: tray_icon::menu::MenuItem,
    tray_companion: tray_icon::menu::MenuItem,
    companion: companion_win::CompanionState,
    /// Fork: the app in front when the chat was opened, told to the model with each message.
    chat_ctx: Option<(String, orbit_core::context::WindowContext)>,
    chat_origin: Option<String>,
    chat_origin_meta: Option<(orbit_core::settings::ProviderId, String, Option<u16>, bool)>,
    chat_state: orbit_core::chat_route::ConversationState,
    chat_models: chat_models::ChatModelCatalog,
    chat_busy: bool,
    chat_turn: Option<u64>,
    chat_stopped_turn: Option<u64>,
    chat_saves: chat_saves::ChatSaves,
    chat_transfer: Option<(String, orbit_core::chat_history::SavedOrigin)>,
    chat_conv_seq: u64,
    rs: RingState,
    cs: CardState,
    esc: Vec<EscOwner>,
    esc_id: Option<u32>,
    ticking: Arc<AtomicBool>,
    proxy: tao::event_loop::EventLoopProxy<Ev>,
}

/// Check the same window on both sides of the title read.
pub(crate) fn context_now(
    cfg: &orbit_core::settings::Settings,
    hwnd: isize,
) -> Option<orbit_core::context::WindowContext> {
    if !cfg.share_context {
        return None;
    }
    let app = profile_lookup::verified_program(hwnd)?;
    if cfg.excludes(&app) {
        return None;
    }
    let title = sys::input::foreground_title();
    if profile_lookup::verified_program(hwnd)? != app {
        return None;
    }
    orbit_core::context::WindowContext::new(&app, &title)
}

/// Linux (#119): a default shortcut the desktop already uses (Ubuntu opens a terminal with Ctrl+Alt+T) moves to its
/// fallback, saved so Settings shows the key that works. A key the user chose stays, and Settings opens to say it is
/// taken, as on Windows, where nothing changes.
fn take_fallback(app: &mut App, role: &'static str, target: Target) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let Some(fallback) = orbit_core::settings::fallback_shortcut(role) else {
        return false;
    };
    let (mut cfg, d) = (app.shared.store.load_settings(), Settings::default());
    let (field, default) = match role {
        "speak" => (&mut cfg.speak_shortcut, d.speak_shortcut),
        "translate" => (&mut cfg.translate_shortcut, d.translate_shortcut),
        "voice" => (&mut cfg.voice_shortcut, d.voice_shortcut),
        "agent" => (&mut cfg.agent_shortcut, d.agent_shortcut),
        "chat" => (&mut cfg.chat_shortcut, d.chat_shortcut),
        "companion" => (&mut cfg.companion_shortcut, d.companion_shortcut),
        _ => return false,
    };
    if *field != default {
        return false;
    }
    *field = fallback.into();
    let allowed = model_catalog::approved_ids(model_catalog::CATALOG);
    let Ok(cfg) = orbit_core::settings::validate_settings_with_models(
        &serde_json::to_value(&cfg).unwrap(),
        &allowed,
    ) else {
        return false; // the fallback clashes with a key the user chose
    };
    if !app.bind_key(role, fallback, target).is_empty() {
        return false;
    }
    let _ = app.shared.store.save_settings(&cfg);
    println!("shortcut {role} moved to its fallback (default taken by the desktop)");
    true
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi.max(lo))
}

impl App {
    // ---- hotkeys -------------------------------------------------------------------------------

    fn reg(&mut self, accel: &str, target: Target) -> Option<u32> {
        let hot = keymap::parse(accel)?;
        #[cfg(windows)]
        self.mgr.register(hot).ok()?;
        #[cfg(target_os = "linux")]
        {
            let (mods, keysym) = keymap::x11(&hot)?;
            sys::hotkeys::register(hot.id(), mods, keysym, target.global()).ok()?;
        }
        self.keys.insert(hot.id(), hot);
        self.hk.insert(hot.id(), target);
        Some(hot.id())
    }

    fn unregister(&mut self, id: u32) {
        if let Some(h) = self.keys.remove(&id) {
            #[cfg(windows)]
            let _ = self.mgr.unregister(h);
            #[cfg(target_os = "linux")]
            sys::hotkeys::unregister(h.id(), self.hk.get(&id).is_some_and(|t| t.global()));
        }
        self.hk.remove(&id);
    }

    fn claim_escape(&mut self, owner: EscOwner) {
        self.esc.retain(|o| *o != owner);
        self.esc.push(owner);
        self.sync_escape();
    }

    fn release_escape(&mut self, owner: EscOwner) {
        self.esc.retain(|o| *o != owner);
        self.sync_escape();
    }

    fn sync_escape(&mut self) {
        match (self.esc.is_empty(), self.esc_id) {
            (false, None) => self.esc_id = self.reg("Escape", Target::Esc),
            (true, Some(id)) => {
                self.unregister(id);
                self.esc_id = None;
            }
            _ => {}
        }
    }

    fn on_escape(&mut self) {
        match self.esc.last().copied() {
            Some(EscOwner::Menu) => self.ring_hide(),
            Some(EscOwner::RingWork) => self.cancel_ring_work(),
            Some(EscOwner::Tutorial) => self.close_tutorial(),
            Some(EscOwner::Speech) => self.stop_speaking(),
            Some(EscOwner::Conversation) => self.vc_end(false),
            Some(EscOwner::Voice) => self.voice_cancel(),
            Some(EscOwner::Region) => self.region_end(None),
            Some(EscOwner::Agent) => self.agent_escape(),
            Some(EscOwner::AgentConfirm) => self.agent_resolve(false),
            Some(EscOwner::Popup) => {
                if self.cs.editing && self.cs.kind == "result" {
                    self.end_edit(true);
                } else {
                    self.dismiss();
                }
            }
            None => {}
        }
    }

    fn update_ticking(&self) {
        let on = self.flash_hide.is_some()
            || self.spot_hide.is_some()
            || self.speech.win.as_ref().is_some_and(|c| c.visible)
            || self.voice.phase != voice::Phase::Idle
            || self.vc.busy()
            || self.voice.blocked
            || self.region.is_some()
            || self.agent.finish_pending()
            || self.ring.as_ref().is_some_and(|r| r.visible)
            || self.badge.as_ref().is_some_and(|b| b.visible)
            || self.card.as_ref().is_some_and(|c| c.visible);
        self.ticking.store(on, Ordering::SeqCst);
    }

    fn sync_mouse_hook(&self, cfg: &Settings) {
        let mode = match cfg.mouse_trigger {
            MouseTrigger::Off => wheel::TriggerMode::Off,
            MouseTrigger::AltRight => wheel::TriggerMode::AltRight,
            MouseTrigger::CtrlRight => wheel::TriggerMode::CtrlRight,
            MouseTrigger::Middle => wheel::TriggerMode::Middle,
            MouseTrigger::RightHold => wheel::TriggerMode::RightHold,
        };
        let proxy = self.proxy.clone();
        wheel::configure(cfg.selection_button, mode, cfg.hold_ms.into(), move |e| {
            let _ = proxy.send_event(match e {
                wheel::MouseEv::Wheel(d) => Ev::Wheel(d),
                wheel::MouseEv::Click => Ev::RingClick,
                wheel::MouseEv::Dismiss => Ev::DismissRing,
                wheel::MouseEv::DismissBadge => Ev::DismissBadge,
                wheel::MouseEv::QuickOpen(x, y) => Ev::QuickOpen(x, y),
                wheel::MouseEv::HoldRelease => Ev::HoldRelease,
                wheel::MouseEv::SelectionCandidate(x, y, text_cur) => {
                    Ev::SelectionCandidate(x, y, text_cur)
                }
            });
        });
    }

    // ---- ring ----------------------------------------------------------------------------------

    fn cancel_ring_work(&mut self) {
        if let Some(job) = self.rs.job.take() {
            job.cancel.cancel();
            self.screen_tool = false;
            if self.manual.is_some() && self.manual_speech.is_none() {
                self.settle_manual(String::new());
            }
        }
        self.release_escape(EscOwner::RingWork);
    }
    fn begin_ring_work(&mut self) -> pipeline::Invocation {
        self.cancel_ring_work();
        if self.cs.owner.is_some() {
            self.close_popup();
        }
        self.rs.next_job += 1;
        let job = pipeline::Invocation {
            id: self.rs.next_job,
            cancel: self.shared.begin(),
        };
        self.rs.job = Some(job.clone());
        job
    }
    fn handoff(&mut self, job: pipeline::Invocation) -> pipeline::RingRun {
        self.claim_escape(EscOwner::RingWork);
        pipeline::RingRun {
            shared: self.shared.clone(),
            job,
        }
    }

    fn ring_open(&self) -> bool {
        self.ring.as_ref().is_some_and(|r| r.visible)
    }

    fn toggle_ring(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if self.tutorial.as_ref().is_some_and(|t| t.visible)
            || self.screen_tool
            || self.voice_busy()
        {
            return;
        }
        self.stop_speaking(); // opening the ring takes over Esc, so any speech stops first
        if self.ring_open() {
            self.ring_hide();
        } else {
            self.badge_hide();
            self.ring_show(target, RingSource::Capture);
            self.flash(target); // after the ring, so the brackets sit above it
        }
    }

    /// The brackets, if Highlight pointer is on.
    fn flash(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if self.shared.store.load_settings().highlight_pointer {
            self.flash_pointer(target);
        }
    }

    /// The read-aloud and translate-and-read shortcuts. Pressing one again while speaking stops it.
    fn speak_key(&mut self, target: &EventLoopWindowTarget<Ev>, translate: bool) {
        if self.tutorial.as_ref().is_some_and(|t| t.visible) || self.voice_busy() {
            return;
        }
        if self.is_speaking() {
            return self.stop_speaking();
        }
        if self.capturing || self.screen_tool {
            return;
        }
        self.capturing = true;
        self.flash(target);
        let shared = self.shared.clone();
        let cfg = shared.store.load_settings();
        let pending = self
            .speech
            .watch_selection(SpeechRoute::read(&cfg, translate));
        let translate_approved = !translate || {
            let (pid, _) = orbit_core::settings::action_route(&cfg, "translate");
            let to = orbit_core::destination::destination(pid, &cfg.custom_url);
            shared.store.destination_approved(&to.host)
        };
        let has_gemini_key = shared.store.key("gemini").is_some();
        self.rt.spawn(speech::warm_voice(
            cfg.tts_provider,
            has_gemini_key,
            translate_approved,
        ));
        self.rt
            .spawn(pipeline::run_speak_capture(shared, translate, cfg, pending));
    }

    /// Flashes corner brackets around the pointer; the page restarts its animation each time.
    pub(crate) fn flash_pointer(&mut self, target: &EventLoopWindowTarget<Ev>) {
        const SIZE: f64 = 96.0; // square window centred on the pointer
        if self.flash.is_none() {
            let html = include_str!("../../../ui/pointer-flash/flash.html");
            let f = Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Flash,
                html,
                (SIZE, SIZE),
            );
            f.click_through();
            self.flash = Some(f);
        }
        let (cx, cy) = screen::cursor();
        let s = screen::monitor_at(cx, cy).scale;
        let side = (SIZE * s).round();
        if let Some(f) = self.flash.as_mut() {
            f.set_bounds(
                (cx - side / 2.0) as i32,
                (cy - side / 2.0) as i32,
                side as u32,
                side as u32,
            );
            f.show();
            f.eval("play()"); // after show: a hidden page does not run animations
        }
        self.flash_hide = Some(Instant::now() + Duration::from_millis(650));
        self.update_ticking();
    }

    // ---- paste box -----------------------------------------------------------------------------

    /// Opens a small paste box; the answer is the text, or "" if cancelled.
    fn ask_text(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        tx: tokio::sync::oneshot::Sender<String>,
        route: Option<Arc<speech::PendingSelection>>,
        composer: Option<Composer>,
    ) {
        if route.as_ref().is_some_and(|r| !r.valid(&self.shared.store)) {
            return; // dropping the sender cancels a request queued before a route change
        }
        self.settle_manual(String::new()); // a box that is already open is abandoned
        self.manual_generation += 1;
        const W: f64 = 468.0; // card 420 plus a 24px transparent margin for its shadow
        let h = if composer.is_some() { 356.0 } else { 316.0 };
        let mode = match &composer {
            None => "",
            Some(c) if c.write => "write",
            _ => "ask",
        };
        let reference = match &composer {
            Some(c) if c.reference.is_some() => {
                if c.screen {
                    "screen"
                } else {
                    "selection"
                }
            }
            _ => "",
        };
        let html = include_str!("../../../ui/manual-input/manual.html")
            .replace("{{mode}}", mode)
            .replace("{{reference}}", reference);
        self.composer = composer;
        let mut w = Overlay::new(
            target,
            self.proxy.clone(),
            &mut self.web,
            Win::Manual(self.manual_generation),
            &html,
            (W, h),
        );
        let (cx, cy) = screen::cursor();
        let m = screen::monitor_at(cx, cy);
        let (pw, ph) = ((W * m.scale).round(), (h * m.scale).round());
        w.set_bounds(
            (m.work.x + (m.work.w - pw) / 2.0) as i32,
            (m.work.y + (m.work.h - ph) / 2.0) as i32,
            pw as u32,
            ph as u32,
        );
        w.show_focused();
        self.manual = Some(w);
        self.manual_tx = Some(tx);
        self.manual_speech = route;
    }

    fn settle_manual(&mut self, text: String) {
        self.composer = None;
        self.manual = None;
        self.manual_speech = None;
        if let Some(tx) = self.manual_tx.take() {
            let _ = tx.send(text);
        }
    }

    /// Opens the menu with an explicit text source (pre-captured, screen OCR, or captured on open).
    fn ring_show(&mut self, target: &EventLoopWindowTarget<Ev>, source: RingSource) {
        // Pin focus now, but never wait for the field observation before showing the menu.
        self.cancel_ring_work();
        if let Some(cancel) = self.cs.replacing.take() {
            cancel.cancel();
        }
        let activated = if matches!(source, RingSource::Capture) {
            sys::capture::begin_selection()
        } else {
            None
        };
        let job = self.begin_ring_work();
        let cfg = self.shared.store.load_settings();
        let (from_screen, known_text, selection) = match source {
            RingSource::Capture => (false, None, None),
            RingSource::PreCaptured(t, field) => (false, Some(t), Some(field)),
            RingSource::ScreenText(t) => (true, Some(t), None),
        };

        let profile = self.rs.lookup.on_open(&cfg.context_profiles);
        self.rs
            .prepare(&cfg, profile, known_text.as_deref().filter(|_| from_screen));
        let style = cfg.menu_style;
        self.ensure_ring(target, style, self.rs.items.len());
        self.rs.zoom = f64::from(cfg.menu_scale) / 100.0;
        if let Some(r) = self.ring.as_ref() {
            r.zoom(self.rs.zoom); // the page scales; ring_place sizes the window to match
        }
        if self.rs.smart && !from_screen && known_text.is_some() {
            self.rs.finish_capture(known_text.as_deref());
        }
        let bounds = self.ring_place();
        self.ring_send(true);
        if let Some(r) = self.ring.as_mut() {
            r.show();
        }
        self.bind_nav_keys();
        self.rs.wheel = Default::default();
        sys::wheel::set_ring_active(true, bounds);
        self.claim_escape(EscOwner::Menu);
        self.rs.hide_at = Some(Instant::now() + AUTO_HIDE);
        let (tx, rx) = watch::channel(None);
        self.rs.cap = Some(rx);
        if let Some(t) = known_text {
            let _ = tx.send(Some((t, selection)));
        } else {
            let shared = self.shared.clone();
            std::thread::spawn(move || {
                let live = || !job.cancel.is_cancelled() && !tx.is_closed();
                if !live() {
                    return;
                }
                let captured = activated.and_then(|pending| {
                    let field = pending.finish()?;
                    let text = shared.capture.capture_bound(&field, live)?;
                    if !live() {
                        return None;
                    }
                    Some((text, Some(pipeline::Origin::capture(&cfg, field))))
                });
                if !live() {
                    return;
                }
                let status = captured.as_ref().map(|(t, _)| t.clone());
                let _ = tx.send(captured);
                shared.send(Ev::Scoped(job.id, Box::new(Ev::Captured(status))));
            });
        }
        self.update_ticking();
    }

    /// Creates the ring window for a style (hidden) unless one for that style exists.
    fn ensure_ring(&mut self, target: &EventLoopWindowTarget<Ev>, style: MenuStyle, count: usize) {
        if self.rs.style != Some(style) {
            self.ring = None; // the other style is a different page
        }
        if self.ring.is_none() {
            let (w, h) = menu_size(style, count);
            let html = match style {
                MenuStyle::List => include_str!("../../../ui/radial-menu/list.html"),
                MenuStyle::Arc => include_str!("../../../ui/radial-menu/arc.html"),
                MenuStyle::Dock => include_str!("../../../ui/radial-menu/dock.html"),
                MenuStyle::Ring => include_str!("../../../ui/radial-menu/menu.html"),
            };
            let r = Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Ring,
                html,
                (w, h),
            );
            // Linux keeps the keyboard-and-wheel ring: clicks go to the app underneath, as before.
            #[cfg(target_os = "linux")]
            r.click_through();
            self.ring = Some(r);
            self.rs.style = Some(style);
        }
    }

    /// Builds the windows the first shortcut press needs, hidden, so it does not wait for WebView2 to start.
    fn warm_up(&mut self, target: &EventLoopWindowTarget<Ev>) {
        let cfg = self.shared.store.load_settings();
        let count = ring_actions(&cfg.custom_actions, &cfg.builtin_overrides).len() + TOOLS.len();
        self.ensure_ring(target, cfg.menu_style, count);
        self.ensure_card(target);
        self.apply_theme(&cfg);
        self.companion_sync(target);
    }

    fn ring_send(&mut self, reveal: bool) {
        let actions: Vec<Value> = self
            .rs
            .items
            .iter()
            .map(|a| {
                let subs: Vec<Value> = a
                    .subs
                    .iter()
                    .map(|b| json!({"id": b.id, "label": b.label, "icon": b.icon}))
                    .collect();
                json!({"id": a.id, "label": a.label, "icon": a.icon, "subs": subs})
            })
            .collect();
        let payload = json!({"capture":self.rs.smart.then(||self.rs.capture.label()),"invocation":self.rs.open_id,"actions": actions, "index": self.rs.index, "sub": self.rs.sub, "reveal": reveal,
            "origin": [self.rs.origin.0, self.rs.origin.1], "down": self.rs.down});
        if let Some(r) = self.ring.as_mut() {
            r.emit("menu-state", &payload);
        }
    }

    fn ring_hide(&mut self) {
        if self.rs.cap.is_some() {
            self.cancel_ring_work();
        }
        self.rs.catalog.clear();
        self.rs.library.clear();
        self.rs.cap = None;
        self.rs.profile_id = None;
        self.rs.open_id += 1; // a capture still in flight must not reorder a closed ring
        self.rs.hide_at = None;
        self.unbind_nav_keys();
        sys::wheel::set_ring_active(false, None);
        self.release_escape(EscOwner::Menu);
        if let Some(r) = self.ring.as_mut() {
            r.hide();
        }
        self.update_ticking();
    }

    fn on_captured(&mut self, text: Option<String>) {
        if self.ring_open() && self.rs.finish_capture(text.as_deref()) {
            self.ring_send(false);
        }
    }

    fn ring_place(&mut self) -> Option<sys::wheel::RectI> {
        let style = self.rs.style?;
        let (cx, cy) = screen::cursor();
        let m = screen::monitor_at(cx, cy);
        let s = m.scale * self.rs.zoom;
        // Reserve sub-action space even before a delayed classification changes the page.
        let subs = if self.rs.smart {
            &self.rs.library
        } else {
            &self.rs.items
        }
        .iter()
        .any(|a| !a.subs.is_empty());
        let (w, h) = with_sub_room(style, menu_size(style, self.rs.items.len()), subs);
        let status = if self.rs.smart { 44.0 } else { 0.0 };
        let w = if self.rs.smart && style == MenuStyle::Dock {
            w.max(248.0)
        } else {
            w
        };
        let h = h + status;
        let (pw, ph) = (w * s, h * s);
        let area = Rect {
            x: m.work.x,
            y: m.work.y,
            width: m.work.w,
            height: m.work.h,
        };
        let (x, y) = match style {
            MenuStyle::List => {
                let p = place_popup(Pt { x: cx, y: cy }, area, pw, ph, 0.0, LIST_OFFSET * s);
                (p.x, p.y)
            }
            MenuStyle::Arc | MenuStyle::Dock => {
                let p = if style == MenuStyle::Arc {
                    place_arc(
                        cx,
                        cy,
                        Rect {
                            height: area.height - status * s,
                            ..area
                        },
                        s,
                        w,
                    )
                } else {
                    place_dock(cx, cy, area, s, (w, h))
                };
                self.rs.origin = p.origin;
                self.rs.down = p.down;
                (p.x, p.y)
            }
            MenuStyle::Ring => (
                (clamp(cx - RING * s / 2.0, m.work.x, m.work.x + m.work.w - pw)).round(),
                (clamp(cy - RING * s / 2.0, m.work.y, m.work.y + m.work.h - ph)).round(),
            ),
        };
        let (bx, by, bw, bh) = (x as i32, y as i32, pw.round() as u32, ph.round() as u32);
        if let Some(r) = self.ring.as_ref() {
            r.set_bounds(bx, by, bw, bh);
        }
        Some(sys::wheel::RectI {
            x: bx,
            y: by,
            w: bw as i32,
            h: bh as i32,
        })
    }

    fn ring_ipc(&mut self, v: &Value) {
        if !self.ring_open() {
            return;
        }
        let ch = v["ch"].as_str().unwrap_or("");
        if v["invocation"].as_u64() != Some(self.rs.open_id) {
            return;
        }
        match ch {
            "ring-touch" if self.rs.smart => self.rs.touched = true,
            "ring-hover" | "ring-pick" => {
                let Some((i, sub)) = self.rs.resolve_pick(v) else {
                    return;
                };
                sys::wheel::disarm_click();
                self.rs.touched = true;
                if ch == "ring-pick" {
                    self.pick(i, sub, v["a"][2].as_bool() == Some(true));
                } else {
                    self.rs.index = i;
                    self.rs.sub = sub;
                    self.rs.hide_at = Some(Instant::now() + AUTO_HIDE);
                }
            }
            "ring-dismiss" => self.ring_hide(),
            _ => {}
        }
    }

    // ---- floating selection badge --------------------------------------------------------------

    fn ensure_badge(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if self.badge.is_none() {
            let html = include_str!("../../../ui/selection-badge/badge.html");
            self.badge = Some(Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Badge,
                html,
                (BADGE_W, BADGE_H),
            ));
            // Made after warm-up, so it takes Orbit's Theme setting itself (Light on a dark Windows, for example).
            if let Some(b) = self.badge.as_ref() {
                platform::set_view_theme(&b.view, &b.window, self.theme);
            }
        }
    }

    fn badge_hide(&mut self) {
        self.badge_gen += 1;
        self.badge_hide_at = None;
        self.badge_hovered = false;
        self.badge_text = None;
        wheel::set_badge_rect(None);
        if let Some(b) = self.badge.as_mut() {
            b.hide();
        }
        self.update_ticking();
    }

    fn badge_blocked(&self, cfg: &Settings) -> bool {
        if !cfg.selection_button || self.ring_open() || self.manual.is_some() {
            return true;
        }
        if self.screen_tool || self.capturing || self.region.is_some() {
            return true;
        }
        if self.voice_busy() || self.agent_busy() || keys::foreground_is_self() {
            return true;
        }
        if self.card.as_ref().is_some_and(|c| c.visible) {
            return true;
        }
        self.tutorial.as_ref().is_some_and(|t| t.visible)
    }

    fn on_selection_candidate(&mut self, x: i32, y: i32, is_text_cursor: bool) {
        let activated = sys::keys::grab_foreground();
        let cfg = self.shared.store.load_settings();
        if self.badge_blocked(&cfg) {
            return;
        }
        self.badge_gen = self.badge_gen.wrapping_add(1);
        let gen = self.badge_gen;
        let Some(origin) = sys::capture::selection_source()
            .filter(|f| f.hwnd() == activated)
            .map(|field| pipeline::Origin::capture(&cfg, field))
        else {
            return;
        };
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            // Let the source app finish committing the drag/double-click selection to UIA.
            std::thread::sleep(Duration::from_millis(90));
            if !origin.field.current() {
                return;
            }
            let text = match shared.capture.probe_selection_at(x, y) {
                SelectionProbe::Text(text) => text,
                SelectionProbe::Empty if is_text_cursor => String::new(),
                _ => return,
            };
            if origin.field.matches_text(&text) && origin.field.current() {
                shared.send(Ev::ShowBadge(gen, x, y, text, origin));
            }
        });
    }

    fn show_badge(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        gen: u64,
        x: i32,
        y: i32,
        text: String,
        origin: pipeline::Origin,
    ) {
        if gen != self.badge_gen || !origin.field.current() {
            return;
        }
        let cfg = self.shared.store.load_settings();
        if self.badge_blocked(&cfg) {
            return;
        }
        self.ensure_badge(target);
        let m = screen::monitor_at(x as f64, y as f64);
        let s = m.scale;
        let (pw, ph) = (BADGE_W * s, BADGE_H * s);
        let area = Rect {
            x: m.work.x,
            y: m.work.y,
            width: m.work.w,
            height: m.work.h,
        };
        let p = place_popup(
            Pt {
                x: x as f64,
                y: y as f64,
            },
            area,
            pw,
            ph,
            0.0,
            BADGE_OFFSET * s,
        );
        let (bx, by, bw, bh) = (
            p.x.round() as i32,
            p.y.round() as i32,
            pw.round() as u32,
            ph.round() as u32,
        );
        // Word: Translate, sentence: Explain, paragraph: Summarize. Falls back to the first visible action if that one
        // is hidden. Only the kind is derived; the text is never logged.
        let actions = ring_actions(&cfg.custom_actions, &cfg.builtin_overrides);
        let want = badge_action(classify_selection(Some(&text)));
        let pick = actions.iter().find(|a| a.id == want).or(actions.first());
        let label = pick.map_or("Translate".to_string(), |a| a.label.clone());
        self.badge_pick = pick.map_or("translate".to_string(), |a| a.id.clone());
        self.badge_text = Some((text, origin));
        self.badge_hovered = false;
        self.badge_hide_at = Some(Instant::now() + Duration::from_secs(4));
        if let Some(b) = self.badge.as_mut() {
            b.set_bounds(bx, by, bw, bh);
            b.emit("badge-show", &json!({ "label": label,"invocation":gen }));
            b.show();
        }
        wheel::set_badge_rect(Some(wheel::RectI {
            x: bx,
            y: by,
            w: bw as i32,
            h: bh as i32,
        }));
        self.update_ticking();
    }

    fn badge_ipc(&mut self, target: &EventLoopWindowTarget<Ev>, v: &Value) {
        if v["invocation"].as_u64() != Some(self.badge_gen) || self.badge_text.is_none() {
            return;
        }
        match v["ch"].as_str().unwrap_or("") {
            "badge-open" | "badge-run" => {
                let Some((text, origin)) = self.badge_text.take() else {
                    return;
                };
                self.badge_hide();
                if !origin.field.current() || !origin.field.matches_text(&text) {
                    return;
                }
                self.stop_speaking();
                if v["ch"] == "badge-open" {
                    self.ring_show(target, RingSource::PreCaptured(text, origin));
                    self.flash(target);
                } else {
                    let (_, rx) = watch::channel(Some((text, Some(origin))));
                    let job = self.begin_ring_work();
                    let run = self.handoff(job);
                    self.rt.spawn(pipeline::run_pick(
                        run,
                        self.badge_pick.clone(),
                        Some(rx),
                        false,
                        v["a"][0].as_bool() == Some(true),
                    ));
                }
            }
            "badge-hover" => {
                let inside = v["a"][0].as_bool().unwrap_or(false);
                self.badge_hovered = inside;
                if !inside && self.badge.as_ref().is_some_and(|b| b.visible) {
                    self.badge_hide_at = Some(Instant::now() + Duration::from_millis(2500));
                }
            }
            _ => {}
        }
    }

    fn bind_nav_keys(&mut self) {
        self.unbind_nav_keys();
        let n = self.rs.items.len().min(MAX_NUMBER_KEYS);
        let mut ids = vec![];
        let mut keys: Vec<(String, Nav)> = vec![
            ("Up".into(), Nav::Up),
            ("Left".into(), Nav::Up),
            ("Down".into(), Nav::Down),
            ("Right".into(), Nav::Down),
            ("Enter".into(), Nav::Enter),
            ("Control+Enter".into(), Nav::Preview),
        ];
        keys.extend((0..n).map(|i| ((i + 1).to_string(), Nav::Digit(i))));
        for (k, nav) in keys {
            if let Some(id) = self.reg(&k, Target::Nav(nav)) {
                ids.push(id);
            }
        }
        self.rs.nav_ids = ids;
    }

    fn unbind_nav_keys(&mut self) {
        for id in std::mem::take(&mut self.rs.nav_ids) {
            self.unregister(id);
        }
    }

    fn nav(&mut self, n: Nav) {
        if !self.ring_open() || self.rs.items.is_empty() {
            return;
        }
        match n {
            Nav::Up | Nav::Down => {
                self.rs.touched = true;
                let counts: Vec<usize> = self.rs.items.iter().map(|a| a.subs.len()).collect();
                (self.rs.index, self.rs.sub) =
                    step(&counts, (self.rs.index, self.rs.sub), n == Nav::Down);
                self.ring_send(false);
            }
            Nav::Enter | Nav::Preview => self.pick(self.rs.index, self.rs.sub, n == Nav::Preview),
            Nav::Digit(i) => {
                self.rs.touched = true;
                self.pick(i, None, false);
            }
        }
    }

    /// Wheel up moves back, wheel down moves on, one action per notch.
    /// After a wheel step, clicking anywhere runs the highlighted action until the pointer moves onto another action.
    fn wheel(&mut self, delta: i32) {
        if !self.ring_open() {
            return;
        }
        let steps = self.rs.wheel.add(delta);
        let nav = if steps > 0 { Nav::Up } else { Nav::Down };
        for _ in 0..steps.unsigned_abs() {
            self.nav(nav);
        }
        if steps != 0 {
            sys::wheel::arm_click();
        }
    }

    /// Runs action `i`, or its sub-option `sub` when one is given (#133).
    fn pick(&mut self, i: usize, sub: Option<usize>, manual: bool) {
        let Some(top) = self.rs.items.get(i) else {
            return;
        };
        let Some(job) = self.rs.job.clone().filter(|j| !j.cancel.is_cancelled()) else {
            return;
        };
        let Some(a) = sub.map_or(Some(top), |k| top.subs.get(k)).cloned() else {
            return;
        };
        if matches!(a.id.as_str(), "@more" | "@back") {
            if self.rs.change_page(&a.id) {
                let bounds = self.ring_place();
                sys::wheel::set_ring_active(true, bounds);
                self.bind_nav_keys();
                self.rs.hide_at = Some(Instant::now() + AUTO_HIDE);
                self.ring_send(true);
            }
            return;
        }
        let cap = self.rs.cap.take();
        self.ring_hide();
        let shared = self.handoff(job);
        let from_screen = std::mem::take(&mut self.rs.from_screen);
        self.rt
            .spawn(pipeline::run_pick(shared, a.id, cap, from_screen, manual));
    }

    // ---- result card ---------------------------------------------------------------------------

    fn ensure_card(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if self.card.is_none() {
            let html = include_str!("../../../ui/result-popup/result.html");
            self.card = Some(Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Card,
                html,
                (W, H_MAX),
            ));
        }
    }

    /// Moves the card only when the target changed, so following never flickers.
    fn card_place(&mut self, height: f64) {
        let (w, height) = self.cs.user_size.unwrap_or((W, height));
        self.cs.cur_height = height;
        let (cx, cy) = if self.cs.following {
            screen::cursor()
        } else {
            self.cs.anchor
        };
        let m = screen::monitor_at(cx, cy);
        let s = m.scale;
        let area = Rect {
            x: m.work.x,
            y: m.work.y,
            width: m.work.w,
            height: m.work.h,
        };
        let p = place_popup(
            Pt { x: cx, y: cy },
            area,
            (w - 2.0 * M) * s,
            (height - 2.0 * M) * s,
            M * s,
            OFFSET * s,
        );
        let (x, y) = self.cs.moved.unwrap_or((p.x as i32, p.y as i32));
        if let Some(c) = self.card.as_ref() {
            c.set_bounds(x, y, (w * s).round() as u32, (height * s).round() as u32);
        }
    }

    /// The card may use up to 70% of the work area's height (at least H_MAX, at most H_CAP) so most answers fit without scrolling.
    fn max_height(&self) -> f64 {
        let (cx, cy) = if self.cs.following {
            screen::cursor()
        } else {
            self.cs.anchor
        };
        let m = screen::monitor_at(cx, cy);
        (m.work.h / m.scale * 0.7).floor().clamp(H_MAX, H_CAP)
    }

    fn arm_auto_close(&mut self, d: Duration) {
        self.cs.close_at = Some(Instant::now() + d);
    }

    fn clear_auto_close(&mut self) {
        self.cs.close_at = None;
        self.cs.close_left = None;
    }

    fn show_popup(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        popup: Popup,
        cancel: Option<CancellationToken>,
    ) {
        self.show_scoped_popup(target, popup, cancel, None);
    }
    fn show_scoped_popup(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        mut popup: Popup,
        cancel: Option<CancellationToken>,
        scope: Option<u64>,
    ) {
        if let Popup::Confirm { id, .. } = &popup {
            if !self.shared.confirming(*id) {
                return;
            }
            self.cs.confirmation_id = *id;
        }
        if matches!(popup, Popup::Review { .. })
            && cancel.as_ref().is_none_or(CancellationToken::is_cancelled)
        {
            return;
        }
        if self.cs.owner.is_some() && scope != self.cs.owner {
            self.dismiss();
        }
        self.cs.owner = scope;
        if self.cs.kind == "confirm" && popup.kind() != "confirm" {
            self.shared
                .answer_destination(self.cs.confirmation_id, false);
        }
        self.take_review();
        self.end_edit(false);
        self.cs.cancel = cancel;
        self.retire_replace();
        self.cs.last_text.clear();
        if let Popup::Result { text, replace, .. } = &mut popup {
            if replace.as_ref().is_some_and(|f| !f.current()) {
                *replace = None;
            }
            self.cs.replace = replace.clone();
            self.cs.last_text = text.clone();
        }
        let kind = popup.kind();
        self.cs.kind = kind;
        self.companion_card(kind);
        self.cs.expanded = false;
        self.ensure_card(target);
        let cfg = self.shared.store.load_settings();
        let seconds = if matches!(kind, "loading" | "confirm" | "review") {
            0
        } else {
            cfg.popup_auto_close_seconds as u32
        };
        self.cs.close_seconds = seconds;
        let mut payload = popup.take_json();
        payload["invocation"] = json!(self.cs.generation);
        payload["autoCloseSeconds"] = json!(seconds);
        payload["fixedHeight"] = json!(FIXED_H - 2.0 * M);
        payload["fontSize"] = json!(cfg.popup_font_size);
        payload["textAlign"] = json!(cfg.popup_text_align);
        payload["textDir"] = json!(cfg.popup_text_dir);
        self.cs.user_size = (cfg.popup_width > 0 && cfg.popup_height > 0).then(|| {
            (
                f64::from(cfg.popup_width) + 2.0 * M,
                f64::from(cfg.popup_height) + 2.0 * M,
            )
        });
        if kind == "review" {
            self.cs.user_size = None;
        }
        payload["userSized"] = json!(self.cs.user_size.is_some());
        let visible = self.card.as_ref().is_some_and(|c| c.visible);
        if let Some(c) = self.card.as_mut() {
            c.emit("popup-state", &payload);
        }
        if kind == "loading" || !visible {
            self.cs.pinned = false; // a new request starts following again; its result keeps what streaming decided
        }
        self.cs.following = kind != "review" && cfg.popup_follow_pointer && !self.cs.pinned;
        if !visible {
            self.cs.moved = None; // a dragged card goes back to opening at the pointer
            self.cs.anchor = screen::cursor();
            self.card_place(if kind == "result" { FIXED_H } else { H_MIN });
            if let Some(c) = self.card.as_mut() {
                c.show();
            }
        }
        self.clear_auto_close();
        if seconds > 0 {
            self.arm_auto_close(Duration::from_secs(seconds as u64));
        }
        let can_replace = self.cs.replace.is_some();
        self.bind_popup_keys(
            kind == "result",
            matches!(popup, Popup::Error { fix: true, .. }),
            can_replace,
            kind == "confirm",
        );
        if let Popup::Review { handle, .. } = popup {
            if handle.flow == orbit_core::privacy::Flow::Chat {
                if let Some(c) = self.chat.as_mut() {
                    c.emit("chat-review", &json!({"active": true}));
                }
            }
            self.cs.review = Some(handle);
        }
        self.update_ticking();
    }

    // Plain Enter must never approve an unfocused consent card.
    fn bind_popup_keys(&mut self, copy: bool, settings: bool, replace: bool, send: bool) {
        self.unbind_popup_keys();
        let mut ids = vec![];
        let mut want: Vec<(&str, PopupKey)> = vec![];
        if copy {
            want.push(("Control+Alt+C", PopupKey::Copy));
        }
        if replace {
            want.push(("Control+Alt+V", PopupKey::Replace));
        }
        if settings {
            want.push(("Control+Alt+S", PopupKey::Settings));
        }
        if copy || send || self.cs.kind == "review" {
            want.push(("Control+Alt+F", PopupKey::Follow));
        }
        want.push(("Control+Alt+D", PopupKey::Dismiss));
        for (a, k) in want {
            if let Some(id) = self.reg(a, Target::Popup(k)) {
                ids.push(id);
            }
        }
        self.cs.key_ids = ids;
        self.claim_escape(EscOwner::Popup); // Esc closes the box any time before its timer ends; while typing it only closes the input
    }

    fn unbind_popup_keys(&mut self) {
        for id in std::mem::take(&mut self.cs.key_ids) {
            self.unregister(id);
        }
        self.release_escape(EscOwner::Popup);
    }

    fn popup_key(&mut self, k: PopupKey) {
        match k {
            PopupKey::Copy => {
                if !self.cs.last_text.is_empty() {
                    clipboard::set_text(&self.cs.last_text);
                }
                self.close_popup();
            }
            PopupKey::Replace => {
                if self.cs.kind != "result" || self.cs.last_text.is_empty() || self.cs.editing {
                    return;
                }
                let Some(field) = self.cs.replace.take() else {
                    return;
                };
                let text = self.cs.last_text.clone();
                self.clear_auto_close();
                let generation = self.cs.generation;
                let live = CancellationToken::new();
                self.cs.replacing = Some(live.clone());
                let shared = self.shared.clone();
                std::thread::spawn(move || {
                    let current = || {
                        !live.is_cancelled()
                            && field.editable()
                            && field.current()
                            && !live.is_cancelled()
                    };
                    let ok = current() && shared.capture.replace_selection_if(&text, current);
                    shared.send(Ev::Replaced(generation, ok));
                });
            }
            PopupKey::Follow => self.start_edit(),
            PopupKey::Dismiss => self.dismiss(),
            PopupKey::Settings => {
                self.close_popup();
                let _ = self.proxy.send_event(Ev::OpenSettings);
            }
        }
    }

    fn retire_replace(&mut self) {
        self.cs.generation += 1;
        self.cs.replace = None;
        if let Some(t) = self.cs.replacing.take() {
            t.cancel();
        }
    }

    fn replaced(&mut self, generation: u64, ok: bool) {
        if self.cs.generation != generation || self.cs.replacing.take().is_none() {
            return;
        }
        if ok {
            self.close_popup();
            return;
        }
        self.bind_popup_keys(true, false, false, false);
        if let Some(c) = self.card.as_mut() {
            c.emit("replace-blocked",&json!({"invocation":generation,"reason":"Could not verify the selection or clipboard. Check the original field before copying."}));
        }
    }

    fn dismiss(&mut self) {
        if self.cs.owner.is_some() {
            self.cancel_ring_work();
        }
        // Dropping the unanswered channel stops review. Keep the turn token live
        // until Companion has handled its stopped event and restored the draft.
        if self.cs.review.is_some() {
            return self.close_popup();
        }
        if let Some(c) = &self.cs.cancel {
            c.cancel();
        }
        self.close_popup();
    }

    // Finish the Chat UI state even when the caller needs the handle to send a decision.
    fn take_review(&mut self) -> Option<pipeline::ReviewHandle> {
        let review = self.cs.review.take();
        if review
            .as_ref()
            .is_some_and(|r| r.flow == orbit_core::privacy::Flow::Chat)
        {
            if let Some(c) = self.chat.as_mut() {
                c.emit("chat-review", &json!({"active": false}));
            }
        }
        review
    }

    pub(crate) fn close_popup(&mut self) {
        self.take_review();
        if self.cs.kind == "review" {
            if let Some(c) = self.card.as_mut() {
                c.emit("review-clear", &json!({"invocation":self.cs.generation}));
            }
        }
        self.shared
            .answer_destination(self.cs.confirmation_id, false);
        self.end_edit(false);
        self.retire_replace();
        self.cs.owner = None;
        self.cs.last_text.clear();
        self.clear_auto_close();
        self.unbind_popup_keys();
        self.cs.grab = None;
        if let Some(c) = self.card.as_mut() {
            c.hide();
        }
        self.companion_thinking(false);
        self.update_ticking();
    }

    // Explicit keyboard access to follow-up or review. Copy, Replace and Esc stay global
    // shortcuts, so they work while typing. The countdown and the pointer-follow stop, or the box would vanish or dodge mid-sentence.
    fn start_edit(&mut self) {
        if self.cs.editing
            || self.cs.replacing.is_some()
            || !matches!(self.cs.kind, "result" | "review" | "confirm")
            || self.card.is_none()
        {
            return;
        }
        self.cs.editing = true;
        self.clear_auto_close();
        if self.cs.following {
            self.cs.anchor = screen::cursor();
            self.cs.following = false;
        }
        // Note the app that has focus first: when the card lets go, Windows would hand focus to the taskbar, not to that app.
        self.cs.fg = keys::grab_foreground();
        if let Some(c) = self.card.as_mut() {
            c.set_focusable(true);
            c.emit(
                "popup-edit",
                &json!({"invocation":self.cs.generation,"editing":true}),
            );
        }
    }

    fn end_edit(&mut self, restart_timer: bool) {
        if !self.cs.editing {
            return;
        }
        self.cs.editing = false;
        let mut had_focus = false;
        if let Some(c) = self.card.as_mut() {
            had_focus = c.is_focused();
            c.set_focusable(false);
            c.emit(
                "popup-edit",
                &json!({"invocation":self.cs.generation,"editing":false}),
            );
        }
        if had_focus {
            keys::restore_foreground(self.cs.fg);
        }
        if restart_timer && self.cs.close_seconds > 0 {
            self.arm_auto_close(Duration::from_secs(self.cs.close_seconds as u64));
        }
    }

    fn apply_popup_style(&mut self, a: &Value) {
        let Some(obj) = a.as_object() else {
            return;
        };
        let mut cfg = self.shared.store.load_settings();
        if let Some(sz) = obj.get("fontSize").and_then(Value::as_u64) {
            cfg.popup_font_size = (sz as u8).clamp(MIN_POPUP_FONT_SIZE, MAX_POPUP_FONT_SIZE);
        }
        if let Some(align) = obj
            .get("textAlign")
            .and_then(|v| serde_json::from_value::<PopupTextAlign>(v.clone()).ok())
        {
            cfg.popup_text_align = align;
        }
        if let Some(dir) = obj
            .get("textDir")
            .and_then(|v| serde_json::from_value::<PopupTextDir>(v.clone()).ok())
        {
            cfg.popup_text_dir = dir;
        }
        self.cs.pinned = true;
        if self.cs.following {
            self.cs.anchor = screen::cursor();
            self.cs.following = false;
        }
        let _ = self.shared.store.save_settings(&cfg);
    }

    fn apply_popup_size(&mut self, a: &Value) {
        let Some(content) = a.as_f64().filter(|v| v.is_finite()) else {
            return;
        };
        let needed = (content + 2.0 * M).round();
        if let Some((_, h)) = self.cs.user_size {
            // A card the user sized keeps that size and scrolls; it stops dodging the pointer once the text outgrows it.
            if needed > h && !self.cs.pinned {
                self.cs.pinned = true;
                if self.cs.following {
                    self.cs.anchor = screen::cursor();
                    self.cs.following = false;
                }
            }
            return;
        }
        let fixed = self.cs.kind == "result" && !self.cs.expanded && !self.cs.editing;
        let max = if fixed { FIXED_H } else { self.max_height() };
        let height = needed.max(H_MIN).min(max);
        // Text taller than the box has to be scrolled, while streaming as well as in the finished answer. A card that
        // keeps dodging the pointer can never be reached, so it stays put.
        if needed > max.min(FIXED_H) && !self.cs.pinned {
            self.cs.pinned = true;
            if self.cs.following {
                self.cs.anchor = screen::cursor();
                self.cs.following = false;
            }
        }
        let s = screen::monitor_at(screen::cursor().0, screen::cursor().1).scale;
        if self
            .card
            .as_ref()
            .is_some_and(|c| c.height() != (height * s).round() as u32)
        {
            self.card_place(height);
        }
    }

    fn apply_popup_hover(&mut self, a: &Value) {
        match a.as_bool() {
            Some(true) => {
                if let Some(at) = self.cs.close_at.take() {
                    self.cs.close_left = Some(at.saturating_duration_since(Instant::now()));
                }
            }
            Some(false) => {
                if let Some(left) = self.cs.close_left.take().filter(|d| !d.is_zero()) {
                    self.arm_auto_close(left);
                }
            }
            None => {}
        }
    }

    /// Header drag moves the card, the corner grip resizes it (#141, #142). The page only says start and end; the tick follows
    /// the real pointer, so the card never needs focus and the source app keeps the keyboard.
    fn popup_grab(&mut self, a: &Value) {
        let Some(c) = self.card.as_ref() else {
            return;
        };
        match a.as_str() {
            Some(kind @ ("move" | "resize")) => {
                self.cs.grab = Some(Grab {
                    resize: kind == "resize",
                    cursor: screen::cursor(),
                    bounds: c.bounds(),
                });
                self.cs.pinned = true;
                self.cs.following = false;
            }
            Some("end") => {
                let Some(g) = self.cs.grab.take() else {
                    return;
                };
                if g.resize {
                    if let Some((w, h)) = self.cs.user_size {
                        let mut cfg = self.shared.store.load_settings();
                        cfg.popup_width = (w - 2.0 * M).round() as u16;
                        cfg.popup_height = (h - 2.0 * M).round() as u16;
                        let _ = self.shared.store.save_settings(&cfg);
                    }
                }
            }
            Some("reset") => {
                self.cs.user_size = None;
                let mut cfg = self.shared.store.load_settings();
                (cfg.popup_width, cfg.popup_height) = (0, 0);
                let _ = self.shared.store.save_settings(&cfg);
                let h = if self.cs.kind == "result" {
                    FIXED_H
                } else {
                    H_MIN
                };
                self.card_place(h); // the page measures its text again and sends popup-size
            }
            _ => {}
        }
    }

    fn card_drag(&mut self, g: Grab) {
        let (cx, cy) = screen::cursor();
        let (dx, dy) = (
            (cx - g.cursor.0).round() as i32,
            (cy - g.cursor.1).round() as i32,
        );
        let (x, y, w, h) = g.bounds;
        let Some(c) = self.card.as_ref() else {
            return;
        };
        if g.resize {
            let m = screen::monitor_at(f64::from(x), f64::from(y));
            let s = m.scale;
            let max_w = (m.work.x + m.work.w - f64::from(x)).max(W_MIN * s);
            let max_h = (m.work.y + m.work.h - f64::from(y)).max(H_MIN * s);
            let nw = (f64::from(w) + f64::from(dx)).clamp(W_MIN * s, max_w);
            let nh = (f64::from(h) + f64::from(dy)).clamp(H_MIN * s, max_h);
            c.set_bounds(x, y, nw.round() as u32, nh.round() as u32);
            self.cs.user_size = Some((nw / s, nh / s));
            self.cs.cur_height = nh / s;
            self.cs.moved = Some((x, y));
        } else {
            c.set_bounds(x + dx, y + dy, w, h);
            self.cs.moved = Some((x + dx, y + dy));
        }
    }

    fn card_ipc(&mut self, msg: &Value) {
        if msg["invocation"].as_u64() != Some(self.cs.generation)
            || !self.card.as_ref().is_some_and(|c| c.visible)
        {
            return;
        }
        let ch = msg["ch"].as_str().unwrap_or("");
        let a = &msg["a"][0];
        match ch {
            "popup-review" if self.cs.kind == "review" => {
                let Some(review) = self.cs.review.as_ref() else {
                    return;
                };
                let Some(send) = review.decide(&msg["a"]) else {
                    return;
                };
                let review = self.take_review().unwrap();
                self.close_popup();
                self.shared.answer_review(review, send);
            }
            "popup-ask" => self.start_edit(),
            "popup-followup" => {
                if let Some(q) = a.as_str().filter(|q| {
                    self.cs.kind == "result"
                        && self.cs.editing
                        && !q.trim().is_empty()
                        && q.encode_utf16().count() <= 1000
                }) {
                    let owner = self.cs.owner;
                    let field = self.cs.replace.take();
                    self.end_edit(false);
                    if owner.is_none() {
                        self.close_popup();
                    }
                    let job = self.begin_ring_work();
                    let shared = self.handoff(job);
                    self.rt.spawn(pipeline::run_follow_up(
                        shared,
                        owner,
                        field,
                        q.to_string(),
                        msg["a"][1].as_bool() == Some(true),
                    ));
                }
            }
            "popup-copy" => {
                if let (Some(id), Some(c)) = (msg["id"].as_u64(), self.card.as_ref()) {
                    let ok =
                        !self.cs.last_text.is_empty() && clipboard::set_text(&self.cs.last_text);
                    c.resolve(id, &json!(ok));
                }
            }
            // Hover pauses the countdown. The window never takes focus but still receives mouse events.
            "popup-hover" => self.apply_popup_hover(a),
            "popup-cancel" if self.cs.owner.is_some() => self.dismiss(),
            "popup-cancel" => {
                if self.cs.kind == "confirm" {
                    self.close_popup();
                } else if let Some(c) = &self.cs.cancel {
                    c.cancel();
                }
            }
            "popup-send"
                if self.cs.kind == "confirm" && a.as_u64() == Some(self.cs.confirmation_id) =>
            {
                // Finish keyboard inspection before the worker rechecks the source.
                self.end_edit(false);
                self.shared
                    .answer_destination(self.cs.confirmation_id, true);
                self.close_popup();
            }
            "popup-expand" => {
                if let Some(open) = a.as_bool() {
                    self.cs.expanded = open; // the page re-measures right after and sends popup-size
                }
            }
            "popup-style" => self.apply_popup_style(a),
            "popup-settings" => {
                self.close_popup();
                let _ = self.proxy.send_event(Ev::OpenSettings);
            }
            // The page measures its own content so short states do not leave a void above the buttons.
            "popup-size" => self.apply_popup_size(a),
            "popup-grab" => self.popup_grab(a),
            _ => {}
        }
    }

    // ---- first-run tour and notice ----------------------------------------------------------------

    /// Full-screen guided tour. Keys, Esc and the page's own button end it.
    fn start_tutorial(&mut self, target: &EventLoopWindowTarget<Ev>, after_tour: bool) {
        if self.tutorial.as_ref().is_some_and(|t| t.visible) {
            return;
        }
        self.after_tour = after_tour;
        let cfg = self.shared.store.load_settings();
        let keys = orbit_core::tutorial::TourKeys {
            ring: &cfg.shortcut,
            speak: &cfg.speak_shortcut,
            translate: &cfg.translate_shortcut,
            voice: &cfg.voice_shortcut,
            agent: &cfg.agent_shortcut,
            chat: &cfg.chat_shortcut,
        };
        let steps = orbit_core::tutorial::build_steps(&keys, self.ui_lang);
        let (area, s) = screen::primary();
        let s = s * screen::text_scale(); // the page's CSS pixels grow with Windows text size
        let (w, h) = (area.w / s, area.h / s); // CSS px
                                               // Where the tray icon is, so the tour can point at it; a corner guess when it is not on this display.
        let tray = self
            .tray
            .rect()
            .map(|r| {
                (
                    r.position.x + r.size.width as f64 / 2.0,
                    r.position.y + r.size.height as f64 / 2.0,
                )
            })
            .filter(|(x, y)| {
                *x >= area.x && *x < area.x + area.w && *y >= area.y && *y < area.y + area.h
            })
            .map(|(x, y)| ((x - area.x) / s, (y - area.y) / s))
            .unwrap_or_else(|| {
                let bar = screen::monitor_at(area.x, area.y).work.y - area.y;
                if bar > 0.0 {
                    (w - 100.0, bar / s / 2.0) // a panel at the top (GNOME): the tray is in its right corner
                } else {
                    (w - 60.0, h - 24.0)
                }
            });
        let html = include_str!("../../../ui/tutorial/tutorial.html");
        let mut t = Overlay::new(
            target,
            self.proxy.clone(),
            &mut self.web,
            Win::Tutorial,
            html,
            (w, h),
        );
        t.cover(area.x as i32, area.y as i32, area.w as u32, area.h as u32);
        t.emit(
            "tutorial-start",
            &json!({"steps": steps, "tray": {"x": tray.0, "y": tray.1}}),
        );
        t.show();
        self.tutorial = Some(t);
        for k in ["Enter", "Right"] {
            if let Some(id) = self.reg(k, Target::TutorialNext) {
                self.tutorial_keys.push(id);
            }
        }
        self.claim_escape(EscOwner::Tutorial);
    }

    fn close_tutorial(&mut self) {
        if self.tutorial.is_none() {
            return;
        }
        self.release_escape(EscOwner::Tutorial);
        for id in std::mem::take(&mut self.tutorial_keys) {
            self.unregister(id);
        }
        self.shared.store.write_marker("tutorial-done");
        self.tutorial = None;
        if std::mem::take(&mut self.after_tour) {
            self.run_after_tour();
        }
    }

    /// The privacy notice, once; then, if a shortcut could not be registered, Settings opens so the user can pick another one.
    fn run_after_tour(&mut self) {
        let (shared, lang) = (self.shared.clone(), self.ui_lang);
        std::thread::spawn(move || {
            if !shared.store.marker_seen("first-run-ack") {
                let (title, message, detail) = orbit_core::first_run::notice(lang);
                sys::dialog::info(&title, &message, &detail);
                shared.store.write_marker("first-run-ack");
            }
            let _ = shared.proxy.send_event(Ev::FirstRunDone);
        });
    }

    // ---- chat ----------------------------------------------------------------------------------

    /// The chat shortcut: hides the window when it is in front, otherwise brings it up in the middle of the display in use.
    fn toggle_chat(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if self.chat.is_none() {
            let cfg = self.shared.store.load_settings();
            let dark = self.dark(&cfg).unwrap_or_else(sys::theme::apps_use_dark);
            self.chat = Some(chat_win::ChatWin::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                dark,
                self.ui_lang,
            ));
        }
        let Some(c) = self.chat.as_mut() else { return };
        if c.is_open() {
            self.hide_chat();
            return;
        }
        if !c.is_visible() {
            c.place();
        }
        // Read before the chat takes the foreground: this is the app the user was in. Read fresh on every open, so a chat
        // opened over Orbit itself or the desktop never carries the app from an earlier open.
        let cfg = self.shared.store.load_settings();
        let info = self.chat_info_payload(&cfg);
        self.chat_ctx = info["route"]
            .as_str()
            .map(str::to_owned)
            .zip(context_now(&cfg, sys::keys::grab_foreground()));
        let Some(c) = self.chat.as_mut() else { return };
        c.show();
        c.emit("chat-info", &info);
        c.emit("chat-focus", &Value::Null);
    }

    pub(crate) fn chat_info_payload(&self, cfg: &orbit_core::settings::Settings) -> Value {
        let mut v = pipeline::chat_info_for(cfg, &self.chat_state);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("historyEnabled".into(), json!(cfg.chat_history));
            obj.insert(
                "saving".into(),
                json!(cfg.chat_history && self.chat_saves.eligible && !self.chat_saves.temporary),
            );
            obj.insert("temporary".into(), json!(self.chat_saves.temporary));
            obj.insert("conversationId".into(), json!(self.chat_saves.id));
        }
        v
    }

    fn strip_chat_meta(v: &Value) -> Value {
        let mut copy = v.clone();
        if let Some(obj) = copy.as_object_mut() {
            obj.remove("historyEnabled");
            obj.remove("saving");
            obj.remove("temporary");
            obj.remove("conversationId");
        }
        copy
    }

    fn chat_is_busy(&self) -> bool {
        let reviewing = self
            .cs
            .review
            .as_ref()
            .is_some_and(|r| r.flow == orbit_core::privacy::Flow::Chat);
        self.chat_busy || reviewing || self.voice.dictation
    }

    fn reset_chat_session(&mut self, temporary: bool) {
        self.cancel_chat_tools();
        self.shared.stop_chat();
        self.chat_busy = false;
        self.chat_turn = None;
        self.chat_stopped_turn = None;
        self.chat_origin = None;
        self.chat_origin_meta = None;
        self.chat_saves = chat_saves::ChatSaves::fresh(temporary);
        self.chat_transfer = None;
        self.chat_state.reset_new_chat();
        let cfg = self.shared.store.load_settings();
        let info = self.chat_info_payload(&cfg);
        if let Some(c) = self.chat.as_mut() {
            c.emit("chat-info", &info);
        }
    }

    fn next_chat_conv_id(&mut self) -> String {
        self.chat_conv_seq = self.chat_conv_seq.wrapping_add(1);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("c-{now}-{}-{}", std::process::id(), self.chat_conv_seq)
    }

    fn persist_completed_chat_turn(
        &mut self,
        ev_id: u64,
        question: orbit_core::chat::ChatMessage,
        reply: &str,
    ) {
        let Some((pending, messages)) = self.chat_saves.complete(ev_id, question, reply) else {
            return;
        };
        let cfg = self.shared.store.load_settings();
        if !cfg.chat_history {
            self.chat_saves.invalidate();
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let id = pending.id.unwrap_or_else(|| self.next_chat_conv_id());
        let title = orbit_core::chat_history::derive_title(&messages);
        let conv = orbit_core::chat_history::SavedConversation {
            id,
            title,
            created_at: now,
            updated_at: now,
            pinned: false,
            origin: pending.origin,
            messages,
        };
        match self
            .shared
            .store
            .chat_history_upsert(conv, cfg.chat_history_retention_days)
        {
            Ok(saved) => {
                self.chat_saves.id = Some(saved.id.clone());
                let info = self.chat_info_payload(&cfg);
                if let Some(c) = self.chat.as_mut() {
                    c.emit("chat-info", &info);
                    c.emit(
                        "chat-history-updated",
                        &json!({"id": saved.id, "title": saved.title}),
                    );
                }
            }
            Err(error) => {
                if let Some(c) = self.chat.as_mut() {
                    // Do not expose filesystem errors or private paths to the page.
                    let message = if error.to_string() == store::PINNED_LIMIT {
                        store::PINNED_LIMIT
                    } else {
                        "Could not save this conversation. Previously saved conversations were kept."
                    };
                    c.emit("chat-history-error", &json!({"message":message}));
                }
            }
        }
    }

    fn finish_chat(&mut self, channel: &'static str, payload: Value) {
        self.cancel_chat_tools();
        self.chat_busy = false;
        self.chat_turn = None;
        self.chat_stopped_turn = None;
        self.chat_transfer = None;
        self.chat_saves.pending = None;
        if let Some(c) = self.chat.as_mut() {
            c.emit(channel, &payload);
        }
    }

    fn clear_saved_chats(&mut self) -> std::io::Result<()> {
        self.shared.store.chat_history_clear()?;
        if self.chat_origin.is_some() || self.chat_turn.is_some() {
            self.chat_saves.invalidate();
        }
        let info = self.chat_info_payload(&self.shared.store.load_settings());
        if let Some(c) = self.chat.as_mut() {
            c.emit("chat-info", &info);
            c.emit("chat-history-updated", &json!({"cleared":true}));
        }
        Ok(())
    }

    fn chat_ipc(&mut self, target: &EventLoopWindowTarget<Ev>, msg: &Value) {
        let ch = msg["ch"].as_str().unwrap_or("");
        let a = &msg["a"];
        match ch {
            "chat-screen" => {
                if let Some(id) = a[0].as_u64() {
                    self.chat_screen(id);
                }
            }
            "chat-act" => {
                // Fork: the chat's Do it button. The chat steps aside so the task works on the app behind it.
                let task = a[0].as_str().unwrap_or("").to_string();
                self.hide_chat();
                self.run_task(target, task);
            }
            "chat-info" => {
                if let Some(id) = msg["id"].as_u64() {
                    let cfg = self.shared.store.load_settings();
                    let info = self.chat_info_payload(&cfg);
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(id, &info);
                    }
                }
            }
            "chat-select" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let reviewing = self
                    .cs
                    .review
                    .as_ref()
                    .is_some_and(|r| r.flow == orbit_core::privacy::Flow::Chat);
                if self.chat_busy || reviewing || self.voice.dictation {
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(
                            id,
                            &json!({"ok": false, "busy": true, "error": "Finish or stop the current operation before switching models."}),
                        );
                    }
                    return;
                }
                let token = a[0].as_str().unwrap_or("");
                let raw_model = a[1].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                match self.chat_models.resolve_choice(&cfg, token, raw_model) {
                    Ok((provider, model)) => {
                        let key_needed = matches!(
                            provider,
                            orbit_core::settings::ProviderId::Gemini
                                | orbit_core::settings::ProviderId::Openai
                                | orbit_core::settings::ProviderId::Anthropic
                        );
                        let key_name = match provider {
                            orbit_core::settings::ProviderId::Gemini => "gemini",
                            orbit_core::settings::ProviderId::Openai => "openai",
                            orbit_core::settings::ProviderId::Anthropic => "anthropic",
                            _ => "",
                        };
                        if key_needed && self.shared.store.key(key_name).is_none() {
                            if let Some(c) = self.chat.as_ref() {
                                c.resolve(
                                    id,
                                    &json!({"ok": false, "error": "Add an API key in Settings, AI provider.", "fix": "settings"}),
                                );
                            }
                            return;
                        }
                        if self.chat_state.select(&cfg, provider, &model).is_err() {
                            if let Some(c) = self.chat.as_ref() {
                                c.resolve(
                                    id,
                                    &json!({"ok": false, "error": "That model or provider is not available."}),
                                );
                            }
                            return;
                        }
                        let info = self.chat_info_payload(&cfg);
                        if let Some(c) = self.chat.as_mut() {
                            c.emit("chat-info", &info);
                            c.resolve(id, &json!({"ok": true, "info": info}));
                        }
                    }
                    Err(message) => {
                        if let Some(c) = self.chat.as_ref() {
                            c.resolve(id, &json!({"ok": false, "error": message}));
                        }
                    }
                }
            }
            "chat-select-default" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let reviewing = self
                    .cs
                    .review
                    .as_ref()
                    .is_some_and(|r| r.flow == orbit_core::privacy::Flow::Chat);
                if self.chat_busy || reviewing || self.voice.dictation {
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(
                            id,
                            &json!({"ok": false, "busy": true, "error": "Finish or stop the current operation before switching models."}),
                        );
                    }
                    return;
                }
                let cfg = self.shared.store.load_settings();
                let _ = self.chat_state.follow_settings(&cfg);
                let info = self.chat_info_payload(&cfg);
                if let Some(c) = self.chat.as_mut() {
                    c.emit("chat-info", &info);
                    c.resolve(id, &json!({"ok": true, "info": info}));
                }
            }
            "chat-new" => {
                self.reset_chat_session(false);
            }
            "chat-temp" => {
                self.reset_chat_session(true);
            }
            "chat-history-list" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let query = a[0].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                let reply = match self
                    .shared
                    .store
                    .chat_history_list(cfg.chat_history_retention_days)
                {
                    Ok(list) => json!({
                        "ok": true,
                        "enabled": cfg.chat_history,
                        "items": orbit_core::chat_history::search_conversations(&list, query),
                    }),
                    Err(_) => json!({
                        "ok": false,
                        "enabled": cfg.chat_history,
                        "error": "Saved conversations could not be read.",
                    }),
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "chat-history-open" => {
                let Some(id) = msg["id"].as_u64() else { return };
                if self.chat_is_busy() {
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(
                            id,
                            &json!({"ok": false, "busy": true, "error": "Finish or stop the current operation before opening a saved chat."}),
                        );
                    }
                    return;
                }
                let conv_id = a[0].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                let reply = match self
                    .shared
                    .store
                    .chat_history_get(conv_id, cfg.chat_history_retention_days)
                {
                    Ok(Some(saved)) => {
                        self.shared.stop_chat();
                        self.chat_busy = false;
                        self.chat_turn = None;
                        self.chat_stopped_turn = None;
                        self.chat_transfer = None;
                        self.chat_saves = chat_saves::ChatSaves::fresh(false);
                        self.chat_saves.id = Some(saved.id.clone());
                        self.chat_saves.eligible = cfg.chat_history;
                        if cfg.chat_history {
                            self.chat_saves.completed = saved.messages.clone();
                        }
                        self.chat_state.reset_new_chat();
                        let base_info = pipeline::chat_info_for(&cfg, &self.chat_state);
                        let current_route = self.chat_state.resolve(&cfg).ok();
                        let same_dest = current_route
                            .as_ref()
                            .is_some_and(|r| saved.origin.matches_endpoint(&r.endpoint));
                        let local_to_remote = !same_dest
                            && current_route
                                .as_ref()
                                .is_some_and(|r| saved.origin.is_local_to_remote(&r.endpoint));
                        self.chat_origin = if same_dest {
                            base_info["route"].as_str().map(str::to_owned)
                        } else {
                            Some(saved.origin.fingerprint.clone())
                        };
                        self.chat_origin_meta = Some((
                            saved.origin.provider,
                            saved.origin.host.clone(),
                            Some(saved.origin.port),
                            saved.origin.local,
                        ));
                        let info = self.chat_info_payload(&cfg);
                        if let Some(c) = self.chat.as_mut() {
                            c.emit("chat-info", &info);
                        }
                        let restored = orbit_core::chat_history::to_chat_messages(&saved.messages);
                        json!({
                            "ok": true,
                            "conversation": {
                                "id": saved.id,
                                "title": saved.title,
                                "pinned": saved.pinned,
                                "origin": saved.origin,
                                "messages": restored,
                            },
                            "info": info,
                            "destinationChanged": !same_dest,
                            "localToRemote": local_to_remote,
                        })
                    }
                    Ok(None) => json!({"ok": false, "error": "Conversation not found."}),
                    Err(_) => {
                        json!({"ok": false, "error": "Saved conversations could not be read."})
                    }
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "chat-history-rename" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let conv_id = a[0].as_str().unwrap_or("");
                let title = a[1].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                let reply = match self.shared.store.chat_history_rename(
                    conv_id,
                    title,
                    cfg.chat_history_retention_days,
                ) {
                    Ok(list) => json!({
                        "ok": true,
                        "items": orbit_core::chat_history::search_conversations(&list, ""),
                    }),
                    Err(e) => json!({"ok": false, "error": e.to_string()}),
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "chat-history-pin" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let conv_id = a[0].as_str().unwrap_or("");
                let pinned = a[1].as_bool().unwrap_or(false);
                let cfg = self.shared.store.load_settings();
                let reply = match self.shared.store.chat_history_set_pinned(
                    conv_id,
                    pinned,
                    cfg.chat_history_retention_days,
                ) {
                    Ok(list) => json!({
                        "ok": true,
                        "items": orbit_core::chat_history::search_conversations(&list, ""),
                    }),
                    Err(e) => json!({"ok": false, "error": e.to_string()}),
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "chat-history-delete" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let conv_id = a[0].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                let reply = match self
                    .shared
                    .store
                    .chat_history_delete(conv_id, cfg.chat_history_retention_days)
                {
                    Ok(true) => {
                        if self.chat_saves.id.as_deref() == Some(conv_id) {
                            self.chat_saves.invalidate();
                            let info = self.chat_info_payload(&cfg);
                            if let Some(c) = self.chat.as_mut() {
                                c.emit("chat-info", &info);
                            }
                        }
                        let items = self
                            .shared
                            .store
                            .chat_history_list(cfg.chat_history_retention_days)
                            .map(|l| orbit_core::chat_history::search_conversations(&l, ""))
                            .unwrap_or_default();
                        json!({"ok": true, "items": items})
                    }
                    Ok(false) => json!({"ok": false, "error": "Conversation not found."}),
                    Err(_) => {
                        json!({"ok": false, "error": "Could not update saved conversations. Try again."})
                    }
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "chat-history-clear" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let reply = match self.clear_saved_chats() {
                    Ok(()) => json!({"ok": true, "items": []}),
                    Err(_) => {
                        json!({"ok": false, "error": "Could not clear conversation history. Try again."})
                    }
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "chat-models" => {
                if let Some(id) = msg["id"].as_u64() {
                    let cfg = self.shared.store.load_settings();
                    let snap = self
                        .chat_models
                        .snapshot(&cfg, |p| self.shared.store.key(p).is_some());
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(id, &snap);
                    }
                }
            }
            "chat-models-refresh" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let token = a[0].as_str().unwrap_or("");
                let cfg = self.shared.store.load_settings();
                match self.chat_models.begin_refresh(&cfg, token) {
                    Ok(target) => {
                        let key = (target.provider == orbit_core::settings::ProviderId::Custom)
                            .then(|| self.shared.store.key("custom"))
                            .flatten();
                        let proxy = self.proxy.clone();
                        self.rt.spawn(async move {
                            let res = chat_models::fetch_models(target, key).await;
                            let _ = proxy.send_event(Ev::ChatModels(id, res));
                        });
                    }
                    Err(err) => {
                        if let Some(c) = self.chat.as_ref() {
                            c.resolve(
                                id,
                                &json!({
                                    "ok": false,
                                    "status": err.status,
                                    "error": err.message,
                                    "retry": err.retry,
                                    "fix": err.fix,
                                }),
                            );
                        }
                    }
                }
            }
            "chat-send" => {
                if self.chat_busy {
                    return;
                }
                let Some(id) = a[0].as_u64() else { return };
                match orbit_core::chat::parse_chat(&a[1]) {
                    None => {
                        if let Some(c) = self.chat.as_mut() {
                            c.emit(
                                "chat-error",
                                &json!({"id": id, "message": "That message cannot be sent."}),
                            );
                        }
                    }
                    Some(messages) => {
                        let shared = self.shared.clone();
                        let cfg = shared.store.load_settings();
                        let info = pipeline::chat_info_for(&cfg, &self.chat_state);
                        let ui_info = self.chat_info_payload(&cfg);
                        let shown = Self::strip_chat_meta(&a[2]);
                        if info["available"] == json!(false) {
                            if let Some(c) = self.chat.as_mut() {
                                c.emit("chat-info", &ui_info);
                                let mut err = json!({
                                    "id": id,
                                    "message": info["reason"].as_str().unwrap_or("That model or provider is not available."),
                                });
                                if let Some(fix) = info["fix"].as_str() {
                                    err["fix"] = json!(fix);
                                }
                                c.emit("chat-error", &err);
                            }
                            return;
                        }
                        self.chat_transfer = None;
                        let plan = if let Some(scope) = a.get(5).filter(|v| !v.is_null()) {
                            let plan = if shown != info {
                                Err(pipeline::CHANGED)
                            } else {
                                self.mcp.chat_plan(&cfg, scope, |id| self.mcp_token(id))
                            };
                            match plan {
                                Ok(p) => Some(p),
                                Err(message) => {
                                    if let Some(c) = self.chat.as_mut() {
                                        c.emit("chat-error", &json!({"id":id,"message":message}));
                                    }
                                    return;
                                }
                            }
                        } else {
                            None
                        };
                        let transfer_mode = a[4].as_str();
                        let mut transfer_info = None;
                        if let Some(mode @ ("empty" | "transfer")) = transfer_mode {
                            if shown != info {
                                if let Some(c) = self.chat.as_mut() {
                                    c.emit("chat-info", &ui_info);
                                    c.emit(
                                        "chat-error",
                                        &json!({"id": id, "message": pipeline::CHANGED}),
                                    );
                                }
                                return;
                            }
                            let target_route = self.chat_state.resolve(&cfg).ok();
                            let target_local = target_route
                                .as_ref()
                                .map_or(info["local"].as_bool() == Some(true), |r| {
                                    r.endpoint.is_local()
                                });
                            let (from_provider, from_host, from_port, from_local) =
                                self.chat_origin_meta.clone().unwrap_or_else(|| {
                                    let r = orbit_core::privacy::Route::resolve(&cfg, None);
                                    (r.provider, r.destination.host, r.port, r.destination.local)
                                });
                            transfer_info = Some(orbit_core::privacy::TransferInfo {
                                from_provider,
                                from_host,
                                from_port,
                                from_local,
                                local_to_remote: from_local && !target_local,
                                include_prior: mode == "transfer",
                            });
                            self.chat_transfer = target_route.map(|r| {
                                (
                                    info["route"].as_str().unwrap_or_default().to_owned(),
                                    orbit_core::chat_history::SavedOrigin::from_route(&r),
                                )
                            });
                        } else {
                            if let Err(message) = pipeline::accept_chat(
                                &mut self.chat_origin,
                                messages.len(),
                                &shown,
                                &info,
                            ) {
                                if let Some(c) = self.chat.as_mut() {
                                    c.emit("chat-info", &ui_info);
                                    c.emit("chat-error", &json!({"id":id,"message":message}));
                                }
                                return;
                            }
                            if messages.len() == 1 || self.chat_origin_meta.is_none() {
                                if let Ok(r) = self.chat_state.resolve(&cfg) {
                                    self.chat_origin_meta = Some((
                                        r.endpoint.provider(),
                                        r.endpoint.host().to_owned(),
                                        Some(r.endpoint.port()),
                                        r.endpoint.is_local(),
                                    ));
                                }
                            }
                        }
                        self.chat_saves
                            .begin(id, &cfg, &self.chat_state, transfer_info.is_some());
                        let ctx = self.chat_ctx.as_ref().and_then(|(route, ctx)| {
                            pipeline::chat_context_for(Some(ctx), Some(route), &info, &cfg)
                        });
                        self.chat_busy = true;
                        self.chat_turn = Some(id);
                        self.chat_stopped_turn = None;
                        let ctrl = self.shared.begin_chat(pipeline::ChatTo::Window);
                        self.chat_tools =
                            plan.as_ref().map(|_| chat_tools::Turn::new(ctrl.clone()));
                        self.rt.spawn(pipeline::run_chat(
                            shared,
                            id,
                            pipeline::ChatDraft {
                                messages,
                                context: ctx,
                                window_program: None,
                                window_permission: None,
                                selection: self.chat_state.selection().clone(),
                                transfer: transfer_info,
                            },
                            info,
                            pipeline::ChatTo::Window,
                            ctrl,
                            a[3].as_bool() == Some(true),
                            plan,
                        ));
                    }
                }
            }
            "chat-stop" => {
                self.cancel_chat_tools();
                self.chat_stopped_turn = self.chat_turn;
                self.shared.stop_chat();
            }
            "chat-copy" => {
                if let (Some(id), Some(c)) = (msg["id"].as_u64(), self.chat.as_ref()) {
                    let ok = a[0]
                        .as_str()
                        .filter(|t| t.len() <= 200_000)
                        .is_some_and(clipboard::set_text);
                    c.resolve(id, &json!(ok));
                }
            }
            "chat-close" => self.hide_chat(),
            "chat-settings" => {
                let _ = self.proxy.send_event(Ev::OpenSettings);
            }
            // The microphone button: a click starts and a second click stops it.
            "chat-dictate" => {
                let Some(id) = a[0].as_u64() else { return };
                if !self.chat_can_dictate() {
                    if let Some(c) = self.chat.as_mut() {
                        c.emit("chat-dictation", &json!({"id": id, "kind": "cancelled"}));
                    }
                    return;
                }
                if !self.start_dictation(target, id) {
                    if let Some(c) = self.chat.as_mut() {
                        c.emit("chat-dictation", &json!({"id": id, "kind": "error", "message": "The microphone is busy. Try again in a moment."}));
                    }
                }
            }
            "chat-dictate-stop" if a[0].as_u64() == Some(self.voice.dict_id) => {
                self.stop_dictation()
            }
            "chat-dictate-cancel" if a[0].as_u64() == Some(self.voice.dict_id) => {
                self.cancel_dictation()
            }
            "mcp-chat-status" => {
                if let Some(id) = msg["id"].as_u64() {
                    let cfg = self.shared.store.load_settings();
                    let payload = self.mcp_status_payload(&cfg);
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(id, &payload);
                    }
                }
            }
            "mcp-call" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let server_id = a[0].as_str().unwrap_or("");
                let tool_name = a[1].as_str().unwrap_or("");
                let arguments = a[2].clone();
                let cfg = self.shared.store.load_settings();
                let has_auth = self.mcp_has_key(server_id);
                let token = self.mcp_token(server_id);
                let res = self.mcp.request_call(
                    &cfg,
                    has_auth,
                    || token,
                    server_id,
                    tool_name,
                    arguments,
                );
                let reply = match res {
                    Ok(mcp_host::CallDecision::NeedsApproval(preview)) => {
                        json!({"ok": true, "needsApproval": true, "preview": preview})
                    }
                    Ok(mcp_host::CallDecision::ExecuteNow(dispatch)) => {
                        let call_id = dispatch.call_id;
                        self.mcp_dispatch_call(dispatch);
                        json!({"ok": true, "needsApproval": false, "callId": call_id})
                    }
                    Err(error) => json!({"ok": false, "error": error}),
                };
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "mcp-call-decide" => {
                let Some(id) = msg["id"].as_u64() else { return };
                let call_id = a[0].as_u64().unwrap_or(0);
                let approval_token = a[1].as_str().unwrap_or("");
                let approve = a[2].as_bool().unwrap_or(false);
                let server_id = a[3].as_str().unwrap_or("");
                let tool_name = a[4].as_str().unwrap_or("");
                let arguments = a[5].clone();
                let cfg = self.shared.store.load_settings();
                let has_auth = self.mcp_has_key(server_id);
                let token = self.mcp_token(server_id);
                let automatic = self
                    .chat_tools
                    .as_ref()
                    .is_some_and(|turn| turn.owns(call_id));
                let reply = match self.mcp.decide_call(
                    &cfg,
                    has_auth,
                    || token,
                    call_id,
                    approval_token,
                    approve,
                    server_id,
                    tool_name,
                    &arguments,
                ) {
                    Ok(Some(dispatch)) => {
                        let cid = dispatch.call_id;
                        self.mcp_dispatch_call(dispatch);
                        json!({"ok": true, "approved": true, "callId": cid})
                    }
                    Ok(None) => json!({"ok": true, "approved": false}),
                    Err(error) => json!({"ok": false, "error": error}),
                };
                if automatic && reply["approved"] != true {
                    self.cancel_chat_tools();
                }
                if let Some(c) = self.chat.as_ref() {
                    c.resolve(id, &reply);
                }
            }
            "mcp-call-cancel" => {
                if let Some(call_id) = a[0].as_u64() {
                    if self.chat_tools.as_ref().is_some_and(|t| t.owns(call_id)) {
                        self.cancel_chat_tools();
                    }
                    self.mcp.cancel_call(call_id);
                }
                if let Some(id) = msg["id"].as_u64() {
                    if let Some(c) = self.chat.as_ref() {
                        c.resolve(id, &json!({"ok": true}));
                    }
                }
            }
            _ => {}
        }
    }

    // ---- MCP runtime helpers -------------------------------------------------------------------

    pub(crate) fn mcp_has_key(&self, server_id: &str) -> bool {
        orbit_core::mcp::secret_account(server_id)
            .is_some_and(|acc| self.shared.store.secrets().has(&acc))
    }

    pub(crate) fn mcp_token(&self, server_id: &str) -> Option<String> {
        orbit_core::mcp::secret_account(server_id)
            .and_then(|acc| self.shared.store.secrets().get(&acc))
    }

    pub(crate) fn mcp_status_payload(&self, cfg: &Settings) -> Value {
        self.mcp.status_payload(cfg, |id| self.mcp_has_key(id))
    }

    pub(crate) fn mcp_emit_state(&mut self, cfg: &Settings) {
        self.cancel_chat_tools();
        let payload = self.mcp_status_payload(cfg);
        if let Some(c) = self.chat.as_mut() {
            c.emit("mcp-state", &payload);
        }
    }

    pub(crate) fn mcp_settings_saved(&mut self, next: &Settings) {
        let secrets = self.shared.store.secrets();
        let old = self.mcp.on_config_changed(next, |id| {
            orbit_core::mcp::secret_account(id).is_some_and(|acc| secrets.has(&acc))
        });
        for (id, sess) in old {
            let token = self.mcp_token(&id);
            self.rt.spawn(async move {
                orbit_providers::mcp::McpHttpClient::new()
                    .disconnect(&sess, token.as_deref())
                    .await;
            });
        }
        self.mcp_emit_state(next);
    }

    pub(crate) fn mcp_connect_server(
        &mut self,
        reply: Option<settings_ipc::Reply>,
        server_id: &str,
    ) -> Result<(), String> {
        let cfg = self.shared.store.load_settings();
        let has_auth = self.mcp_has_key(server_id);
        let token = self.mcp_token(server_id);
        let (url, epoch, timeout, cancel) = self.mcp.begin_connect(&cfg, has_auth, server_id)?;
        self.mcp_emit_state(&cfg);
        let sid = server_id.to_string();
        let proxy = self.proxy.clone();
        self.rt.spawn(async move {
            let client = orbit_providers::mcp::McpHttpClient::new();
            let res = client
                .connect_and_discover(&url, token.as_deref(), timeout, &cancel)
                .await;
            let _ = proxy.send_event(Ev::McpConnectDone(reply, sid, epoch, res));
        });
        Ok(())
    }

    pub(crate) fn mcp_disconnect_server(&mut self, server_id: &str) {
        if let Some(sess) = self.mcp.disconnect(server_id) {
            let token = self.mcp_token(server_id);
            self.rt.spawn(async move {
                orbit_providers::mcp::McpHttpClient::new()
                    .disconnect(&sess, token.as_deref())
                    .await;
            });
        }
        let cfg = self.shared.store.load_settings();
        self.mcp_emit_state(&cfg);
    }

    fn mcp_dispatch_call(&self, dispatch: mcp_host::PreparedDispatch) {
        let proxy = self.proxy.clone();
        self.rt.spawn(async move {
            let client = orbit_providers::mcp::McpHttpClient::new();
            let res = client
                .call_tool(
                    &dispatch.session,
                    dispatch.token.as_deref(),
                    dispatch.call_id,
                    &dispatch.tool_name,
                    &dispatch.arguments,
                    dispatch.timeout,
                    &dispatch.cancel,
                )
                .await;
            let _ = proxy.send_event(Ev::McpCallDone(
                dispatch.call_id,
                dispatch.session_epoch,
                dispatch.permission_epoch,
                res,
            ));
        });
    }

    // ---- settings window and theme --------------------------------------------------------------

    fn dark(&self, cfg: &orbit_core::settings::Settings) -> Option<bool> {
        use orbit_core::settings::Theme;
        match cfg.theme {
            Theme::System => None,
            Theme::Light => Some(false),
            Theme::Dark => Some(true),
        }
    }

    /// The theme setting makes `prefers-color-scheme` follow the choice in every window.
    pub(crate) fn apply_theme(&mut self, cfg: &orbit_core::settings::Settings) {
        let t = match self.dark(cfg) {
            None => wry::Theme::Auto,
            Some(false) => wry::Theme::Light,
            Some(true) => wry::Theme::Dark,
        };
        let companion = self.companion.win.as_ref();
        for o in [
            self.ring.as_ref(),
            self.card.as_ref(),
            self.badge.as_ref(),
            companion,
        ]
        .into_iter()
        .flatten()
        {
            platform::set_view_theme(&o.view, &o.window, t);
        }
        let dark = self.dark(cfg).unwrap_or_else(sys::theme::apps_use_dark);
        if let Some(s) = self.settings.as_ref() {
            s.set_theme(t, dark);
        }
        if let Some(c) = self.chat.as_ref() {
            c.set_theme(dark);
        }
        self.theme = t;
    }

    /// After the interface language changes: new tray menu texts, and every cached window is rebuilt so it re-reads its strings.
    fn refresh_ui(&mut self, target: &EventLoopWindowTarget<Ev>) {
        let next = current_ui(&self.shared.store);
        if next == self.ui_lang {
            return;
        }
        self.ui_lang = next;
        overlay::set_ui_lang(next);
        self.tray_chat
            .set_text(orbit_core::i18n::tr(next, "Open chat", &[]));
        self.tray_translate
            .set_text(orbit_core::i18n::tr(next, "Translate and read aloud", &[]));
        self.tray_stop
            .set_text(orbit_core::i18n::tr(next, "Stop speaking", &[]));
        self.tray_tutorial
            .set_text(orbit_core::i18n::tr(next, "Show tutorial", &[]));
        self.tray_settings
            .set_text(orbit_core::i18n::tr(next, "Settings...", &[]));
        self.tray_quit
            .set_text(orbit_core::i18n::tr(next, "Quit Orbit Companion", &[]));
        let enabled = self.shared.store.load_settings().companion;
        self.refresh_tray_companion_text(enabled);
        self.ring_hide();
        self.badge_hide();
        self.close_popup();
        self.rs.style = None;
        self.ring = None;
        self.card = None;
        self.badge = None;
        self.companion_panel_close();
        self.companion.win = None;
        self.flash = None;
        if self.manual.as_ref().is_some_and(|m| !m.visible) {
            self.manual = None;
        }
        if self.tutorial.as_ref().is_some_and(|t| !t.visible) {
            self.tutorial = None;
        }
        let reopen = self.settings.take().is_some();
        self.warm_up(target);
        if reopen {
            self.open_settings(target);
        }
    }

    fn open_settings(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if let Some(s) = self.settings.as_ref() {
            s.show();
            return;
        }
        let cfg = self.shared.store.load_settings();
        let dark = self.dark(&cfg).unwrap_or_else(sys::theme::apps_use_dark);
        self.settings_generation += 1;
        let s = settings_win::SettingsWin::new(
            target,
            self.proxy.clone(),
            self.settings_generation,
            &mut self.web,
            dark,
            self.ui_lang,
        );
        s.set_theme(self.theme, dark);
        self.settings = Some(s);
    }

    // ---- ticks ---------------------------------------------------------------------------------

    fn tick(&mut self, target: &EventLoopWindowTarget<Ev>) {
        let now = Instant::now();
        self.speech_tick(now);
        self.vc_tick(now);
        self.voice_tick(target, now);
        self.region_tick(now);
        self.agent_tick(now);
        if self.flash_hide.is_some_and(|t| now >= t) {
            self.flash_hide = None;
            if let Some(f) = self.flash.as_mut() {
                f.hide();
            }
            self.update_ticking();
        }
        if self.spot_hide.is_some_and(|t| now >= t) {
            self.spot_hide = None;
            if let Some(f) = self.spot.as_mut() {
                f.hide();
            }
            self.update_ticking();
        }
        if self.ring_open() && self.rs.hide_at.is_some_and(|t| now >= t) {
            self.ring_hide();
        }
        if self.badge.as_ref().is_some_and(|b| b.visible)
            && !self.badge_hovered
            && self.badge_hide_at.is_some_and(|t| now >= t)
        {
            self.badge_hide();
        }
        if self.card.as_ref().is_some_and(|c| c.visible) {
            if let Some(g) = self.cs.grab {
                self.card_drag(g);
            } else if self.cs.close_at.is_some_and(|t| now >= t) {
                self.close_popup();
            } else if self.cs.following {
                self.card_place(self.cs.cur_height);
            }
        }
    }
}

/// The interface language: the saved choice, or the Windows language when it is "system".
fn current_ui(store: &store::Store) -> orbit_core::i18n::UiLang {
    orbit_core::i18n::resolve_ui_lang(
        &store.load_settings().ui_language,
        &sys::theme::user_locale(),
    )
}

fn tray_icon() -> tray_icon::Icon {
    let dark = sys::theme::taskbar_is_dark();
    let bytes: &[u8] = if dark {
        include_bytes!("../../../ui/assets/tray-white-32.png")
    } else {
        include_bytes!("../../../ui/assets/tray-black-32.png")
    };
    let img = image::load_from_memory(bytes).expect("tray png").to_rgba8();
    let (w, h) = img.dimensions();
    tray_icon::Icon::from_rgba(img.into_raw(), w, h).expect("tray icon")
}

/// `orbit --probe "text"`: runs Translate headless and prints the outcome (no text of the answer is logged beyond its length).
fn probe(text: &str) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let st = store::Store::new();
    let cfg = st.load_settings();
    let key = st.key("gemini");
    println!(
        "settings provider={:?} model={:?} key_found={}",
        cfg.provider,
        cfg.model,
        key.is_some()
    );
    let g = orbit_providers::gemini::Gemini::new(key, "gemini-flash-lite-latest");
    let req = orbit_core::prompts::build_request(
        "translate",
        text,
        &cfg.language,
        &[],
        &Default::default(),
    )
    .unwrap();
    let t = Instant::now();
    let mut n = 0;
    let mut cb = |s: &str| {
        n += 1;
        if n == 1 {
            println!("first chunk after {:?}", t.elapsed());
        }
        let _ = s;
    };
    let r = rt.block_on(orbit_providers::complete(
        &g,
        &req,
        &CancellationToken::new(),
        Some(&mut cb),
    ));
    match r {
        Ok(t2) => println!(
            "ok chars={} chunks={n} total={:?}",
            t2.chars().count(),
            t.elapsed()
        ),
        Err(e) => println!(
            "error kind={:?} message={:?} after {:?}",
            e.kind,
            e.message,
            t.elapsed()
        ),
    }
}

fn main() {
    // Before GTK and before any thread: Orbit's private font setup (Selawik for Segoe UI) and WebKitGTK's renderer.
    #[cfg(target_os = "linux")]
    sys::fonts::prepare();
    #[cfg(target_os = "linux")]
    sys::webkit::prepare();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--probe") {
        return probe(args.get(2).map(String::as_str).unwrap_or("Bonjour"));
    }
    let crash_log = store::Store::new().dir.join("crash.log");
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_default();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("");
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = std::fs::create_dir_all(crash_log.parent().unwrap_or(&crash_log));
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&crash_log)
        {
            use std::io::Write;
            let _ = f.write_all(orbit_core::crash::crash_line(secs, &at, msg).as_bytes());
        }
        default_hook(info);
    }));
    if !sys::instance::claim() {
        return; // a second launch opens Settings in the running instance once Settings exists
    }
    // The installer adds WebView2 when it is missing; a portable copy has no installer, so it says what is needed.
    #[cfg(windows)]
    if wry::webview_version().is_err() {
        if sys::dialog::ask_yes_no(
            "Orbit Companion",
            "Orbit Companion needs the Microsoft WebView2 runtime, which is missing on this PC.",
            "Open Microsoft's download page? Start Orbit Companion again once it is installed.",
        ) {
            sys::shell::open_url("https://developer.microsoft.com/microsoft-edge/webview2/");
        }
        return;
    }
    #[cfg(target_os = "linux")]
    sys::wayland::prepare(); // before any other thread and before GTK
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let store = store::Store::new();
    let shared = Arc::new(Shared::new(proxy.clone(), store, Capture::new()));
    let ui_lang = current_ui(&shared.store);
    overlay::set_ui_lang(ui_lang);
    let cfg = shared.store.load_settings();

    // Tray.
    let menu = tray_icon::menu::Menu::new();
    let tray_menu = menu.clone();
    let update_item = tray_icon::menu::MenuItem::new("Update", true, None);
    let update_id = update_item.id().clone();
    let chat_item =
        tray_icon::menu::MenuItem::new(orbit_core::i18n::tr(ui_lang, "Open chat", &[]), true, None);
    let tutorial_item = tray_icon::menu::MenuItem::new(
        orbit_core::i18n::tr(ui_lang, "Show tutorial", &[]),
        true,
        None,
    );
    let settings_item = tray_icon::menu::MenuItem::new(
        orbit_core::i18n::tr(ui_lang, "Settings...", &[]),
        true,
        None,
    );
    let quit = tray_icon::menu::MenuItem::new(
        orbit_core::i18n::tr(ui_lang, "Quit Orbit Companion", &[]),
        true,
        None,
    );
    let translate_item = tray_icon::menu::MenuItem::new(
        orbit_core::i18n::tr(ui_lang, "Translate and read aloud", &[]),
        true,
        None,
    );
    let stop_item = tray_icon::menu::MenuItem::new(
        orbit_core::i18n::tr(ui_lang, "Stop speaking", &[]),
        true,
        None,
    );
    let companion_item = tray_icon::menu::MenuItem::new(
        orbit_core::i18n::tr(
            ui_lang,
            if cfg.companion {
                "Hide companion"
            } else {
                "Show companion"
            },
            &[],
        ),
        true,
        None,
    );
    let _ = menu.append(&chat_item);
    let _ = menu.append(&companion_item);
    let _ = menu.append(&settings_item);
    let _ = menu.append(&translate_item);
    let _ = menu.append(&tutorial_item);
    let _ = menu.append(&stop_item);
    let _ = menu.append(&quit);
    let translate_id = translate_item.id().clone();
    let stop_id = stop_item.id().clone();
    let quit_id = quit.id().clone();
    let settings_id = settings_item.id().clone();
    let chat_id = chat_item.id().clone();
    let companion_id = companion_item.id().clone();
    let tutorial_id = tutorial_item.id().clone();
    let tray = tray_icon::TrayIconBuilder::new()
        .with_tooltip("Orbit Companion")
        .with_icon(tray_icon())
        .with_menu(Box::new(menu))
        .build()
        .expect("tray");
    let p = proxy.clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(move |e: tray_icon::menu::MenuEvent| {
        if e.id == update_id {
            let _ = p.send_event(Ev::UpdateOpen);
        } else if e.id == chat_id {
            let _ = p.send_event(Ev::ToggleChat);
        } else if e.id == companion_id {
            let _ = p.send_event(Ev::CompanionToggle);
        } else if e.id == translate_id {
            let _ = p.send_event(Ev::SpeakKey(true));
        } else if e.id == stop_id {
            let _ = p.send_event(Ev::StopSpeaking);
        } else if e.id == tutorial_id {
            let _ = p.send_event(Ev::ShowTutorial);
        } else if e.id == settings_id {
            let _ = p.send_event(Ev::OpenSettings);
        } else if e.id == quit_id {
            let _ = p.send_event(Ev::Quit);
        }
    }));

    let p = proxy.clone();
    tray_icon::TrayIconEvent::set_event_handler(Some(move |e: tray_icon::TrayIconEvent| {
        if matches!(e, tray_icon::TrayIconEvent::DoubleClick { .. }) {
            let _ = p.send_event(Ev::OpenSettings);
        }
    }));

    // Hotkeys and ticks reach the loop as events.
    let p = proxy.clone();
    #[cfg(windows)]
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            let _ = p.send_event(Ev::Hotkey(e.id));
        }
    }));
    #[cfg(target_os = "linux")]
    sys::hotkeys::start(move |id| {
        let _ = p.send_event(Ev::Hotkey(id));
    });
    let ticking = Arc::new(AtomicBool::new(false));
    {
        let (p, t) = (proxy.clone(), ticking.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(16));
            if t.load(Ordering::SeqCst) && p.send_event(Ev::Tick).is_err() {
                break;
            }
        });
    }

    let mut app = App {
        shared: shared.clone(),
        rt: rt.handle().clone(),
        #[cfg(windows)]
        mgr: GlobalHotKeyManager::new().expect("hotkeys"),
        hk: HashMap::new(),
        keys: HashMap::new(),
        web: WebContext::new(Some(
            sys::paths::portable_data()
                .unwrap_or_else(|| sys::paths::local().join("orbit-rs"))
                .join("webview"),
        )),
        ring: None,
        card: None,
        badge: None,
        badge_text: None,
        badge_hide_at: None,
        badge_hovered: false,
        badge_gen: 0,
        badge_pick: "translate".into(),
        settings: None,
        flash: None,
        flash_hide: None,
        spot: None,
        spot_hide: None,
        manual: None,
        manual_generation: 0,
        manual_tx: None,
        composer: None,
        manual_speech: None,
        bound: HashMap::new(),
        chat: None,
        speech: Default::default(),
        vc: Default::default(),
        voice: Default::default(),
        settings_generation: 0,
        model_revision: 0,
        model_download: None,
        model_removal: None,
        agent: Default::default(),
        chat_tools: None,
        mcp: mcp_host::McpHost::new(),
        upd: Default::default(),
        tray_menu: tray_menu.clone(),
        tray_update: update_item,
        region: None,
        screen_tool: false,
        capturing: false,
        tutorial: None,
        tutorial_keys: vec![],
        after_tour: false,
        shortcut_error: false,
        tray,
        tray_tutorial: tutorial_item,
        tray_translate: translate_item,
        tray_stop: stop_item,
        tray_chat: chat_item,
        theme: wry::Theme::Auto,
        ui_lang,
        tray_settings: settings_item,
        tray_quit: quit,
        tray_companion: companion_item,
        companion: Default::default(),
        chat_ctx: None,
        chat_origin: None,
        chat_origin_meta: None,
        chat_state: orbit_core::chat_route::ConversationState::new(),
        chat_models: chat_models::ChatModelCatalog::new(),
        chat_busy: false,
        chat_turn: None,
        chat_stopped_turn: None,
        chat_saves: chat_saves::ChatSaves::fresh(false),
        chat_transfer: None,
        chat_conv_seq: 0,
        rs: RingState::default(),
        cs: CardState::default(),
        esc: vec![],
        esc_id: None,
        ticking,
        proxy,
    };

    // Bind each on its own so one taken shortcut does not leave the others dead.
    let mut keys = vec![
        ("ring", cfg.shortcut.clone(), Target::Ring),
        ("speak", cfg.speak_shortcut.clone(), Target::Speak),
        (
            "translate",
            cfg.translate_shortcut.clone(),
            Target::Translate,
        ),
        ("chat", cfg.chat_shortcut.clone(), Target::Chat),
    ];
    if cfg.companion {
        keys.push((
            "companion",
            cfg.companion_shortcut.clone(),
            Target::Companion,
        ));
    }
    if cfg.voice_commands {
        keys.push(("voice", cfg.voice_shortcut.clone(), Target::Voice));
        if cfg.agent_control {
            keys.push(("agent", cfg.agent_shortcut.clone(), Target::Agent));
        }
    }
    let mut first_error = false;
    for (role, accel, target) in keys {
        if !app.bind_key(role, &accel, target).is_empty() && !take_fallback(&mut app, role, target)
        {
            first_error = true;
        }
    }
    app.shortcut_error = first_error;
    app.sync_mouse_hook(&cfg);
    let _ = app.proxy.send_event(Ev::VoiceEnable(cfg.voice_commands));
    if sys::autostart::is_installed_build() {
        sys::autostart::set(cfg.auto_start);
    }
    {
        // Electron told Orbit when Windows changed theme; here the two registry values are checked every couple of seconds.
        let p = app.proxy.clone();
        std::thread::spawn(move || {
            let mut last = (sys::theme::apps_use_dark(), sys::theme::taskbar_is_dark());
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let now = (sys::theme::apps_use_dark(), sys::theme::taskbar_is_dark());
                if now != last {
                    last = now;
                    if p.send_event(Ev::SystemTheme).is_err() {
                        break;
                    }
                }
            }
        });
    }
    updater::schedule(app.proxy.clone());
    {
        let p = app.proxy.clone();
        sys::instance::serve(move || {
            let _ = p.send_event(Ev::OpenSettings); // a second launch opens Settings in the running instance
        });
    }
    let _ = app.proxy.send_event(Ev::Warm);
    let _ = app.proxy.send_event(Ev::Startup);
    std::thread::spawn({
        let s = shared.clone();
        move || loop {
            let _ = s.store.history_list(); // prunes entries older than 7 days; the app can stay open for days
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
    if std::env::args().any(|a| a == "--tutorial") {
        let _ = app.proxy.send_event(Ev::ShowTutorial);
    }
    if std::env::args().any(|a| a == "--settings") {
        let _ = app.proxy.send_event(Ev::OpenSettings);
    }
    // Test builds only: ORBIT_AGENT_TASK runs a computer-control task a few seconds after start, so runs can be timed.
    #[cfg(debug_assertions)]
    if let Ok(task) = std::env::var("ORBIT_AGENT_TASK") {
        let proxy = app.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            let _ = proxy.send_event(Ev::AgentTask(task));
        });
    }
    std::thread::spawn({
        let s = shared.clone();
        move || s.capture.warm_up()
    });
    let _keep = rt;

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let ev = match event {
            Event::UserEvent(ev) => ev,
            Event::WindowEvent {
                window_id,
                event: tao::event::WindowEvent::CloseRequested,
                ..
            } => {
                if app
                    .card
                    .as_ref()
                    .is_some_and(|c| c.window.id() == window_id)
                {
                    app.dismiss();
                } else if app.settings.as_ref().is_some_and(|s| s.id() == window_id) {
                    app.settings = None; // closing Settings destroys it; the app stays in the tray
                } else if app.chat.as_ref().is_some_and(|c| c.id() == window_id) {
                    app.hide_chat();
                }
                return;
            }
            _ => return,
        };
        let Some((scope,ev))=app.rs.accept_event(ev) else{return;};
        if let Ev::Ipc(Win::Region(id,_),_) | Ev::Loaded(Win::Region(id,_))=&ev {
            if !app.rs.job.as_ref().is_some_and(|j|j.accepts(*id)){return;}
        }
        // A cancelled paste box must never submit into its replacement.
        if let Ev::Ipc(Win::Manual(generation), _) | Ev::Loaded(Win::Manual(generation)) = &ev {
            if app.manual.is_none() || *generation != app.manual_generation {
                return;
            }
        }
        if let Ev::Ipc(Win::Settings(generation), _) = &ev {
            if app.settings.is_none() || *generation != app.settings_generation {
                return;
            }
        }
        #[cfg(target_os = "linux")]
        if let Ev::Ipc(win, body) = &ev {
            if app.tts_ipc(*win, body) {
                return;
            }
        }
        match ev {
            #[cfg(target_os = "linux")]
            Ev::Tts(win, js) => app.tts_eval(win, &js),
            Ev::Tick => app.tick(target),
            Ev::Quit => {
                if let Some(job) = &app.model_download {
                    job.cancel.cancel();
                }
                app.rt.block_on(orbit_providers::ollama::unload_used());
                orbit_providers::ollama::stop_started();
                sys::wheel::stop();
                *flow = ControlFlow::Exit;
            }
            Ev::OpenSettings => app.open_settings(target),
            Ev::ToggleChat => app.toggle_chat(target),
            Ev::CompanionSync => app.companion_sync(target),
            Ev::ChatScreen(id, png) => app.chat_screen_done(id, png),
            Ev::CompanionToggle => app.companion_toggle(target),
            Ev::Loaded(Win::Companion) => {
                if let Some(w) = app.companion.win.as_mut() {
                    w.on_loaded();
                }
            }
            Ev::Ipc(Win::Companion, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.companion_ipc(target, &v);
                }
            }
            // First launch: the tour opens immediately; the privacy notice follows it (its dialog would sit under the overlay).
            Ev::Startup => {
                if app.shared.store.marker_seen("tutorial-done") {
                    app.run_after_tour();
                } else {
                    app.start_tutorial(target, true);
                }
            }
            Ev::ShowTutorial => app.start_tutorial(target, false),
            Ev::FirstRunDone => {
                if app.shortcut_error {
                    app.shortcut_error = false;
                    app.open_settings(target); // let the user pick another shortcut
                }
            }
            Ev::Loaded(Win::Tutorial) => {
                if let Some(t) = app.tutorial.as_mut() {
                    t.on_loaded();
                }
            }
            Ev::Ipc(Win::Tutorial, body) => {
                if serde_json::from_str::<Value>(&body).is_ok_and(|v| v["ch"] == "tutorial-done") {
                    app.close_tutorial();
                }
            }
            Ev::ChatCompleted(id, text, question, omitted) => {
                if app.chat_turn != Some(id) {
                    return;
                }
                // Stop can win after the worker has queued a successful response.
                if app.chat_stopped_turn == Some(id) {
                    app.finish_chat("chat-stopped", json!({"id":id}));
                    return;
                }
                if let Some((route, origin)) = app.chat_transfer.take() {
                    app.chat_origin = Some(route);
                    app.chat_origin_meta = Some((
                        origin.provider,
                        origin.host,
                        Some(origin.port),
                        origin.local,
                    ));
                    app.chat_ctx = None;
                    app.chat_saves.id = None;
                }
                let approved_note = orbit_core::chat_history::attachment_note(&question);
                app.persist_completed_chat_turn(id, question, &text);
                app.finish_chat(
                    "chat-done",
                    json!({"id":id,"text":text,"attachmentsOmitted":omitted,"approvedNote":approved_note}),
                );
            }
            Ev::VoiceTranscript(turn, result) => app.vc_transcript(target, turn, result),
            Ev::VoicePlayback(job, event) => app.vc_playback(target, job, event),
            Ev::Chat(ch, payload) if ch.starts_with("vc-") => app.vc_answer(target, ch, &payload),
            Ev::Chat(ch, payload) if ch.starts_with("companion-") => {
                app.companion_chat_event(ch, &payload);
            }
            Ev::Chat(ch, payload) => {
                if matches!(ch, "chat-delta" | "chat-stopped" | "chat-error") {
                    let Some(id) = payload["id"].as_u64() else {
                        return;
                    };
                    if app.chat_turn != Some(id) {
                        return;
                    }
                    if ch != "chat-delta" {
                        app.finish_chat(ch, payload);
                        return;
                    }
                    if app.chat_stopped_turn == Some(id) {
                        return;
                    }
                }
                if let Some(c) = app.chat.as_mut() {
                    c.emit(ch, &payload);
                }
            }
            Ev::ChatModels(id, result) => {
                let cfg = app.shared.store.load_settings();
                let value = app.chat_models.finish_refresh(&cfg, result);
                if let Some(c) = app.chat.as_ref() {
                    c.resolve(id, &value);
                }
            }
            Ev::ChatTool(p) => app.propose_tool(p),
            Ev::CompanionProposal(id, action) => app.review_companion_action(target, id, action),
            Ev::McpConnectDone(reply, server_id, epoch, result) => {
                let applied = app.mcp.finish_connect(&server_id, epoch, result);
                let cfg = app.shared.store.load_settings();
                let status = app.mcp_status_payload(&cfg);
                if applied {
                    if let Some(c) = app.chat.as_mut() {
                        c.emit("mcp-state", &status);
                    }
                }
                if let Some(r) = reply {
                    app.settings_resolve(
                        settings_ipc::reply_id(r, app.settings_generation),
                        json!({"ok": true, "mcpStatus": status}),
                    );
                }
            }
            Ev::McpCallDone(call_id, session_epoch, permission_epoch, result) => {
                let mut secret_vals = Vec::new();
                let cfg = app.shared.store.load_settings();
                for srv in &cfg.mcp.servers {
                    if let Some(tok) = app.mcp_token(&srv.id) {
                        secret_vals.push(tok);
                    }
                }
                let secret_refs: Vec<&str> = secret_vals.iter().map(String::as_str).collect();
                if let Some(payload) = app.mcp.finish_call(
                    call_id,
                    session_epoch,
                    permission_epoch,
                    result,
                    &secret_refs,
                ) {
                    if app.resolve_chat_tool(call_id, &payload) {
                        return;
                    }
                    if let Some(c) = app.chat.as_mut() {
                        c.emit("mcp-call-done", &payload);
                    }
                }
            }
            Ev::Loaded(Win::Chat) => {
                if let Some(c) = app.chat.as_mut() {
                    c.on_loaded();
                }
            }
            Ev::Ipc(Win::Chat, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.chat_ipc(target, &v);
                }
            }
            Ev::Warm => app.warm_up(target),
            Ev::RefreshUi => app.refresh_ui(target),
            Ev::AskText(tx, route) => app.ask_text(target, tx, route,None),
            Ev::Compose(tx,c)=>app.ask_text(target,tx,None,Some(c)),
            Ev::SpeakKey(t) => app.speak_key(target, t),
            Ev::StopSpeaking => app.stop_speaking(),
            Ev::SpeakText(text, translate, cfg) => {
                if translate {
                    app.speak_translated(target, text, *cfg);
                } else {
                    app.speak(target, &text, speech::Playback::from(cfg.as_ref()), false);
                }
            }
            Ev::SpeakAnswer(text, answer) => {
                if let Some(playback) = app.speech.approve_answer(answer, &app.shared.store.load_settings()) {
                    app.speak(target, &text, playback, true);
                }
            }
            Ev::SpeakTest(_) if app.vc.busy() => {},
            Ev::SpeakTest(playback) => {
                if app.is_speaking() {
                    app.stop_speaking();
                } else {
                    app.speak(
                        target,
                        "This is how Orbit will read your text aloud.",
                        playback,
                        false,
                    );
                }
            }
            Ev::CaptureDone => app.capturing = false,
            Ev::Speech(job, ch, payload) => app.speech_message(job, ch, payload),
            Ev::SpeechText(job, r, playback) => app.speech_text_ready(job, r, playback),
            Ev::Transcript(id, r) => app.transcript_done(target, id, r),
            Ev::VoiceEnable(on) => app.set_voice_enabled(target, on),
            Ev::PressVoice(_) => {}
            Ev::ScreenTool(id, cap) => app.start_screen_tool(id, cap),
            Ev::ScreensGrabbed(id, cap, shots) => app.screens_grabbed(target, id, cap, shots),

            Ev::AgentRender(v) => app.agent_render(target, v),
            Ev::AgentAsk(v, tx) => app.agent_ask(target, v, tx),
            Ev::AgentResolve => app.agent_resolve(false),
            Ev::AgentClickThrough(on) => app.agent_set_click_through(on),
            Ev::AgentEnded(msg, ok) => app.agent_ended(target, msg, ok),
            #[cfg(debug_assertions)]
            Ev::AgentTask(task) => app.on_voice_text(target, task, true, app.shared.store.load_settings(), None),
            Ev::FlashPointer => app.flash_pointer(target),
            Ev::CompanionSpot(id, area) => app.companion_spot(target, id, area),
            Ev::SystemTheme => {
                // Windows switched between light and dark: "System" follows it, and the tray glyph follows the taskbar.
                let cfg = app.shared.store.load_settings();
                app.apply_theme(&cfg);
                let _ = app.tray.set_icon(Some(tray_icon()));
            }
            Ev::UpdateCheck(r) => app.update_check(r),
            Ev::UpdateResult(r, res) => app.update_result(target, r, res),
            Ev::UpdateDownloaded(r) => app.update_downloaded(r),
            Ev::UpdateOpen => app.update_open(),
            Ev::ApplyUpdate => app.apply_update(),
            Ev::Loaded(Win::Agent) => app.agent_chip_loaded(),
            Ev::Ipc(Win::Agent, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.agent_ipc(target, &v);
                }
            }
            Ev::ShowRingWithText(t) => {
                app.close_popup();
                app.badge_hide();
                app.ring_show(target, RingSource::ScreenText(t));
            }
            Ev::Loaded(Win::Speech) => {
                if let Some(c) = app.speech.win.as_mut() {
                    c.on_loaded();
                }
            }
            Ev::Loaded(Win::Recorder) => {
                if let Some(r) = app.voice.rec.as_mut() {
                    r.on_loaded();
                }
            }
            Ev::Loaded(Win::Region(_,i)) => app.region_loaded(i),
            Ev::Ipc(Win::Speech, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.speech_ipc(&v);
                }
            }
            Ev::Ipc(Win::Recorder, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    if v["a"][0].is_string() {
                        app.vc_recorder(target, &v);
                    } else {
                        app.recorder_ipc(target, &v);
                    }
                }
            }
            Ev::Ipc(Win::Region(_,i), body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.region_ipc(i, &v);
                }
            }
            Ev::Loaded(Win::Flash) => {
                if let Some(f) = app.flash.as_mut() {
                    f.on_loaded();
                }
            }
            Ev::Loaded(Win::Manual(_)) => {
                if let Some(w) = app.manual.as_mut() {
                    w.on_loaded();
                }
            }
            Ev::Loaded(Win::Spot) => {
                if let Some(f) = app.spot.as_mut() {
                    f.on_loaded();
                }
            }
            Ev::Ipc(Win::Flash, _) | Ev::Ipc(Win::Spot, _) => {}
            Ev::Ipc(Win::Manual(_), body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    match v["ch"].as_str() {
                        Some("manual-submit") => {
                            let Some(text)=v["a"][0].as_str() else{return;};
                            let result=if let Some(c)=app.composer.as_ref(){
                                let Some(include)=v["a"][1].as_bool() else{return;};
                                let Some(data)=c.submit(text,include) else{return;};
                                data
                            }else{text.to_string()};
                            app.settle_manual(result)
                        }
                        Some("manual-cancel") => app.settle_manual(String::new()),
                        _ => {}
                    }
                }
            }
            Ev::SpeechModels(reply, purpose, states) => app.models_scanned(reply, purpose, states),
            Ev::Resolve(reply, v) => app.settings_resolve(settings_ipc::reply_id(reply, app.settings_generation), v),
            Ev::Hotkey(id) => match app.hk.get(&id).copied() {
                Some(Target::Ring) => app.toggle_ring(target),
                Some(Target::Chat) => app.toggle_chat(target),
                Some(Target::Companion) => app.companion_panel_key(target),
                Some(Target::AgentEnter) => app.agent_resolve(true),
                Some(Target::AgentPause) => app.agent_toggle_pause(target),
                Some(Target::Speak) => app.speak_key(target, false),
                Some(Target::Translate) => app.speak_key(target, true),
                Some(Target::Voice) => {
                    let accel = app
                        .bound
                        .get("voice")
                        .map(|(a, _)| a.clone())
                        .unwrap_or_default();
                    app.press_voice(target, &accel, false);
                }
                Some(Target::Agent) => {
                    let accel = app
                        .bound
                        .get("agent")
                        .map(|(a, _)| a.clone())
                        .unwrap_or_default();
                    app.press_voice(target, &accel, true);
                }
                Some(Target::TutorialNext) => {
                    if let Some(t) = app.tutorial.as_mut() {
                        t.emit("tutorial-next", &Value::Null);
                    }
                }
                Some(Target::Nav(n)) => app.nav(n),
                Some(Target::Popup(k)) => app.popup_key(k),
                Some(Target::Esc) => app.on_escape(),
                None => {}
            },
            Ev::Loaded(Win::Settings(_)) => {}
            Ev::Ipc(Win::Settings(_), body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.settings_ipc(&v);
                }
            }
            Ev::Loaded(Win::Ring) => {
                if let Some(r) = app.ring.as_mut() {
                    r.on_loaded();
                }
            }
            Ev::Loaded(Win::Card) => {
                if let Some(c) = app.card.as_mut() {
                    c.on_loaded();
                }
            }
            Ev::Ipc(Win::Card, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.card_ipc(&v);
                }
            }
            Ev::Ipc(Win::Ring, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.ring_ipc(&v);
                }
            }
            Ev::Loaded(Win::Badge) => {
                if let Some(b) = app.badge.as_mut() {
                    b.on_loaded();
                }
            }
            Ev::Ipc(Win::Badge, body) => {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    app.badge_ipc(target, &v);
                }
            }
            Ev::Captured(text) => app.on_captured(text),
            Ev::Wheel(d) => app.wheel(d),
            Ev::RingClick => app.nav(Nav::Enter),
            Ev::DismissRing => app.ring_hide(),
            Ev::DismissBadge => app.badge_hide(),
            Ev::HoldRelease => {
                // The page knows what is under the pointer: it picks that action or closes the menu.
                if app.shared.store.load_settings().hold_release {
                    if let Some(r) = app.ring.as_mut().filter(|r| r.visible) {
                        r.emit("ring-release", &json!(app.rs.open_id));
                    }
                }
            }
            Ev::QuickOpen(_x, _y) => {
                keys::cancel_alt_menu();
                app.badge_hide();
                app.toggle_ring(target);
            }
            Ev::SelectionCandidate(x, y, text_cur) => app.on_selection_candidate(x, y, text_cur),
            Ev::ShowBadge(gen, x, y, text,origin) => app.show_badge(target, gen, x, y, text,origin),
            Ev::Replaced(generation,ok)=>app.replaced(generation,ok),
            Ev::Scoped(..)=>{},
            Ev::RingFinished(id)=>{
                if app.rs.job.as_ref().is_some_and(|j|j.id==id){
                    app.rs.job=None;app.screen_tool=false;
                    app.release_escape(EscOwner::RingWork);
                }
            }
            Ev::ShowPopup(p,cancel)=>app.show_scoped_popup(target,p,cancel,scope),
            Ev::ReviewClosed(id) => {
                if app.cs.review.as_ref().is_some_and(|review| review.id == id) {
                    app.close_popup();
                }
            }
            Ev::Partial(t) => {
                if app.cs.kind == "loading" && app.cs.owner==scope && app.cs.cancel.as_ref().is_some_and(|c|!c.is_cancelled()) {
                    if let Some(c) = app.card.as_mut() {
                        c.emit("popup-partial",&json!({"invocation":app.cs.generation,"text":t}));
                    }
                }
            }
            Ev::ClosePopup => if app.cs.owner==scope{app.close_popup();},
        }
    });
}
