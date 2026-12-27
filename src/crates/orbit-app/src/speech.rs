//! Read aloud: the chip that follows the pointer and the engines behind it. Ported from `speech.ts`.
//! Audio is fetched here (the key never reaches a page) and handed to the chip page as bytes; Windows voices speak from the page.
use crate::overlay::{Overlay, Win};
use crate::pipeline::Shared;
use crate::sys::screen;
use crate::{App, EscOwner, Ev};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use orbit_core::settings::{effective_tts_voice, Settings, SpeechRoute, TtsProvider};
use orbit_core::speech_text::{chunk_text, detect_lang, next_piece, PIECE_MAX};
use orbit_providers::tts::{
    stream_gemini, synthesize_elevenlabs, synthesize_fish_audio, synthesize_openai,
    synthesize_vieneu, ELEVENLABS_BASE, ELEVENLABS_CHUNK_MAX, FISH_AUDIO_BASE,
    FISH_AUDIO_CHUNK_MAX, GEMINI_BASE, OPENAI_CHUNK_MAX, OPENAI_URL, VIENEU_BASE, VIENEU_CHUNK_MAX,
};
use orbit_providers::{shared_client, CancellationToken, ErrorKind};
use serde_json::{json, Value};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopWindowTarget;
use tokio::sync::watch;

const W: f64 = 264.0;
const H: f64 = 72.0;
const ERROR_MS: u64 = 2500;

/// One clip being made.
type Clip = tokio::task::JoinHandle<Result<Vec<u8>, orbit_providers::ProviderError>>;

/// One immutable playback choice, captured before any asynchronous work.
#[derive(Debug, PartialEq)]
pub struct Playback {
    provider: TtsProvider,
    voice: String,
    rate: f64,
}

impl From<&Settings> for Playback {
    fn from(settings: &Settings) -> Self {
        Self {
            provider: settings.tts_provider,
            voice: effective_tts_voice(settings),
            rate: settings.rate,
        }
    }
}

#[test]
fn speech_routes_survive_async_settings_changes() {
    use orbit_core::settings::{action_route, ProviderId};
    let mut settings = Settings {
        provider: ProviderId::Ollama,
        tts_provider: TtsProvider::System,
        voice: "original".into(),
        rate: 1.25,
        ..Settings::default()
    };
    let capture = Ev::SpeakText("synthetic".into(), true, Box::new(settings.clone()));
    settings.provider = ProviderId::Openai;
    settings.tts_provider = TtsProvider::Gemini;
    let Ev::SpeakText(_, true, started) = capture else {
        unreachable!()
    };
    assert_eq!(action_route(&started, "translate").0, ProviderId::Ollama);
    let playback = Playback::from(started.as_ref());
    let result = Ev::SpeechText(1, Ok("synthetic".into()), playback);
    settings.voice = "changed".into();
    settings.rate = 0.5;
    let Ev::SpeechText(_, _, original) = result else {
        unreachable!()
    };
    assert_eq!(original.provider, TtsProvider::System);
    assert_eq!(original.voice, "original");
    assert_eq!(original.rate, 1.25);
    assert_ne!(original, Playback::from(&settings));
}

/// A queued reply must not inherit permission from a later re-enable.
pub struct PendingAnswer {
    playback: Playback,
    permission: CancellationToken,
}

#[test]
fn pending_answer_stays_silent_after_disable_switch_and_reenable() {
    let mut speech = SpeechState::default();
    let mut cfg = Settings {
        voice_read_answer: true,
        tts_provider: TtsProvider::Openai,
        ..Settings::default()
    };
    let selection = speech.watch_selection(SpeechRoute::voice(&cfg));
    let answer = speech.pending_answer(&cfg).unwrap();
    cfg.voice_read_answer = false;
    speech.settings_saved(&cfg);
    assert!(speech.pending_answer(&cfg).is_none());
    cfg.tts_provider = TtsProvider::System;
    speech.settings_saved(&cfg);
    assert!(!selection.cancelled());
    drop(selection); // the selection has been captured, the reply is still pending
    cfg.voice_read_answer = true;
    speech.settings_saved(&cfg);
    assert!(speech.approve_answer(answer, &cfg).is_none());
    let fresh = speech.pending_answer(&cfg).unwrap();
    assert_eq!(
        speech.approve_answer(fresh, &cfg),
        Some(Playback::from(&cfg))
    );
}

