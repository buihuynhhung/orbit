//! Tao adapter for voice sessions. The panel never supplies audio, text or a destination.
use crate::{
    pipeline::{self, ChatTo},
    recognizer,
    speech::{CompanionPlayback, Playback},
    App, EscOwner, Ev,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use orbit_core::{
    chat::{ChatMessage, Role, CHAT_MAX_MESSAGE_CHARS},
    companion::{
        voice_session::{
            ConversationState as State, Effect, Event, ProcessingStage, SessionId, StartOptions,
            TurnId, VoiceConversation,
        },
        PANEL_MAX_MESSAGES,
    },
    recognition::RecognitionChoice,
    settings::{Settings, TtsProvider},
    voice::{check_wav, wav_ms, MAX_RECORD_MS, MIN_AUDIO_MS},
};
use orbit_providers::CancellationToken;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopWindowTarget;

#[derive(PartialEq)]
struct Routes {
    recognition: RecognitionChoice,
    model: String,
    chat: Value,
    playback: Playback,
    speaker: TtsProvider,
}

impl Routes {
    fn from(cfg: &Settings) -> Self {
        Self {
            recognition: cfg.stt_provider,
            model: cfg.stt_model_id.clone(),
            chat: pipeline::chat_info(cfg),
            playback: Playback::from(cfg),
            speaker: cfg.tts_provider,
        }
    }

    fn preview(&self) -> Value {
        let host = self.chat["host"].as_str().unwrap_or_default();
        let provider = self.chat["provider"].as_str().unwrap_or_default();
        json!({
            "recognition": if self.recognition == RecognitionChoice::Local { "Local" } else { "Google Gemini" },
            "chat": format!("{provider} ({host})"),
            "playback": match self.speaker {
                TtsProvider::System => "System",
                TtsProvider::Gemini => "Google Gemini",
                TtsProvider::Openai => "OpenAI",
                TtsProvider::Elevenlabs => "ElevenLabs",
                TtsProvider::Fishaudio => "Fish Audio",
                TtsProvider::Vieneu => "VieNeu",
            },
        })
    }
}

#[derive(Default)]
pub(crate) struct Session {
    core: VoiceConversation,
    token: u64,
    routes: Option<Routes>,
    capture: Option<u64>,
    deadline: Option<Instant>,
    cancel: Option<CancellationToken>,
    playback: Option<(u64, SessionId, TurnId)>,
    muted: bool,
    history: Vec<ChatMessage>,
    question: Option<String>,
    answer: Option<String>,
}

impl Session {
    pub(crate) fn busy(&self) -> bool {
        self.core.active_session().is_some() || self.playback.is_some()
    }

    fn accepts(&self, token: &Value) -> bool {
        self.routes.is_some() && token.as_str() == Some(self.token.to_string().as_str())
    }

    fn current(&self, id: u64, stage: ProcessingStage) -> Option<(SessionId, TurnId)> {
        let turn = self.core.active_turn()?;
        (turn.get() == id && self.core.state() == State::Processing(stage))
            .then_some((self.core.active_session()?, turn))
    }

    fn status(&self) -> &'static str {
        match self.core.state() {
            State::Idle => "idle",
            State::Listening
                if self.core.adapter_state().capture_active && self.capture.is_some() =>
            {
                "listening"
            }
            State::Listening => "waiting",
            State::Muted => "muted",
            State::Speaking if self.core.adapter_state().playback_active => "speaking",
            State::Processing(_) | State::Speaking => "processing",
            State::Error(_) => "error",
        }
    }

    fn remember(&mut self) {
        if let (Some(q), Some(a)) = (self.question.take(), self.answer.take()) {
            for (role, content) in [(Role::User, q), (Role::Assistant, a)] {
                self.history.push(ChatMessage {
                    role,
                    content,
                    attachments: None,
                });
            }
            if self.history.len() >= PANEL_MAX_MESSAGES {
                self.history.drain(..2);
            }
        }
    }

    fn cancel_work(&mut self) {
        if let Some(job) = self.cancel.take() {
            job.cancel();
        }
        self.question = None;
        self.answer = None;
        self.deadline = None;
    }
}

fn bounded(text: &str) -> bool {
    !text.trim().is_empty() && text.encode_utf16().count() <= CHAT_MAX_MESSAGE_CHARS
}

fn audio(data: &Value) -> Option<Vec<u8>> {
    let wav = B64
        .decode(data.as_str().filter(|s| s.len() <= 1_600_000)?)
        .ok()?;
    (check_wav(&wav) && (MIN_AUDIO_MS..=MAX_RECORD_MS as f64).contains(&wav_ms(&wav)))
        .then_some(wav)
}

impl App {
    fn vc_emit(&mut self, state: &str, mut data: Value) {
        data["session"] = json!(self.companion.session);
        data["state"] = json!(state);
        data["token"] = json!(self.vc.token.to_string());
        data["muted"] = json!(self.vc.muted);
        if let Some(w) = self.companion.win.as_mut() {
            w.emit("companion-voice", &data);
        }
    }

    fn vc_valid(&self, cfg: &Settings) -> bool {
        cfg.companion
            && self.companion.panel.is_some()
            && !self.companion.hidden
            && self.companion.win.as_ref().is_some_and(|w| w.visible)
            && self
                .vc
                .routes
                .as_ref()
                .is_some_and(|old| *old == Routes::from(cfg))
    }

    pub(crate) fn vc_settings_changed(&mut self, cfg: &Settings) {
        if self.vc.routes.is_some() && !self.vc_valid(cfg) {
            self.vc_end(true);
        }
    }

    pub(crate) fn vc_command(&mut self, target: &EventLoopWindowTarget<Ev>, a: &Value) {
        if self.companion.panel.is_none() || a[1].as_u64() != Some(self.companion.session) {
            return;
        }
        let Some(action) = a[0].as_str() else { return };
        if action == "preview" {
            if self.vc.busy() {
                if self.vc.core.active_session().is_none() {
                    self.vc_emit("error", json!({}));
                }
                return;
            }
            let cfg = self.shared.store.load_settings();
            self.vc.token = self.vc.token.saturating_add(1);
            let routes = Routes::from(&cfg);
            let preview = routes.preview();
            self.vc.routes = Some(routes);
            if !self.vc_valid(&cfg)
                || cfg.stt_provider == RecognitionChoice::Invalid
                || self.companion.thinking
            {
                return self.vc_end(true);
            }
            self.vc_emit("preview", preview);
            return;
        }
        if action == "end" && self.vc.core.active_session().is_none() && a[2] == "" {
            return self.vc_end(false);
        }
        if !self.vc.accepts(&a[2]) {
            return;
        }
        if action == "end" {
            return self.vc_end(false);
        }
        let active = self.vc.core.active_session().is_some();
        let event = match action {
            "single" | "continuous" if !active => {
                let cfg = self.shared.store.load_settings();
                if !self.vc_valid(&cfg)
                    || self.voice_busy()
                    || self.is_speaking()
                    || self.agent_busy()
                    || self.companion.thinking
                    || self.cs.review.is_some()
                    || self.capturing
                    || self.screen_tool
                    || cfg
                        .tts_provider
                        .secret_account()
                        .is_some_and(|k| self.shared.store.key(k).is_none())
                    || recognizer::prepare(
                        &self.shared.store.dir,
                        cfg.stt_provider,
                        &cfg.stt_model_id,
                        || self.shared.store.key("gemini"),
                    )
                    .is_err()
                {
                    return self.vc_end(true);
                }
                self.claim_escape(EscOwner::Conversation);
                Event::StartSession(if action == "continuous" {
                    StartOptions::continuous()
                } else {
                    StartOptions::single_turn()
                })
            }
            "mute" if active => {
                self.vc.muted = true;
                Event::Mute
            }
            "unmute" if active => {
                self.vc.muted = false;
                Event::Unmute
            }
            "interrupt" if active => Event::Interrupt,
            _ => return,
        };
        self.vc_apply(target, event);
    }