#[test]
fn pending_answer_checks_current_engine_and_retains_the_original_voice() {
    let mut speech = SpeechState::default();
    let mut cfg = Settings {
        voice_read_answer: true,
        tts_provider: TtsProvider::Openai,
        ..Settings::default()
    };
    let original = Playback::from(&cfg);
    let first = speech.pending_answer(&cfg).unwrap();
    let second = speech.pending_answer(&cfg).unwrap();
    cfg.rate = 1.25;
    cfg.voice = "synthetic".into();
    speech.settings_saved(&cfg);
    assert_eq!(speech.approve_answer(first, &cfg), Some(original));
    // Even if no Settings event arrived, do not redirect or use the stale provider.
    cfg.tts_provider = TtsProvider::System;
    assert!(speech.approve_answer(second, &cfg).is_none());
}

#[test]
fn queued_answer_cannot_regain_permission_when_settings_revert() {
    for disable in [true, false] {
        let mut speech = SpeechState::default();
        let cfg = Settings {
            voice_read_answer: true,
            ..Settings::default()
        };
        let queued = Ev::SpeakAnswer("synthetic".into(), speech.pending_answer(&cfg).unwrap());
        let mut changed = cfg.clone();
        if disable {
            changed.voice_read_answer = false;
        } else {
            changed.tts_provider = TtsProvider::System;
        }
        speech.settings_saved(&changed);
        speech.settings_saved(&cfg);
        let Ev::SpeakAnswer(_, answer) = queued else {
            unreachable!()
        };
        assert!(speech.approve_answer(answer, &cfg).is_none());
    }
}

/// Only Finished and Stopped mean that the output device has been released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompanionPlayback {
    Started,
    Finished,
    Failed,
    Stopped,
}

#[derive(Default)]
pub struct SpeechState {
    selections: Vec<Weak<PendingSelection>>,
    answer_permission: Option<(TtsProvider, CancellationToken)>,
    pub win: Option<Overlay>,
    pub speaking: bool,
    pub hide_at: Option<Instant>,
    pub job: Option<CancellationToken>,
    pub job_id: u64,
    companion: bool,
    /// A result card is open at the pointer, so the chip waits above it instead of covering it.
    pub above: bool,
}

/// A change away and back during a blocking capture still invalidates its text.
pub struct PendingSelection {
    route: SpeechRoute,
    cancel: CancellationToken,
}

impl PendingSelection {
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn valid(&self, store: &crate::store::Store) -> bool {
        !self.cancel.is_cancelled()
            && store.matches_speech_route(&self.route)
            && !self.cancel.is_cancelled()
    }
}

impl SpeechState {
    // While stopping a Companion job the worker token is gone, but the chip still
    // owns the device. Only an acknowledgement for that exact job may release it.
    fn playback_event(&self, msg: &Value) -> Option<CompanionPlayback> {
        let result = &msg["a"][0];
        if !self.speaking || result["job"].as_str()? != self.job_id.to_string() {
            return None;
        }
        match msg["ch"].as_str()? {
            "speech-stopped" if self.companion && self.job.is_none() => {
                Some(CompanionPlayback::Stopped)
            }
            "speech-started" if self.companion && self.job.is_some() => {
                Some(CompanionPlayback::Started)
            }
            "speech-done" if self.job.is_some() => Some(if result["ok"].as_bool()? {
                CompanionPlayback::Finished
            } else {
                CompanionPlayback::Failed
            }),
            _ => None,
        }
    }

    fn revoke_if_changed(&mut self, cfg: &Settings) {
        if let Some((provider, permission)) = &self.answer_permission {
            if !cfg.voice_read_answer || *provider != cfg.tts_provider {
                permission.cancel();
                self.answer_permission = None;
            }
        }
    }

    pub fn pending_answer(&mut self, cfg: &Settings) -> Option<PendingAnswer> {
        self.revoke_if_changed(cfg);
        cfg.voice_read_answer.then(|| {
            let (_, permission) = self
                .answer_permission
                .get_or_insert_with(|| (cfg.tts_provider, CancellationToken::new()));
            PendingAnswer {
                playback: Playback::from(cfg),
                permission: permission.clone(),
            }
        })
    }

    pub fn approve_answer(&self, answer: PendingAnswer, current: &Settings) -> Option<Playback> {
        (!answer.permission.is_cancelled()
            && current.voice_read_answer
            && current.tts_provider == answer.playback.provider)
            .then_some(answer.playback)
    }

    pub fn watch_selection(&mut self, route: SpeechRoute) -> Arc<PendingSelection> {
        self.selections.retain(|w| w.strong_count() != 0);
        let pending = Arc::new(PendingSelection {
            route,
            cancel: CancellationToken::new(),
        });
        self.selections.push(Arc::downgrade(&pending));
        pending
    }

    pub fn settings_saved(&mut self, next: &Settings) {
        self.revoke_if_changed(next);
        self.selections.retain(|weak| {
            let Some(pending) = weak.upgrade() else {
                return false;
            };
            if pending.route.matches(next) {
                return true;
            }
            pending.cancel.cancel();
            false
        });
    }
}

#[test]
fn companion_playback_requires_matching_chip_job_and_stop_ack() {
    use CompanionPlayback::*;
    let mut state = SpeechState {
        speaking: true,
        companion: true,
        job: Some(CancellationToken::new()),
        job_id: u64::MAX,
        ..Default::default()
    };
    let event = |ch: &str, job: Value, ok: Value| json!({"ch":ch,"a":[{"job":job,"ok":ok}]});
    let current = json!(state.job_id.to_string());
    let started = event("speech-started", current.clone(), Value::Null);
    let finished = event("speech-done", current.clone(), json!(true));
    let failed = event("speech-done", current.clone(), json!(false));
    let stopped = event("speech-stopped", current.clone(), Value::Null);
    assert_eq!(state.playback_event(&started), Some(Started));
    assert_eq!(state.playback_event(&finished), Some(Finished));
    assert_eq!(state.playback_event(&failed), Some(Failed));
    assert_eq!(state.playback_event(&stopped), None);
    for malformed in [
        event("speech-done", current, json!("true")),
        event("speech-done", json!(state.job_id), json!(true)),
        event("speech-done", json!("1"), json!(true)),
        json!({"ch":"speech-done","a":[{"ok":true}]}),
    ] {
        assert_eq!(state.playback_event(&malformed), None);
    }
    state.job = None;
    for late in [
        started,
        finished,
        failed,
        event("speech-stopped", json!("1"), Value::Null),
    ] {
        assert_eq!(state.playback_event(&late), None);
    }
    assert_eq!(state.playback_event(&stopped), Some(Stopped));
    state.speaking = false;
    assert_eq!(state.playback_event(&stopped), None);
}

impl App {
    fn ensure_chip(&mut self, target: &EventLoopWindowTarget<Ev>) {
        if self.speech.win.is_none() {
            let html = include_str!("../../../ui/speech/speech.html");
            let w = Overlay::new(
                target,
                self.proxy.clone(),
                &mut self.web,
                Win::Speech,
                html,
                (W, H),
            );
            w.click_through();
            self.speech.win = Some(w);
        }
    }

    pub(crate) fn chip_place(&mut self) {
        let (cx, cy) = screen::cursor();
        let m = screen::monitor_at(cx, cy);
        let s = m.scale;
        let (w, h) = ((W * s).round(), (H * s).round());
        let x = (cx + 12.0 * s).clamp(m.work.x, (m.work.x + m.work.w - w).max(m.work.x));
        let want_y = if self.speech.above {
            cy - h - 12.0 * s
        } else {
            cy + 12.0 * s
        };
        let y = want_y.clamp(m.work.y, (m.work.y + m.work.h - h).max(m.work.y));
        if let Some(c) = self.speech.win.as_ref() {
            c.set_bounds(x.round() as i32, y.round() as i32, w as u32, h as u32);
        }
    }

    /// Shows the chip, sticks it to the pointer (the tick keeps it there), then lets the caller send its first message.
    fn chip_reveal(&mut self) {
        self.chip_place();
        if let Some(c) = self.speech.win.as_mut() {
            c.show();
        }
        self.update_ticking();
    }