    fn vc_drop_capture(&mut self, cancel: bool) {
        if let Some(id) = self.vc.capture.take() {
            if let Some(rec) = self.voice.rec.as_mut() {
                if cancel {
                    rec.cancel_companion(&id.to_string());
                }
                rec.reset_after_companion();
            }
            if let Some(session) = self.vc.core.active_session() {
                self.vc.core.handle_event(Event::CaptureStopped {
                    session,
                    capture_id: id,
                });
            }
        }
    }

    pub(crate) fn vc_end(&mut self, error: bool) {
        if self.vc.routes.take().is_none() {
            return;
        }
        self.vc_drop_capture(true);
        self.vc.cancel_work();
        self.vc.history.clear();
        self.vc.muted = false;
        let cleanup = self.vc.core.handle_event(Event::EndSession);
        if let Some((job, _, _)) = self.vc.playback {
            self.stop_companion_speech(job);
        } else {
            // A rejected playback never owned a device and cannot send an acknowledgement.
            for effect in cleanup {
                if let Effect::StopPlayback { session, turn } = effect {
                    self.vc
                        .core
                        .handle_event(Event::PlaybackStopped { session, turn });
                }
            }
        }
        if !self.voice.on && self.voice.phase == crate::voice::Phase::Idle {
            self.voice.rec = None;
        }
        self.release_escape(EscOwner::Conversation);
        self.vc_emit(if error { "error" } else { "idle" }, json!({}));
        self.update_ticking();
    }

    pub(crate) fn vc_tick(&mut self, now: Instant) {
        if self.vc.deadline.is_some_and(|end| now >= end) {
            self.vc_end(true);
        }
    }

    fn vc_apply(&mut self, target: &EventLoopWindowTarget<Ev>, event: Event) {
        let effects = self.vc.core.handle_event(event);
        if self.vc.routes.is_none() {
            self.update_ticking();
            return;
        }
        if self.vc.core.state() == State::Idle {
            return self.vc_end(false);
        }
        let mut update = json!({});
        for effect in effects {
            match effect {
                Effect::StartCapture { capture_id, .. } => {
                    if !self.vc_valid(&self.shared.store.load_settings()) || self.is_speaking() {
                        return self.vc_end(true);
                    }
                    self.ensure_recorder(target);
                    let Some(rec) = self.voice.rec.as_mut() else {
                        return self.vc_end(true);
                    };
                    self.vc.capture = Some(capture_id);
                    self.vc.deadline = Some(Instant::now() + Duration::from_secs(10));
                    rec.emit("voice-rec-start", &json!(capture_id.to_string()));
                }
                Effect::StopCapture { .. } => {
                    if self.vc.core.state() == State::Muted {
                        self.vc_drop_capture(true);
                    }
                }
                Effect::RequestRecognition { .. } => {
                    let (Some(id), Some(rec)) = (self.vc.capture, self.voice.rec.as_mut()) else {
                        return self.vc_end(true);
                    };
                    self.vc.deadline = Some(Instant::now() + Duration::from_secs(4));
                    rec.emit("voice-rec-stop", &json!({"id":id.to_string(),"send":true}));
                }
                Effect::DiscardPendingAudio { .. } => {
                    self.vc_drop_capture(true);
                    self.vc.deadline = None;
                }
                Effect::CancelRecognition { .. } | Effect::CancelResponse { .. } => {
                    self.vc.cancel_work();
                    self.vc_drop_capture(true);
                }
                Effect::RequestResponse { turn, .. } => {
                    if !self.vc_valid(&self.shared.store.load_settings()) {
                        return self.vc_end(true);
                    }
                    let Some(question) = self.vc.question.clone() else {
                        return self.vc_end(true);
                    };
                    update["question"] = json!(question);
                    let mut messages = self.vc.history.clone();
                    messages.push(ChatMessage {
                        role: Role::User,
                        content: question,
                        attachments: None,
                    });
                    let draft = pipeline::ChatDraft {
                        messages,
                        context: None,
                        window_program: None,
                        window_permission: None,
                        selection: orbit_core::chat_route::ChatSelection::FollowSettings,
                        transfer: None,
                    };
                    let expected = self.vc.routes.as_ref().unwrap().chat.clone();
                    let cancel = self.shared.begin_chat(ChatTo::Voice);
                    self.vc.cancel = Some(cancel.clone());
                    self.vc.deadline = None;
                    self.rt.spawn(pipeline::run_chat(
                        self.shared.clone(),
                        turn.get(),
                        draft,
                        expected,
                        ChatTo::Voice,
                        cancel,
                        false,
                        None,
                    ));
                }
                Effect::StartPlayback { session, turn } => {
                    let cfg = self.shared.store.load_settings();
                    if !self.vc_valid(&cfg) {
                        return self.vc_end(true);
                    }
                    let Some(answer) = self.vc.answer.clone() else {
                        return self.vc_end(true);
                    };
                    update["answer"] = json!(answer);
                    let Some(job) = self.speak_companion(target, &answer, Playback::from(&cfg))
                    else {
                        return self.vc_end(true);
                    };
                    self.vc.playback = Some((job, session, turn));
                    self.vc.deadline = Some(Instant::now() + Duration::from_secs(300));
                }
                Effect::StopPlayback { .. } => {
                    self.vc.cancel_work();
                    if let Some((job, _, _)) = self.vc.playback {
                        self.stop_companion_speech(job);
                        self.vc.deadline = Some(Instant::now() + Duration::from_secs(10));
                    }
                }
            }
        }
        self.vc_emit(self.vc.status(), update);
        self.update_ticking();
    }