    pub(crate) fn chip_hide_now(&mut self) {
        self.speech.hide_at = None;
        if let Some(c) = self.speech.win.as_mut() {
            c.hide();
        }
        self.update_ticking();
    }

    pub(crate) fn is_speaking(&self) -> bool {
        self.speech.speaking
    }

    /// Ordinary read-aloud owns Esc. A Companion session already owns it.
    fn speech_open(&mut self, companion: bool) -> (u64, CancellationToken) {
        self.speech.hide_at = None;
        if let Some(j) = self.speech.job.take() {
            j.cancel();
        }
        self.speech.speaking = true;
        self.speech.companion = companion;
        if !companion {
            self.claim_escape(EscOwner::Speech);
        }
        self.chip_place();
        let ctl = CancellationToken::new();
        self.speech.job = Some(ctl.clone());
        self.speech.job_id += 1;
        (self.speech.job_id, ctl)
    }

    fn chip_emit(&mut self, mut payload: Value) {
        if self.speech.speaking {
            payload["job"] = json!(self.speech.job_id.to_string());
            payload["companion"] = json!(self.speech.companion);
        }
        if let Some(c) = self.speech.win.as_mut() {
            c.emit("speech-play", &payload);
        }
    }

    /// Sends one text to the chosen engine. Returns false when there is nothing to read.
    fn speech_play(
        &mut self,
        job: u64,
        ctl: &CancellationToken,
        text: &str,
        playback: Playback,
    ) -> bool {
        let Playback {
            provider: engine,
            voice,
            rate,
        } = playback;
        let limits: Vec<usize> = match engine {
            TtsProvider::Openai => vec![OPENAI_CHUNK_MAX],
            TtsProvider::Elevenlabs => vec![ELEVENLABS_CHUNK_MAX],
            TtsProvider::Fishaudio => vec![FISH_AUDIO_CHUNK_MAX],
            TtsProvider::Vieneu => vec![VIENEU_CHUNK_MAX],
            TtsProvider::Gemini | TtsProvider::System => vec![],
        };
        let chunks = chunk_text(text, &limits);
        if chunks.is_empty() {
            return false;
        }
        if engine == TtsProvider::System {
            self.chip_emit(json!({"mode": "system", "chunks": chunks, "voice": voice, "rate": rate, "lang": detect_lang(text)}));
        } else {
            // A cloud voice needs a moment for the first sound; say so instead of showing "Reading aloud" over silence.
            self.chip_emit(json!({"mode": "status", "label": "Preparing voice", "audio": true}));
            let (shared, ctl) = (self.shared.clone(), ctl.clone());
            if engine == TtsProvider::Gemini {
                let (_, rx) = watch::channel((text.to_string(), true));
                self.rt
                    .spawn(play_gemini(shared, job, rx, voice, rate, ctl));
            } else {
                self.rt
                    .spawn(play_chunked(shared, job, engine, chunks, voice, rate, ctl));
            }
        }
        true
    }

    /// Reads text aloud: OpenAI or Gemini neural voices, Windows voices if chosen in Settings. Never logs the text.
    pub(crate) fn speak(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        text: &str,
        playback: Playback,
        above: bool,
    ) {
        if self.vc.busy()
            || self.speech.companion && self.speech.speaking
            || chunk_text(text, &[]).is_empty()
        {
            return;
        }
        self.speech.above = above;
        self.ensure_chip(target);
        let (job, ctl) = self.speech_open(false);
        self.chip_reveal();
        self.speech_play(job, &ctl, text, playback);
    }

    /// Voice Companion owns Esc throughout the session. The chip only plays the
    /// already consented route and reports its job ID back to that session.
    pub(crate) fn speak_companion(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        text: &str,
        playback: Playback,
    ) -> Option<u64> {
        if self.is_speaking() || chunk_text(text, &[]).is_empty() {
            return None;
        }
        self.speech.above = false;
        self.ensure_chip(target);
        let (job, ctl) = self.speech_open(true);
        self.chip_reveal();
        if !self.speech_play(job, &ctl, text, playback) {
            self.speech.job = None;
            self.speech.speaking = false;
            self.chip_hide_now();
            return None;
        }
        Some(job)
    }

    pub(crate) fn stop_companion_speech(&mut self, job: u64) {
        if !self.speech.companion || self.speech.job_id != job {
            return;
        }
        if !self.speech.speaking {
            // The chip finished before a queued interrupt reached the event loop.
            self.companion_speech_event(job, CompanionPlayback::Stopped);
        } else if let Some(worker) = self.speech.job.take() {
            worker.cancel();
            if let Some(c) = self.speech.win.as_mut() {
                c.emit("speech-stop", &json!({"job": job.to_string()}));
            }
        }
    }

    /// Translates first (the chip says so), then reads the translation. Esc cancels at either stage.
    pub(crate) fn speak_translated(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        text: String,
        cfg: Settings,
    ) {
        if self.vc.busy() || self.speech.companion && self.speech.speaking {
            return;
        }
        self.speech.above = false;
        self.ensure_chip(target);
        let (job, ctl) = self.speech_open(false);
        self.chip_reveal();
        self.chip_emit(json!({"mode": "status", "label": "Translating", "audio": true}));
        let shared = self.shared.clone();
        self.rt.spawn(crate::pipeline::translate_for_speech(
            shared, job, ctl, text, cfg,
        ));
    }

    /// The translation is back: read it, or say why not.
    pub(crate) fn speech_text_ready(
        &mut self,
        job: u64,
        result: Result<String, String>,
        playback: Playback,
    ) {
        if job != self.speech.job_id || !self.speech.speaking {
            return;
        }
        let Some(ctl) = self.speech.job.clone() else {
            return;
        };
        match result {
            Err(m) => self.chip_emit(json!({"mode": "error", "error": m})),
            Ok(text) => {
                if !self.speech_play(job, &ctl, &text, playback) {
                    self.chip_emit(json!({"mode": "error", "error": "Nothing to read."}));
                }
            }
        }
    }

    /// A message from a cloud-voice task, ignored if that job is no longer the current one.
    pub(crate) fn speech_message(&mut self, job: u64, channel: &'static str, mut payload: Value) {
        if job != self.speech.job_id || !self.speech.speaking || self.speech.job.is_none() {
            return;
        }
        payload["job"] = json!(job.to_string());
        payload["companion"] = json!(self.speech.companion);
        if let Some(c) = self.speech.win.as_mut() {
            c.emit(channel, &payload);
        }
    }

    pub(crate) fn stop_speaking(&mut self) {
        if !self.speech.speaking {
            return;
        }
        if self.speech.companion {
            let job = self.speech.job_id;
            if self.speech.job.is_some() {
                self.companion_speech_event(job, CompanionPlayback::Failed);
                self.stop_companion_speech(job);
            }
            return;
        }
        self.speech.speaking = false;
        if let Some(j) = self.speech.job.take() {
            j.cancel();
        }
        self.release_escape(EscOwner::Speech);
        if let Some(c) = self.speech.win.as_mut() {
            c.emit("speech-stop", &Value::Null);
        }
        self.chip_hide_now();
    }

    /// The chip, lent to voice commands: shown at the pointer without a read-aloud job. A read in progress is stopped first.
    pub(crate) fn chip_show(&mut self, target: &EventLoopWindowTarget<Ev>, payload: Value) {
        if self.vc.busy() || self.speech.companion && self.speech.speaking {
            return;
        }
        if self.speech.speaking {
            self.stop_speaking();
        }
        self.ensure_chip(target);
        self.speech.hide_at = None;
        self.chip_reveal();
        self.chip_emit(payload);
    }

    /// Changes what the shown chip says, or feeds its level meter.
    pub(crate) fn chip_send(&mut self, payload: Value) {
        self.chip_emit(payload);
    }

    pub(crate) fn chip_hide(&mut self) {
        if !self.speech.speaking {
            self.chip_hide_now(); // never take down a read-aloud that started meanwhile
        }
    }

    /// Shows a failure on the chip for a moment.
    pub(crate) fn chip_error(&mut self, target: &EventLoopWindowTarget<Ev>, message: &str) {
        self.chip_show(target, json!({"mode": "error", "error": message}));
        self.speech.hide_at = Some(Instant::now() + Duration::from_millis(ERROR_MS));
    }