    pub(crate) fn vc_recorder(&mut self, target: &EventLoopWindowTarget<Ev>, msg: &Value) {
        let (Some(session), Some(capture_id)) = (self.vc.core.active_session(), self.vc.capture)
        else {
            return;
        };
        let a = &msg["a"];
        if a[0].as_str() != Some(capture_id.to_string().as_str()) {
            return;
        }
        let time = || a[1].as_u64().filter(|t| *t <= MAX_RECORD_MS + 1000);
        let event = match msg["ch"].as_str().unwrap_or_default() {
            "voice-rec-ready"
                if self.vc.core.state() == State::Listening
                    && !self.vc.core.adapter_state().capture_active =>
            {
                self.vc.deadline = Some(Instant::now() + Duration::from_secs(32));
                Event::CaptureStarted {
                    session,
                    capture_id,
                }
            }
            "voice-rec-speech-start" | "voice-rec-speech-end" => {
                let Some(at_ms) = time() else { return };
                if msg["ch"] == "voice-rec-speech-start" {
                    Event::SpeechStarted {
                        session,
                        capture_id,
                        at_ms,
                    }
                } else {
                    Event::SpeechEnded {
                        session,
                        capture_id,
                        at_ms,
                    }
                }
            }
            "voice-rec-silence" => {
                let (Some(speech_ended_at_ms), Some(elapsed_ms)) =
                    (time(), a[2].as_u64().filter(|t| *t <= MAX_RECORD_MS))
                else {
                    return;
                };
                Event::SilenceElapsed {
                    session,
                    capture_id,
                    speech_ended_at_ms,
                    elapsed_ms,
                }
            }
            "voice-rec-audio"
                if self.vc.core.state() == State::Processing(ProcessingStage::Recognizing) =>
            {
                self.vc_drop_capture(false);
                let cfg = self.shared.store.load_settings();
                let Some(turn) = self.vc.core.active_turn() else {
                    return self.vc_end(true);
                };
                if !self.vc_valid(&cfg) {
                    return self.vc_end(true);
                }
                let Some(wav) = audio(&a[1]) else {
                    return self.vc_end(true);
                };
                let Ok(engine) = recognizer::prepare(
                    &self.shared.store.dir,
                    cfg.stt_provider,
                    &cfg.stt_model_id,
                    || self.shared.store.key("gemini"),
                ) else {
                    return self.vc_end(true);
                };
                let cancel = CancellationToken::new();
                self.vc.cancel = Some(cancel.clone());
                self.vc.deadline = Some(Instant::now() + Duration::from_secs(90));
                let proxy = self.proxy.clone();
                self.rt.spawn(async move {
                    let result = recognizer::dispatch(engine, wav, cancel).await.ok();
                    let _ = proxy.send_event(Ev::VoiceTranscript(turn.get(), result));
                });
                return;
            }
            "voice-rec-fail" | "voice-rec-stopped" => return self.vc_end(true),
            _ => return,
        };
        self.vc_apply(target, event);
    }