    pub(crate) fn speech_ipc(&mut self, msg: &Value) {
        let Some(event) = self.speech.playback_event(msg) else {
            return;
        };
        if self.speech.companion {
            let job = self.speech.job_id;
            match event {
                CompanionPlayback::Started => {}
                CompanionPlayback::Failed => self.stop_companion_speech(job),
                CompanionPlayback::Finished | CompanionPlayback::Stopped => {
                    self.speech.speaking = false;
                    self.speech.job = None;
                    self.chip_hide_now();
                }
            }
            self.companion_speech_event(job, event);
            return;
        }
        self.speech.speaking = false;
        self.release_escape(EscOwner::Speech);
        // On failure the chip shows the reason for a moment before it goes away.
        if event == CompanionPlayback::Finished {
            self.chip_hide_now();
        } else {
            self.speech.hide_at = Some(Instant::now() + Duration::from_millis(ERROR_MS));
        }
    }

    pub(crate) fn speech_tick(&mut self, now: Instant) {
        if self.speech.win.as_ref().is_some_and(|c| c.visible) {
            if self.speech.hide_at.is_some_and(|t| now >= t) {
                self.chip_hide_now();
            } else {
                self.chip_place();
            }
        }
    }
}

pub(crate) fn should_warm_voice(
    provider: TtsProvider,
    has_gemini_key: bool,
    translate_approved: bool,
) -> bool {
    provider == TtsProvider::Gemini && has_gemini_key && translate_approved
}

/// Opens the connection while the selection is still being read, which saves its set-up time later.
pub(crate) async fn warm_voice(
    provider: TtsProvider,
    has_gemini_key: bool,
    translate_approved: bool,
) {
    if should_warm_voice(provider, has_gemini_key, translate_approved) {
        // No key and no text: only the connection matters. Reading the answer to its end puts it back for the next request.
        if let Ok(r) = shared_client().get(GEMINI_BASE).send().await {
            let _ = r.bytes().await;
        }
    }
}

/// Starts live Gemini TTS streaming only after Translate destination consent passes.
pub(crate) fn spawn_live_gemini(
    shared: Arc<Shared>,
    job: u64,
    voice: String,
    rate: f64,
    ctl: CancellationToken,
) -> watch::Sender<(String, bool)> {
    let (tx, rx) = watch::channel((String::new(), false));
    tokio::spawn(play_gemini(shared, job, rx, voice, rate, ctl));
    tx
}

#[test]
fn ov06_warm_voice_never_runs_for_local_unconfigured_or_unapproved_routes() {
    for provider in [
        TtsProvider::System,
        TtsProvider::Openai,
        TtsProvider::Elevenlabs,
        TtsProvider::Fishaudio,
        TtsProvider::Vieneu,
    ] {
        assert!(!should_warm_voice(provider, true, true), "{provider:?}");
    }
    assert!(!should_warm_voice(TtsProvider::Gemini, false, true));
    assert!(!should_warm_voice(TtsProvider::Gemini, true, false));
    assert!(!should_warm_voice(TtsProvider::Gemini, false, false));
    assert!(should_warm_voice(TtsProvider::Gemini, true, true));
}

/// Reads `text` (what is written so far, and whether it is complete) with a Gemini voice and plays it as it arrives.
async fn play_gemini(
    shared: Arc<Shared>,
    job: u64,
    mut text: watch::Receiver<(String, bool)>,
    voice: String,
    rate: f64,
    ctl: CancellationToken,
) {
    let send = |channel: &'static str, p: Value| {
        if !ctl.is_cancelled() {
            let _ = shared.proxy.send_event(Ev::Speech(job, channel, p));
        }
    };
    let key = shared.store.key("gemini");
    let t = Instant::now();
    let (mut pos, mut started) = (0, false);
    loop {
        let (all, done) = text.borrow_and_update().clone();
        // A translation whose stream broke is redone from the start, so `pos` can land inside a character of the new text.
        while pos < all.len() && !all.is_char_boundary(pos) {
            pos += 1;
        }
        let Some(n) = all.get(pos..).and_then(|rest| next_piece(rest, done)) else {
            if done {
                break;
            }
            tokio::select! {
                _ = ctl.cancelled() => return,
                r = text.changed() => if r.is_err() { return }, // the translation failed and said so
            }
            continue;
        };
        // Same clean-up as the other voices: a line break is a pause, lines of symbols are left out.
        let piece = chunk_text(&all[pos..pos + n], &[PIECE_MAX * 2]).join(" ");
        pos += n;
        if piece.is_empty() {
            continue;
        }
        if !started {
            println!("speech text_ms={}", t.elapsed().as_millis());
        }
        let r = stream_gemini(
            shared_client(),
            GEMINI_BASE,
            &piece,
            key.as_deref(),
            &voice,
            &ctl,
            |hz, pcm| {
                if !started {
                    started = true;
                    println!("speech first_audio_ms={}", t.elapsed().as_millis());
                    send("speech-play", json!({"mode": "pcm", "rate": rate}));
                }
                send(
                    "speech-audio",
                    json!({"data": B64.encode(pcm), "hz": hz, "last": false}),
                );
            },
        )
        .await;
        if let Err(e) = r {
            return send("speech-play", json!({"mode": "error", "error": e.message}));
        }
    }
    if started {
        send("speech-audio", json!({"data": "", "last": true}));
    } else {
        send(
            "speech-play",
            json!({"mode": "error", "error": "Nothing to read."}),
        );
    }
}