    pub(crate) fn vc_transcript(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        id: u64,
        text: Option<String>,
    ) {
        let Some((session, turn)) = self.vc.current(id, ProcessingStage::Recognizing) else {
            return;
        };
        let Some(text) = text.filter(|t| bounded(t)) else {
            return self.vc_end(true);
        };
        self.vc.question = Some(text);
        self.vc_apply(target, Event::RecognitionCompleted { session, turn });
    }

    pub(crate) fn vc_answer(&mut self, target: &EventLoopWindowTarget<Ev>, ch: &str, v: &Value) {
        let Some(id) = v["id"].as_u64() else { return };
        let Some((session, turn)) = self.vc.current(id, ProcessingStage::AwaitingResponse) else {
            return;
        };
        if ch != "vc-done" || self.vc.cancel.as_ref().is_none_or(|c| c.is_cancelled()) {
            return self.vc_end(true);
        }
        let Some(text) = v["text"].as_str().filter(|t| bounded(t)) else {
            return self.vc_end(true);
        };
        self.vc.answer = Some(text.into());
        self.vc_apply(target, Event::ResponseReady { session, turn });
    }

    pub(crate) fn companion_speech_event(&mut self, job: u64, event: CompanionPlayback) {
        let _ = self.proxy.send_event(Ev::VoicePlayback(job, event));
    }