/// Fetches audio chunk by chunk (the key never reaches a page) and queues it for playback.
async fn play_chunked(
    shared: Arc<Shared>,
    job: u64,
    engine: TtsProvider,
    chunks: Vec<String>,
    voice: String,
    rate: f64,
    ctl: CancellationToken,
) {
    let send = |channel: &'static str, p: Value| {
        if !ctl.is_cancelled() {
            let _ = shared.proxy.send_event(Ev::Speech(job, channel, p));
        }
    };
    let key = engine
        .secret_account()
        .and_then(|acc| shared.store.key(acc));
    // Two clips are always in flight: the next one is made while the current one plays, so there is no gap between them.
    let mut jobs: Vec<Option<Clip>> = (0..chunks.len()).map(|_| None).collect();
    let start = |i: usize, jobs: &mut [Option<Clip>]| {
        if i >= chunks.len() || jobs[i].is_some() {
            return;
        }
        let (text, key, voice, ctl) = (chunks[i].clone(), key.clone(), voice.clone(), ctl.clone());
        jobs[i] = Some(tokio::spawn(async move {
            match engine {
                TtsProvider::Openai => {
                    synthesize_openai(
                        shared_client(),
                        OPENAI_URL,
                        &text,
                        key.as_deref(),
                        &voice,
                        &ctl,
                    )
                    .await
                }
                TtsProvider::Elevenlabs => {
                    synthesize_elevenlabs(
                        shared_client(),
                        ELEVENLABS_BASE,
                        &text,
                        key.as_deref(),
                        &voice,
                        &ctl,
                    )
                    .await
                }
                TtsProvider::Fishaudio => {
                    synthesize_fish_audio(
                        shared_client(),
                        FISH_AUDIO_BASE,
                        &text,
                        key.as_deref(),
                        &voice,
                        &ctl,
                    )
                    .await
                }
                TtsProvider::Vieneu => {
                    synthesize_vieneu(
                        shared_client(),
                        VIENEU_BASE,
                        &text,
                        key.as_deref(),
                        &voice,
                        &ctl,
                    )
                    .await
                }
                TtsProvider::Gemini | TtsProvider::System => {
                    Err(orbit_providers::ProviderError::new(
                        ErrorKind::Provider,
                        "Unsupported voice engine.",
                    ))
                }
            }
        }));
    };
    start(0, &mut jobs);
    start(1, &mut jobs);
    for i in 0..chunks.len() {
        let Some(h) = jobs[i].take() else { return };
        let data = match h.await {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                if ctl.is_cancelled() || e.kind == ErrorKind::Cancelled {
                    return;
                }
                return send("speech-play", json!({"mode": "error", "error": e.message}));
            }
            Err(_) => {
                return send(
                    "speech-play",
                    json!({"mode": "error", "error": "Could not read aloud."}),
                )
            }
        };
        start(i + 2, &mut jobs);
        if i == 0 {
            send("speech-play", json!({"mode": "audio", "rate": rate}));
        }
        send(
            "speech-audio",
            json!({"data": B64.encode(&data), "last": i == chunks.len() - 1}),
        );
    }
}