    pub(crate) fn vc_playback(
        &mut self,
        target: &EventLoopWindowTarget<Ev>,
        job: u64,
        event: CompanionPlayback,
    ) {
        let Some((current, session, turn)) = self.vc.playback else {
            return;
        };
        if current != job {
            return;
        }
        let stopping = self.vc.core.adapter_state().playback_stop_pending;
        let event = match event {
            CompanionPlayback::Started if !stopping => Event::PlaybackStarted { session, turn },
            CompanionPlayback::Finished if !stopping => {
                self.vc.playback = None;
                self.vc.deadline = None;
                self.vc.remember();
                Event::PlaybackFinished { session, turn }
            }
            CompanionPlayback::Stopped | CompanionPlayback::Finished if stopping => {
                self.vc.playback = None;
                self.vc.deadline = None;
                Event::PlaybackStopped { session, turn }
            }
            CompanionPlayback::Failed if !stopping => return self.vc_end(true),
            _ => return,
        };
        self.vc_apply(target, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbit_core::settings::ProviderId;

    #[test]
    fn consent_is_bound_to_all_destinations_including_private_paths() {
        let cfg = Settings {
            stt_provider: RecognitionChoice::Local,
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:8888/private-path/v1".into(),
            tts_provider: TtsProvider::System,
            ..Default::default()
        };
        let original = Routes::from(&cfg);
        let preview = original.preview();
        assert_eq!(preview["recognition"], "Local");
        assert_eq!(preview["playback"], "System");
        assert!(preview["chat"].as_str().unwrap().contains("127.0.0.1:8888"));
        assert!(!preview.to_string().contains("private-path"));
        for changed in [
            Settings {
                custom_url: "http://127.0.0.1:8888/other/v1".into(),
                ..cfg.clone()
            },
            Settings {
                custom_url: "https://example.invalid/v1".into(),
                ..cfg.clone()
            },
            Settings {
                stt_provider: RecognitionChoice::Gemini,
                ..cfg.clone()
            },
            Settings {
                tts_provider: TtsProvider::Openai,
                ..cfg.clone()
            },
            Settings {
                model: "other".into(),
                ..cfg.clone()
            },
        ] {
            assert!(Routes::from(&changed) != original);
        }
        let mut vc = Session {
            token: 7,
            routes: Some(original),
            ..Default::default()
        };
        assert!(!vc.accepts(&json!(7)));
        assert!(!vc.accepts(&json!("6")));
        assert!(vc.accepts(&json!("7")));
        vc.routes = None;
        assert!(!vc.accepts(&json!("7")));
    }

    #[test]
    fn cancellation_discards_unfinished_pairs_and_bounds_session_memory() {
        let mut vc = Session::default();
        for i in 0..10 {
            vc.question = Some(format!("q{i}"));
            vc.answer = Some(format!("a{i}"));
            vc.remember();
        }
        let cancel = CancellationToken::new();
        vc.cancel = Some(cancel.clone());
        vc.question = Some("cancelled".into());
        vc.answer = Some("interrupted".into());
        vc.cancel_work();
        vc.remember();
        assert!(cancel.is_cancelled());
        assert!(vc.history.len() < PANEL_MAX_MESSAGES);
        assert_eq!(vc.history.last().unwrap().content, "a9");
        for pair in vc.history.as_chunks::<2>().0 {
            assert_eq!(pair[0].role, Role::User);
            assert_eq!(pair[1].role, Role::Assistant);
            assert!(pair.iter().all(|m| m.attachments.is_none()));
        }
    }

    #[test]
    fn panel_waits_for_real_capture_and_rejects_interrupted_transcripts() {
        let mut vc = Session::default();
        let effects = vc
            .core
            .handle_event(Event::StartSession(StartOptions::continuous()));
        let Effect::StartCapture {
            session,
            capture_id,
        } = effects[0]
        else {
            panic!()
        };
        vc.capture = Some(capture_id);
        assert_eq!(vc.status(), "waiting");
        vc.core.handle_event(Event::CaptureStarted {
            session,
            capture_id,
        });
        assert_eq!(vc.status(), "listening");
        vc.core.handle_event(Event::SpeechStarted {
            session,
            capture_id,
            at_ms: 0,
        });
        vc.core.handle_event(Event::SpeechEnded {
            session,
            capture_id,
            at_ms: 800,
        });
        vc.core.handle_event(Event::SilenceElapsed {
            session,
            capture_id,
            speech_ended_at_ms: 800,
            elapsed_ms: 500,
        });
        assert_eq!(vc.status(), "processing");
        let id = vc.core.active_turn().unwrap().get();
        assert!(vc.current(id, ProcessingStage::Recognizing).is_some());
        assert!(vc.current(id, ProcessingStage::AwaitingResponse).is_none());
        vc.core.handle_event(Event::Interrupt);
        assert!(vc.current(id, ProcessingStage::Recognizing).is_none());
        assert_eq!(vc.status(), "waiting");
    }

    #[test]
    fn malformed_audio_and_oversize_text_are_not_dispatched() {
        for data in [
            Value::Null,
            json!("!"),
            json!(B64.encode([0; 44])),
            json!("a".repeat(1_600_001)),
        ] {
            assert!(audio(&data).is_none());
        }
        assert!(!bounded("   "));
        assert!(!bounded(&"a".repeat(CHAT_MAX_MESSAGE_CHARS + 1)));
    }
}
