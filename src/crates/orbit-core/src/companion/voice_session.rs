//! Pure, deterministic conversation state machine for 1.6.0 Voice Companion (VC-01 through VC-05).
//!
//! This module manages only session/turn identifiers, lifecycle states, turn-detection metadata,
//! cancellation rules, and declarative side-effect descriptions. It contains no audio capture,
//! playback, VAD engine, UI, OS, network, or provider code, and never stores raw audio,
//! transcripts, API keys, or private user content.

/// Monotonic identifier for a single voice conversation session.
///
/// Identifiers start at `1` and are never reused within a `VoiceConversation` instance so
/// delayed callbacks from an earlier session can never match a newer session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(u64);

impl SessionId {
    /// Creates a session identifier from a raw non-zero value.
    pub const fn new(value: u64) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    /// Returns the underlying monotonic numeric identifier.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Monotonic identifier for a single spoken user turn within a session.
///
/// Turn identifiers are strictly increasing across all sessions (never reset to `1` on a new
/// session) so late callbacks from a cancelled or completed turn cannot alias a later turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TurnId(u64);

impl TurnId {
    /// Creates a turn identifier from a raw non-zero value.
    pub const fn new(value: u64) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    /// Returns the underlying monotonic numeric identifier.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Conversation pacing mode chosen explicitly for one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationMode {
    /// One spoken turn and one spoken reply, then the session ends automatically.
    SingleTurn,
    /// Returns to listening after playback finishes, requiring explicit per-session opt-in.
    Continuous,
}

/// Explicit per-session consent parameters required to start a voice session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartOptions {
    /// Must be `true` (explicit user action) before the microphone may be requested.
    pub explicit_user_consent: bool,
    /// Session pacing mode; never inherited from previous sessions.
    pub mode: ConversationMode,
    /// Must be `true` when `mode == ConversationMode::Continuous`.
    pub explicit_continuous_opt_in: bool,
}

impl StartOptions {
    /// Convenience constructor for an explicitly consented single-turn session.
    pub const fn single_turn() -> Self {
        Self {
            explicit_user_consent: true,
            mode: ConversationMode::SingleTurn,
            explicit_continuous_opt_in: false,
        }
    }

    /// Convenience constructor for an explicitly consented continuous session.
    pub const fn continuous() -> Self {
        Self {
            explicit_user_consent: true,
            mode: ConversationMode::Continuous,
            explicit_continuous_opt_in: true,
        }
    }
}

/// Caller-supplied parameters for synthetic turn detection.
///
/// Production silence thresholds and VAD/barge-in policies remain open until real audio
/// integration; tests and future adapters inject this configuration explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnDetectionConfig {
    /// Minimum silence duration (in milliseconds) after `SpeechEnded` to commit a turn.
    pub silence_commit_ms: u64,
}

impl Default for TurnDetectionConfig {
    fn default() -> Self {
        Self {
            silence_commit_ms: 500,
        }
    }
}

/// Recoverable failure reasons surfaced by the state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureReason {
    RecognitionFailed,
    PlaybackFailed,
    MicrophonePermissionRevoked,
}

/// Sub-stage inside [`ConversationState::Processing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessingStage {
    Recognizing,
    AwaitingResponse,
}

/// Logical (desired) conversation state owned by the state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationState {
    Idle,
    Listening,
    Processing(ProcessingStage),
    Speaking,
    Muted,
    Error(FailureReason),
}

/// Utterance tracking inside `Listening` for synthetic VAD/turn events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UtterancePhase {
    WaitingForSpeech,
    InSpeech { started_at_ms: u64 },
    AwaitingSilence { speech_ended_at_ms: u64 },
}

/// Adapter-confirmed runtime state, tracked separately from desired [`ConversationState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AdapterState {
    /// Whether the audio capture adapter has confirmed the microphone is open.
    pub capture_active: bool,
    /// Whether the playback adapter has confirmed speaker playback is active.
    pub playback_active: bool,
    /// Whether a `StopPlayback` effect has been issued and not yet confirmed by `PlaybackStopped`.
    pub playback_stop_pending: bool,
}

/// Events delivered to the voice conversation state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// User explicitly requests starting a new voice conversation session.
    StartSession(StartOptions),
    /// Echo the ID from StartCapture on every capture and VAD callback, including
    /// queued callbacks after a mute, interruption or continuous turn boundary.
    /// Capture adapter confirms microphone capture is now open.
    CaptureStarted { capture_id: u64, session: SessionId },
    /// Capture adapter confirms microphone capture has stopped.
    CaptureStopped { capture_id: u64, session: SessionId },
    /// Synthetic VAD event: user speech onset detected at injected timestamp `at_ms`.
    SpeechStarted {
        capture_id: u64,
        session: SessionId,
        at_ms: u64,
    },
    /// Synthetic VAD event: user speech offset detected at injected timestamp `at_ms`.
    SpeechEnded {
        capture_id: u64,
        session: SessionId,
        at_ms: u64,
    },
    /// Synthetic silence event reporting elapsed silence after speech end.
    SilenceElapsed {
        capture_id: u64,
        session: SessionId,
        speech_ended_at_ms: u64,
        elapsed_ms: u64,
    },
    /// Speech recognition adapter finished transcribing `turn` (transcript stays outside this core).
    RecognitionCompleted { session: SessionId, turn: TurnId },
    /// Speech recognition adapter failed for `turn`.
    RecognitionFailed { session: SessionId, turn: TurnId },
    /// Companion response pipeline produced a reply ready for playback for `turn`.
    ResponseReady { session: SessionId, turn: TurnId },
    /// Playback adapter confirmed audio playback started for `turn`.
    PlaybackStarted { session: SessionId, turn: TurnId },
    /// Playback adapter confirmed audio playback finished naturally for `turn`.
    PlaybackFinished { session: SessionId, turn: TurnId },
    /// Playback adapter confirmed playback has fully stopped after cancellation/interruption.
    PlaybackStopped { session: SessionId, turn: TurnId },
    /// Playback adapter failed while playing `turn`.
    PlaybackFailed { session: SessionId, turn: TurnId },
    /// Explicit user interruption (barge-in / stop current processing or reply to speak again).
    Interrupt,
    /// Explicit user mute: stops microphone capture and discards pending audio.
    Mute,
    /// Explicit user unmute: resumes listening in the active session once safe.
    Unmute,
    /// Explicit user recovery from a recoverable recognition or playback error.
    Recover,
    /// Explicit end of the current voice session.
    EndSession,
    /// Companion panel or character was hidden; immediately ends listening rights.
    CompanionHidden,
    /// Companion panel or character was shown again; never auto-starts listening.
    CompanionShown,
    /// OS or WebView revoked microphone permission.
    MicrophonePermissionRevoked,
}

/// Declarative effects returned by [`VoiceConversation::handle_event`].
///
/// The state machine never executes I/O, audio, or network work directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    StartCapture { capture_id: u64, session: SessionId },
    StopCapture { session: SessionId },
    RequestRecognition { session: SessionId, turn: TurnId },
    CancelRecognition { session: SessionId, turn: TurnId },
    RequestResponse { session: SessionId, turn: TurnId },
    CancelResponse { session: SessionId, turn: TurnId },
    StartPlayback { session: SessionId, turn: TurnId },
    StopPlayback { session: SessionId, turn: TurnId },
    DiscardPendingAudio { session: SessionId },
}

/// Pure state machine coordinating two-way Voice Companion conversations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceConversation {
    config: TurnDetectionConfig,
    state: ConversationState,
    adapter: AdapterState,
    next_session_id: u64,
    next_turn_id: u64,
    active_session: Option<SessionId>,
    active_mode: Option<ConversationMode>,
    active_turn: Option<TurnId>,
    utterance: UtterancePhase,
    capture_id: u64,
    capture_requested: bool,
    pending_stop_playback: Option<(SessionId, TurnId)>,
    mute_after_turn: bool,
}

impl Default for VoiceConversation {
    fn default() -> Self {
        Self::new(TurnDetectionConfig::default())
    }
}

impl VoiceConversation {
    /// Creates a new idle voice conversation state machine.
    pub const fn new(config: TurnDetectionConfig) -> Self {
        Self {
            config,
            state: ConversationState::Idle,
            adapter: AdapterState {
                capture_active: false,
                playback_active: false,
                playback_stop_pending: false,
            },
            next_session_id: 1,
            next_turn_id: 1,
            active_session: None,
            active_mode: None,
            active_turn: None,
            utterance: UtterancePhase::WaitingForSpeech,
            capture_id: 0,
            capture_requested: false,
            pending_stop_playback: None,
            mute_after_turn: false,
        }
    }

    pub const fn state(&self) -> ConversationState {
        self.state
    }

    pub const fn adapter_state(&self) -> AdapterState {
        self.adapter
    }

    pub const fn active_session(&self) -> Option<SessionId> {
        self.active_session
    }

    pub const fn active_mode(&self) -> Option<ConversationMode> {
        self.active_mode
    }

    pub const fn active_turn(&self) -> Option<TurnId> {
        self.active_turn
    }

    pub const fn utterance_phase(&self) -> UtterancePhase {
        self.utterance
    }

    /// Processes a single event and returns the ordered list of effects to perform.
    pub fn handle_event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::CaptureStarted { capture_id, .. }
            | Event::CaptureStopped { capture_id, .. }
            | Event::SpeechStarted { capture_id, .. }
            | Event::SpeechEnded { capture_id, .. }
            | Event::SilenceElapsed { capture_id, .. }
                if capture_id != self.capture_id =>
            {
                Vec::new()
            }
            Event::StartSession(options) => self.on_start_session(options),
            Event::CaptureStarted { session, .. } => self.on_capture_started(session),
            Event::CaptureStopped { session, .. } => self.on_capture_stopped(session),
            Event::SpeechStarted { session, at_ms, .. } => self.on_speech_started(session, at_ms),
            Event::SpeechEnded { session, at_ms, .. } => self.on_speech_ended(session, at_ms),
            Event::SilenceElapsed {
                session,
                speech_ended_at_ms,
                elapsed_ms,
                ..
            } => self.on_silence_elapsed(session, speech_ended_at_ms, elapsed_ms),
            Event::RecognitionCompleted { session, turn } => {
                self.on_recognition_completed(session, turn)
            }
            Event::RecognitionFailed { session, turn } => self.on_recognition_failed(session, turn),
            Event::ResponseReady { session, turn } => self.on_response_ready(session, turn),
            Event::PlaybackStarted { session, turn } => self.on_playback_started(session, turn),
            Event::PlaybackFinished { session, turn } => self.on_playback_finished(session, turn),
            Event::PlaybackStopped { session, turn } => self.on_playback_stopped(session, turn),
            Event::PlaybackFailed { session, turn } => self.on_playback_failed(session, turn),
            Event::Interrupt => self.on_interrupt(),
            Event::Mute => self.on_mute(),
            Event::Unmute => self.on_unmute(),
            Event::Recover => self.on_recover(),
            Event::EndSession | Event::CompanionHidden => {
                self.terminate_session(ConversationState::Idle)
            }
            Event::CompanionShown => Vec::new(),
            Event::MicrophonePermissionRevoked => {
                if self.active_session.is_none()
                    && matches!(
                        self.state,
                        ConversationState::Idle
                            | ConversationState::Error(FailureReason::MicrophonePermissionRevoked)
                    )
                {
                    Vec::new()
                } else {
                    self.terminate_session(ConversationState::Error(
                        FailureReason::MicrophonePermissionRevoked,
                    ))
                }
            }
        }
    }

    fn alloc_session_id(&mut self) -> Option<SessionId> {
        let id = self.next_session_id;
        let next = id.checked_add(1)?;
        self.next_session_id = next;
        SessionId::new(id)
    }

    fn alloc_turn_id(&mut self) -> Option<TurnId> {
        let id = self.next_turn_id;
        let next = id.checked_add(1)?;
        self.next_turn_id = next;
        TurnId::new(id)
    }

    fn is_current_session(&self, session: SessionId) -> bool {
        self.active_session == Some(session)
    }

    fn is_current_turn(&self, session: SessionId, turn: TurnId) -> bool {
        self.active_session == Some(session) && self.active_turn == Some(turn)
    }

    fn start_capture_if_safe(&mut self, session: SessionId, effects: &mut Vec<Effect>) {
        if !self.adapter.playback_stop_pending
            && !self.adapter.playback_active
            && !self.capture_requested
        {
            let Some(capture_id) = self.capture_id.checked_add(1) else {
                return;
            };
            self.capture_id = capture_id;
            self.adapter.capture_active = false;
            self.capture_requested = true;
            effects.push(Effect::StartCapture {
                session,
                capture_id,
            });
        }
    }

    fn on_start_session(&mut self, options: StartOptions) -> Vec<Effect> {
        if !options.explicit_user_consent {
            return Vec::new();
        }
        if options.mode == ConversationMode::Continuous && !options.explicit_continuous_opt_in {
            return Vec::new();
        }
        if !matches!(
            self.state,
            ConversationState::Idle | ConversationState::Error(_)
        ) {
            return Vec::new();
        }
        let Some(session) = self.alloc_session_id() else {
            return Vec::new();
        };

        self.active_session = Some(session);
        self.active_mode = Some(options.mode);
        self.active_turn = None;
        self.utterance = UtterancePhase::WaitingForSpeech;
        self.capture_requested = false;
        self.mute_after_turn = false;
        self.state = ConversationState::Listening;

        let mut effects = Vec::new();
        self.start_capture_if_safe(session, &mut effects);
        effects
    }

    fn on_capture_started(&mut self, session: SessionId) -> Vec<Effect> {
        if self.is_current_session(session)
            && self.state == ConversationState::Listening
            && self.capture_requested
        {
            self.adapter.capture_active = true;
        }
        Vec::new()
    }

    fn on_capture_stopped(&mut self, session: SessionId) -> Vec<Effect> {
        if self.is_current_session(session)
            || (self.active_session.is_none() && !self.capture_requested)
        {
            self.adapter.capture_active = false;
            self.capture_requested = false;
            self.utterance = UtterancePhase::WaitingForSpeech;
        }
        Vec::new()
    }

    fn can_accept_vad(&self, session: SessionId) -> bool {
        self.is_current_session(session)
            && self.state == ConversationState::Listening
            && self.capture_requested
            && self.adapter.capture_active
            && !self.adapter.playback_active
            && !self.adapter.playback_stop_pending
    }

    fn on_speech_started(&mut self, session: SessionId, at_ms: u64) -> Vec<Effect> {
        if !self.can_accept_vad(session) {
            return Vec::new();
        }
        if matches!(self.utterance, UtterancePhase::WaitingForSpeech)
            || matches!(self.utterance, UtterancePhase::AwaitingSilence { speech_ended_at_ms } if at_ms > speech_ended_at_ms)
        {
            self.utterance = UtterancePhase::InSpeech {
                started_at_ms: at_ms,
            };
        }
        Vec::new()
    }

    fn on_speech_ended(&mut self, session: SessionId, at_ms: u64) -> Vec<Effect> {
        if !self.can_accept_vad(session) {
            return Vec::new();
        }
        if matches!(self.utterance, UtterancePhase::InSpeech { started_at_ms } if at_ms >= started_at_ms)
        {
            self.utterance = UtterancePhase::AwaitingSilence {
                speech_ended_at_ms: at_ms,
            };
        }
        Vec::new()
    }

    fn on_silence_elapsed(
        &mut self,
        session: SessionId,
        speech_ended_at_ms: u64,
        elapsed_ms: u64,
    ) -> Vec<Effect> {
        if !self.can_accept_vad(session) {
            return Vec::new();
        }
        if self.utterance != (UtterancePhase::AwaitingSilence { speech_ended_at_ms }) {
            return Vec::new();
        }
        if elapsed_ms < self.config.silence_commit_ms {
            return Vec::new();
        }
        let Some(turn) = self.alloc_turn_id() else {
            return Vec::new();
        };

        self.utterance = UtterancePhase::WaitingForSpeech;
        self.active_turn = Some(turn);
        self.state = ConversationState::Processing(ProcessingStage::Recognizing);

        let mut effects = Vec::new();
        if self.capture_requested || self.adapter.capture_active {
            self.capture_requested = false;
            effects.push(Effect::StopCapture { session });
        }
        effects.push(Effect::RequestRecognition { session, turn });
        effects
    }

    fn on_recognition_completed(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if !self.is_current_turn(session, turn)
            || self.state != ConversationState::Processing(ProcessingStage::Recognizing)
        {
            return Vec::new();
        }
        self.state = ConversationState::Processing(ProcessingStage::AwaitingResponse);
        vec![Effect::RequestResponse { session, turn }]
    }

    fn on_recognition_failed(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if !self.is_current_turn(session, turn)
            || self.state != ConversationState::Processing(ProcessingStage::Recognizing)
        {
            return Vec::new();
        }
        self.active_turn = None;
        self.state = ConversationState::Error(FailureReason::RecognitionFailed);
        vec![Effect::DiscardPendingAudio { session }]
    }

    fn on_response_ready(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if !self.is_current_turn(session, turn)
            || self.state != ConversationState::Processing(ProcessingStage::AwaitingResponse)
        {
            return Vec::new();
        }
        self.state = ConversationState::Speaking;
        vec![Effect::StartPlayback { session, turn }]
    }

    fn on_playback_started(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if !self.is_current_turn(session, turn) || self.state != ConversationState::Speaking {
            return Vec::new();
        }
        self.adapter.playback_active = true;
        Vec::new()
    }

    fn on_playback_finished(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if !self.is_current_turn(session, turn) || self.state != ConversationState::Speaking {
            return Vec::new();
        }
        self.adapter.playback_active = false;
        self.adapter.playback_stop_pending = false;
        self.pending_stop_playback = None;
        self.active_turn = None;

        match self.active_mode {
            Some(ConversationMode::Continuous) => {
                let mut effects = Vec::new();
                self.resume_after_turn(session, &mut effects);
                effects
            }
            Some(ConversationMode::SingleTurn) | None => {
                self.active_session = None;
                self.active_mode = None;
                self.mute_after_turn = false;
                self.state = ConversationState::Idle;
                Vec::new()
            }
        }
    }

    fn on_playback_stopped(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if self.pending_stop_playback != Some((session, turn)) {
            return Vec::new();
        }
        self.pending_stop_playback = None;
        self.adapter.playback_active = false;
        self.adapter.playback_stop_pending = false;

        let mut effects = Vec::new();
        if self.state == ConversationState::Listening {
            if let Some(active_session) = self.active_session {
                self.utterance = UtterancePhase::WaitingForSpeech;
                self.start_capture_if_safe(active_session, &mut effects);
            }
        }
        effects
    }

    fn on_playback_failed(&mut self, session: SessionId, turn: TurnId) -> Vec<Effect> {
        if !self.is_current_turn(session, turn) || self.state != ConversationState::Speaking {
            return Vec::new();
        }
        self.active_turn = None;
        self.state = ConversationState::Error(FailureReason::PlaybackFailed);

        vec![self.stop_playback(session, turn)]
    }

    fn resume_after_turn(&mut self, session: SessionId, effects: &mut Vec<Effect>) {
        self.active_turn = None;
        self.utterance = UtterancePhase::WaitingForSpeech;
        if std::mem::take(&mut self.mute_after_turn) {
            self.state = ConversationState::Muted;
        } else {
            self.state = ConversationState::Listening;
            self.start_capture_if_safe(session, effects);
        }
    }

    fn on_interrupt(&mut self) -> Vec<Effect> {
        let (Some(session), Some(turn)) = (self.active_session, self.active_turn) else {
            return Vec::new();
        };
        let mut effects = match self.state {
            ConversationState::Processing(ProcessingStage::Recognizing) => vec![
                Effect::CancelRecognition { session, turn },
                Effect::DiscardPendingAudio { session },
            ],
            ConversationState::Processing(ProcessingStage::AwaitingResponse) => {
                vec![Effect::CancelResponse { session, turn }]
            }
            ConversationState::Speaking => vec![self.stop_playback(session, turn)],
            _ => return Vec::new(),
        };
        self.resume_after_turn(session, &mut effects);
        effects
    }

    fn stop_playback(&mut self, session: SessionId, turn: TurnId) -> Effect {
        self.adapter.playback_stop_pending = true;
        self.pending_stop_playback = Some((session, turn));
        Effect::StopPlayback { session, turn }
    }

    fn on_mute(&mut self) -> Vec<Effect> {
        let Some(session) = self.active_session else {
            return Vec::new();
        };
        match self.state {
            ConversationState::Listening => {
                self.state = ConversationState::Muted;
                self.utterance = UtterancePhase::WaitingForSpeech;
                self.mute_after_turn = false;
                if self.capture_requested || self.adapter.capture_active {
                    self.capture_requested = false;
                    vec![
                        Effect::StopCapture { session },
                        Effect::DiscardPendingAudio { session },
                    ]
                } else {
                    Vec::new()
                }
            }
            ConversationState::Processing(_) | ConversationState::Speaking => {
                self.mute_after_turn = true;
                Vec::new()
            }
            ConversationState::Idle | ConversationState::Muted | ConversationState::Error(_) => {
                Vec::new()
            }
        }
    }

    fn on_unmute(&mut self) -> Vec<Effect> {
        let Some(session) = self.active_session else {
            return Vec::new();
        };
        match self.state {
            ConversationState::Muted => {
                self.state = ConversationState::Listening;
                self.utterance = UtterancePhase::WaitingForSpeech;
                let mut effects = Vec::new();
                self.start_capture_if_safe(session, &mut effects);
                effects
            }
            ConversationState::Processing(_) | ConversationState::Speaking => {
                self.mute_after_turn = false;
                Vec::new()
            }
            ConversationState::Idle
            | ConversationState::Listening
            | ConversationState::Error(_) => Vec::new(),
        }
    }

    fn on_recover(&mut self) -> Vec<Effect> {
        let Some(session) = self.active_session else {
            return Vec::new();
        };
        match self.state {
            ConversationState::Error(FailureReason::PlaybackFailed)
                if self.active_mode != Some(ConversationMode::Continuous) =>
            {
                self.terminate_session(ConversationState::Idle)
            }
            ConversationState::Error(
                FailureReason::RecognitionFailed | FailureReason::PlaybackFailed,
            ) => {
                let mut effects = Vec::new();
                self.resume_after_turn(session, &mut effects);
                effects
            }
            _ => Vec::new(),
        }
    }

    fn terminate_session(&mut self, target_state: ConversationState) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(session) = self.active_session {
            match self.state {
                ConversationState::Listening => {
                    if self.capture_requested || self.adapter.capture_active {
                        effects.push(Effect::StopCapture { session });
                        effects.push(Effect::DiscardPendingAudio { session });
                    }
                }
                ConversationState::Processing(ProcessingStage::Recognizing) => {
                    if let Some(turn) = self.active_turn {
                        effects.push(Effect::CancelRecognition { session, turn });
                        effects.push(Effect::DiscardPendingAudio { session });
                    }
                }
                ConversationState::Processing(ProcessingStage::AwaitingResponse) => {
                    if let Some(turn) = self.active_turn {
                        effects.push(Effect::CancelResponse { session, turn });
                    }
                }
                ConversationState::Speaking => {
                    if let Some(turn) = self.active_turn {
                        effects.push(self.stop_playback(session, turn));
                    }
                }
                ConversationState::Idle
                | ConversationState::Muted
                | ConversationState::Error(_) => {}
            }
        }

        self.active_session = None;
        self.active_mode = None;
        self.active_turn = None;
        self.capture_requested = false;
        self.utterance = UtterancePhase::WaitingForSpeech;
        self.mute_after_turn = false;
        self.state = target_state;
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start_continuous(vc: &mut VoiceConversation) -> SessionId {
        let effects = vc.handle_event(Event::StartSession(StartOptions::continuous()));
        let session = vc.active_session().expect("session should be active");
        assert_eq!(
            effects,
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(
            vc.handle_event(Event::CaptureStarted {
                capture_id: vc.capture_id,
                session
            }),
            vec![]
        );
        assert!(vc.adapter_state().capture_active);
        session
    }

    fn start_single_turn(vc: &mut VoiceConversation) -> SessionId {
        let effects = vc.handle_event(Event::StartSession(StartOptions::single_turn()));
        let session = vc.active_session().expect("session should be active");
        assert_eq!(
            effects,
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(
            vc.handle_event(Event::CaptureStarted {
                capture_id: vc.capture_id,
                session
            }),
            vec![]
        );
        session
    }

    fn speak_utterance(
        vc: &mut VoiceConversation,
        session: SessionId,
        start_ms: u64,
        end_ms: u64,
        silence_ms: u64,
    ) -> TurnId {
        assert_eq!(
            vc.handle_event(Event::SpeechStarted {
                capture_id: vc.capture_id,
                session,
                at_ms: start_ms
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: end_ms
            }),
            vec![]
        );
        let effects = vc.handle_event(Event::SilenceElapsed {
            capture_id: vc.capture_id,
            session,
            speech_ended_at_ms: end_ms,
            elapsed_ms: silence_ms,
        });
        let turn = vc.active_turn().expect("turn should be active");
        assert_eq!(
            effects,
            vec![
                Effect::StopCapture { session },
                Effect::RequestRecognition { session, turn },
            ]
        );
        assert_eq!(
            vc.state(),
            ConversationState::Processing(ProcessingStage::Recognizing)
        );
        assert_eq!(
            vc.handle_event(Event::CaptureStopped {
                capture_id: vc.capture_id,
                session
            }),
            vec![]
        );
        assert!(!vc.adapter_state().capture_active);
        turn
    }

    fn advance_to_speaking(vc: &mut VoiceConversation, session: SessionId, turn: TurnId) {
        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted { session, turn }),
            vec![Effect::RequestResponse { session, turn }]
        );
        assert_eq!(
            vc.state(),
            ConversationState::Processing(ProcessingStage::AwaitingResponse)
        );
        assert_eq!(
            vc.handle_event(Event::ResponseReady { session, turn }),
            vec![Effect::StartPlayback { session, turn }]
        );
        assert_eq!(vc.state(), ConversationState::Speaking);
        assert_eq!(
            vc.handle_event(Event::PlaybackStarted { session, turn }),
            vec![]
        );
        assert!(vc.adapter_state().playback_active);
    }

    // 1. App startup does not auto-listen.
    #[test]
    fn startup_is_idle_and_never_auto_listens() {
        let vc = VoiceConversation::default();
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
        assert_eq!(vc.active_mode(), None);
        assert_eq!(vc.active_turn(), None);
        assert_eq!(vc.adapter_state(), AdapterState::default());
    }

    // 2. StartSession requires explicit user choice (and explicit continuous opt-in).
    #[test]
    fn start_session_requires_explicit_consent_and_continuous_opt_in() {
        let mut vc = VoiceConversation::default();

        // Missing explicit user consent -> rejected.
        let effects = vc.handle_event(Event::StartSession(StartOptions {
            explicit_user_consent: false,
            mode: ConversationMode::SingleTurn,
            explicit_continuous_opt_in: false,
        }));
        assert!(effects.is_empty());
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);

        // Continuous requested without explicit per-session opt-in -> rejected.
        let effects = vc.handle_event(Event::StartSession(StartOptions {
            explicit_user_consent: true,
            mode: ConversationMode::Continuous,
            explicit_continuous_opt_in: false,
        }));
        assert!(effects.is_empty());
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);

        // Explicit single-turn consent -> starts listening.
        let session = start_single_turn(&mut vc);
        assert_eq!(vc.active_mode(), Some(ConversationMode::SingleTurn));
        assert_eq!(session.get(), 1);
    }

    // 3. Two utterances separated by silence produce exactly two turns.
    #[test]
    fn two_utterances_separated_by_silence_create_exactly_two_turns() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);

        let turn1 = speak_utterance(&mut vc, session, 100, 800, 500);
        advance_to_speaking(&mut vc, session, turn1);

        let resume = vc.handle_event(Event::PlaybackFinished {
            session,
            turn: turn1,
        });
        assert_eq!(
            resume,
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(vc.active_turn(), None);
        assert!(!vc.adapter_state().playback_active);
        assert_eq!(
            vc.handle_event(Event::CaptureStarted {
                capture_id: vc.capture_id,
                session
            }),
            vec![]
        );

        let turn2 = speak_utterance(&mut vc, session, 3000, 3900, 500);
        assert_ne!(turn1, turn2);
        assert!(turn2 > turn1);

        // Duplicate silence after turn commit does not create a third turn.
        assert_eq!(
            vc.handle_event(Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 3900,
                elapsed_ms: 900
            }),
            vec![]
        );
        assert_eq!(vc.active_turn(), Some(turn2));
    }

    // 4. Interrupt during Processing (both Recognizing and AwaitingResponse).
    #[test]
    fn interrupt_during_processing_cancels_work_and_resumes_listening() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);

        // Interrupt while recognizing.
        let turn1 = speak_utterance(&mut vc, session, 100, 500, 500);
        let effects = vc.handle_event(Event::Interrupt);
        assert_eq!(
            effects,
            vec![
                Effect::CancelRecognition {
                    session,
                    turn: turn1
                },
                Effect::DiscardPendingAudio { session },
                Effect::StartCapture {
                    capture_id: vc.capture_id,
                    session
                },
            ]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(vc.active_turn(), None);
        assert_eq!(
            vc.handle_event(Event::CaptureStarted {
                capture_id: vc.capture_id,
                session
            }),
            vec![]
        );

        // Interrupt while awaiting response.
        let turn2 = speak_utterance(&mut vc, session, 1200, 1800, 500);
        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted {
                session,
                turn: turn2
            }),
            vec![Effect::RequestResponse {
                session,
                turn: turn2
            }]
        );
        let effects = vc.handle_event(Event::Interrupt);
        assert_eq!(
            effects,
            vec![
                Effect::CancelResponse {
                    session,
                    turn: turn2
                },
                Effect::StartCapture {
                    capture_id: vc.capture_id,
                    session
                },
            ]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(vc.active_turn(), None);
    }

    // 5. Interrupt during Speaking stops playback and waits for PlaybackStopped before listening.
    #[test]
    fn interrupt_during_speaking_waits_for_playback_stopped_before_capture() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn1 = speak_utterance(&mut vc, session, 100, 600, 500);
        advance_to_speaking(&mut vc, session, turn1);

        let effects = vc.handle_event(Event::Interrupt);
        assert_eq!(
            effects,
            vec![Effect::StopPlayback {
                session,
                turn: turn1
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(vc.active_turn(), None);
        assert!(vc.adapter_state().playback_stop_pending);
        assert!(!vc.adapter_state().capture_active);

        // Old reply cannot resume or trigger capture via PlaybackFinished.
        assert_eq!(
            vc.handle_event(Event::PlaybackStarted {
                session,
                turn: turn1
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::PlaybackFinished {
                session,
                turn: turn1
            }),
            vec![]
        );

        // Capture starts only once adapter confirms playback has safely stopped.
        let effects = vc.handle_event(Event::PlaybackStopped {
            session,
            turn: turn1,
        });
        assert_eq!(
            effects,
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert!(!vc.adapter_state().playback_active);
        assert!(!vc.adapter_state().playback_stop_pending);
    }

    // 6. Mute during Listening stops capture, discards pending audio, and ignores speech until Unmute.
    #[test]
    fn mute_during_listening_stops_capture_and_discards_audio() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        assert_eq!(
            vc.handle_event(Event::SpeechStarted {
                capture_id: vc.capture_id,
                session,
                at_ms: 100
            }),
            vec![]
        );

        let effects = vc.handle_event(Event::Mute);
        assert_eq!(
            effects,
            vec![
                Effect::StopCapture { session },
                Effect::DiscardPendingAudio { session },
            ]
        );
        assert_eq!(vc.state(), ConversationState::Muted);

        // Speech/silence while muted are ignored.
        assert_eq!(
            vc.handle_event(Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: 500
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 500,
                elapsed_ms: 600
            }),
            vec![]
        );
        assert_eq!(vc.active_turn(), None);

        // Explicit unmute resumes listening.
        let effects = vc.handle_event(Event::Unmute);
        assert_eq!(
            effects,
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
    }

    // 7. EndSession during Processing cancels recognition/response and returns to Idle.
    #[test]
    fn end_session_during_processing_stops_all_session_work() {
        // Case A: Recognizing
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        let t1 = speak_utterance(&mut vc, s1, 100, 600, 500);
        let effects = vc.handle_event(Event::EndSession);
        assert_eq!(
            effects,
            vec![
                Effect::CancelRecognition {
                    session: s1,
                    turn: t1
                },
                Effect::DiscardPendingAudio { session: s1 },
            ]
        );
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
        assert_eq!(vc.active_turn(), None);

        // Case B: AwaitingResponse
        let s2 = start_continuous(&mut vc);
        let t2 = speak_utterance(&mut vc, s2, 100, 600, 500);
        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted {
                session: s2,
                turn: t2
            }),
            vec![Effect::RequestResponse {
                session: s2,
                turn: t2
            }]
        );
        let effects = vc.handle_event(Event::EndSession);
        assert_eq!(
            effects,
            vec![Effect::CancelResponse {
                session: s2,
                turn: t2
            }]
        );
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
    }

    // 8. EndSession during Speaking stops playback and stays Idle when PlaybackStopped arrives.
    #[test]
    fn end_session_during_speaking_stops_playback_and_never_restarts_capture() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 700, 500);
        advance_to_speaking(&mut vc, session, turn);

        let effects = vc.handle_event(Event::EndSession);
        assert_eq!(effects, vec![Effect::StopPlayback { session, turn }]);
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
        assert!(vc.adapter_state().playback_stop_pending);

        // Late PlaybackStopped clears hardware pending flag without restarting capture.
        assert_eq!(
            vc.handle_event(Event::PlaybackStopped { session, turn }),
            vec![]
        );
        assert!(!vc.adapter_state().playback_active);
        assert!(!vc.adapter_state().playback_stop_pending);
        assert_eq!(vc.state(), ConversationState::Idle);
    }

    // 9. Revoking microphone permission during Listening stops capture and requires explicit restart.
    #[test]
    fn microphone_permission_revoked_during_listening_stops_capture() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);

        let effects = vc.handle_event(Event::MicrophonePermissionRevoked);
        assert_eq!(
            effects,
            vec![
                Effect::StopCapture { session },
                Effect::DiscardPendingAudio { session },
            ]
        );
        assert_eq!(
            vc.state(),
            ConversationState::Error(FailureReason::MicrophonePermissionRevoked)
        );
        assert_eq!(vc.active_session(), None);
        assert_eq!(vc.active_mode(), None);

        // Recover/Unmute cannot re-open the mic without a new explicit StartSession.
        assert_eq!(vc.handle_event(Event::Recover), vec![]);
        assert_eq!(vc.handle_event(Event::Unmute), vec![]);
    }

    // 10 & 11. Hiding Companion stops recording; reopening Companion never auto-listens.
    #[test]
    fn companion_hidden_ends_listening_and_reopening_stays_idle() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);

        let effects = vc.handle_event(Event::CompanionHidden);
        assert_eq!(
            effects,
            vec![
                Effect::StopCapture { session },
                Effect::DiscardPendingAudio { session },
            ]
        );
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
        assert_eq!(vc.active_mode(), None);

        // Reopening Companion does not automatically turn on the microphone.
        let effects = vc.handle_event(Event::CompanionShown);
        assert!(effects.is_empty());
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
    }

    // 12. Stale transcript arriving after cancellation is ignored.
    #[test]
    fn stale_transcript_after_cancellation_is_rejected() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);
        let _ = vc.handle_event(Event::EndSession);

        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted { session, turn }),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Idle);
    }

    // 13. Stale response arriving after Interrupt is ignored and never starts playback.
    #[test]
    fn stale_response_after_interrupt_is_rejected() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);
        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted { session, turn }),
            vec![Effect::RequestResponse { session, turn }]
        );
        let _ = vc.handle_event(Event::Interrupt);

        assert_eq!(
            vc.handle_event(Event::ResponseReady { session, turn }),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
    }

    // 14. Stale PlaybackFinished from an old session arriving during a new session is ignored.
    #[test]
    fn stale_playback_finished_in_new_session_is_rejected() {
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        let t1 = speak_utterance(&mut vc, s1, 100, 500, 500);
        advance_to_speaking(&mut vc, s1, t1);
        let _ = vc.handle_event(Event::EndSession);
        let _ = vc.handle_event(Event::PlaybackStopped {
            session: s1,
            turn: t1,
        });

        let s2 = start_continuous(&mut vc);
        let t2 = speak_utterance(&mut vc, s2, 1000, 1500, 500);
        assert_eq!(
            vc.handle_event(Event::PlaybackFinished {
                session: s1,
                turn: t1
            }),
            vec![]
        );
        assert_eq!(vc.active_session(), Some(s2));
        assert_eq!(vc.active_turn(), Some(t2));
        assert_eq!(
            vc.state(),
            ConversationState::Processing(ProcessingStage::Recognizing)
        );
    }

    // 15. Duplicate callbacks produce no duplicate effects.
    #[test]
    fn duplicate_callbacks_are_ignored() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);

        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted { session, turn }),
            vec![Effect::RequestResponse { session, turn }]
        );
        // Duplicate RecognitionCompleted.
        assert_eq!(
            vc.handle_event(Event::RecognitionCompleted { session, turn }),
            vec![]
        );

        assert_eq!(
            vc.handle_event(Event::ResponseReady { session, turn }),
            vec![Effect::StartPlayback { session, turn }]
        );
        // Duplicate ResponseReady.
        assert_eq!(
            vc.handle_event(Event::ResponseReady { session, turn }),
            vec![]
        );

        assert_eq!(
            vc.handle_event(Event::PlaybackStarted { session, turn }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::PlaybackStarted { session, turn }),
            vec![]
        );

        assert_eq!(
            vc.handle_event(Event::PlaybackFinished { session, turn }),
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        // Duplicate PlaybackFinished.
        assert_eq!(
            vc.handle_event(Event::PlaybackFinished { session, turn }),
            vec![]
        );
    }

    // 16. Out-of-order events are safely ignored.
    #[test]
    fn out_of_order_events_are_ignored() {
        let mut vc = VoiceConversation::default();
        let fake_session = SessionId::new(1).unwrap();
        let fake_turn = TurnId::new(1).unwrap();

        // Events while Idle.
        for ev in [
            Event::SpeechStarted {
                capture_id: vc.capture_id,
                session: fake_session,
                at_ms: 10,
            },
            Event::SpeechEnded {
                capture_id: vc.capture_id,
                session: fake_session,
                at_ms: 20,
            },
            Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session: fake_session,
                speech_ended_at_ms: 20,
                elapsed_ms: 1000,
            },
            Event::RecognitionCompleted {
                session: fake_session,
                turn: fake_turn,
            },
            Event::ResponseReady {
                session: fake_session,
                turn: fake_turn,
            },
            Event::PlaybackFinished {
                session: fake_session,
                turn: fake_turn,
            },
            Event::Unmute,
            Event::Interrupt,
        ] {
            assert_eq!(vc.handle_event(ev), vec![]);
            assert_eq!(vc.state(), ConversationState::Idle);
        }

        // SpeechEnded and SilenceElapsed before SpeechStarted create no turn.
        let session = start_continuous(&mut vc);
        assert_eq!(
            vc.handle_event(Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: 200
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 200,
                elapsed_ms: 1000
            }),
            vec![]
        );
        assert_eq!(vc.active_turn(), None);
        assert_eq!(vc.state(), ConversationState::Listening);

        // ResponseReady before RecognitionCompleted is ignored.
        let turn = speak_utterance(&mut vc, session, 300, 700, 500);
        assert_eq!(
            vc.handle_event(Event::ResponseReady { session, turn }),
            vec![]
        );
        assert_eq!(
            vc.state(),
            ConversationState::Processing(ProcessingStage::Recognizing)
        );
    }

    // 17 & 24. Recognition failure transitions to Error with no automatic fallback, then recovers explicitly.
    #[test]
    fn recognition_failure_has_no_auto_fallback_and_recovers_explicitly() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);

        let effects = vc.handle_event(Event::RecognitionFailed { session, turn });
        assert_eq!(effects, vec![Effect::DiscardPendingAudio { session }]);
        assert_eq!(
            vc.state(),
            ConversationState::Error(FailureReason::RecognitionFailed)
        );
        assert_eq!(vc.active_turn(), None);

        // Explicit recovery resumes listening without creating a ghost turn or switching providers.
        let effects = vc.handle_event(Event::Recover);
        assert_eq!(
            effects,
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
    }

    // 18 & 24. Playback failure transitions to Error with no automatic fallback, then recovers explicitly.
    #[test]
    fn playback_failure_has_no_auto_fallback_and_recovers_explicitly() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);
        advance_to_speaking(&mut vc, session, turn);

        let effects = vc.handle_event(Event::PlaybackFailed { session, turn });
        assert_eq!(effects, vec![Effect::StopPlayback { session, turn }]);
        assert_eq!(
            vc.state(),
            ConversationState::Error(FailureReason::PlaybackFailed)
        );
        assert_eq!(vc.active_turn(), None);
        assert!(vc.adapter_state().playback_stop_pending);

        // Explicit recovery waits for PlaybackStopped before opening the mic.
        assert_eq!(vc.handle_event(Event::Recover), vec![]);
        assert_eq!(vc.state(), ConversationState::Listening);
        assert_eq!(
            vc.handle_event(Event::PlaybackStopped { session, turn }),
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
    }

    // 19. Companion playback output never creates a new user turn (passive VAD != explicit Interrupt).
    #[test]
    fn companion_playback_does_not_create_user_turn() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);
        advance_to_speaking(&mut vc, session, turn);

        // Passive VAD events while Companion is speaking are completely ignored.
        assert_eq!(
            vc.handle_event(Event::SpeechStarted {
                capture_id: vc.capture_id,
                session,
                at_ms: 1000
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: 1500
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 1500,
                elapsed_ms: 600
            }),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Speaking);
        assert_eq!(vc.active_turn(), Some(turn));
    }

    // 20. Continuous mode does not persist into a new session.
    #[test]
    fn continuous_mode_is_not_inherited_by_next_session() {
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        assert_eq!(vc.active_mode(), Some(ConversationMode::Continuous));
        let _ = vc.handle_event(Event::EndSession);
        assert_eq!(vc.active_mode(), None);

        // Starting next session without continuous opt-in cannot inherit continuous mode.
        assert_eq!(
            vc.handle_event(Event::StartSession(StartOptions {
                explicit_user_consent: true,
                mode: ConversationMode::Continuous,
                explicit_continuous_opt_in: false,
            })),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Idle);

        // Explicit single-turn session ends automatically after one turn finishes playback.
        let s2 = start_single_turn(&mut vc);
        assert_ne!(s1, s2);
        assert_eq!(vc.active_mode(), Some(ConversationMode::SingleTurn));
        let t2 = speak_utterance(&mut vc, s2, 100, 500, 500);
        advance_to_speaking(&mut vc, s2, t2);
        assert_eq!(
            vc.handle_event(Event::PlaybackFinished {
                session: s2,
                turn: t2
            }),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(vc.active_session(), None);
    }

    // 21. Repeated stop events are idempotent and produce no redundant side effects.
    #[test]
    fn repeated_stop_events_are_idempotent() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 500, 500);
        advance_to_speaking(&mut vc, session, turn);

        // Repeated Interrupt while waiting for PlaybackStopped.
        assert_eq!(
            vc.handle_event(Event::Interrupt),
            vec![Effect::StopPlayback { session, turn }]
        );
        assert_eq!(vc.handle_event(Event::Interrupt), vec![]);

        // Repeated EndSession.
        assert_eq!(vc.handle_event(Event::EndSession), vec![]);
        assert_eq!(vc.handle_event(Event::EndSession), vec![]);
        assert_eq!(vc.handle_event(Event::CompanionHidden), vec![]);

        // Repeated Mute while Listening.
        let _ = vc.handle_event(Event::PlaybackStopped { session, turn });
        let s2 = start_continuous(&mut vc);
        assert_eq!(
            vc.handle_event(Event::Mute),
            vec![
                Effect::StopCapture { session: s2 },
                Effect::DiscardPendingAudio { session: s2 },
            ]
        );
        assert_eq!(vc.handle_event(Event::Mute), vec![]);
    }

    // 22. New session is completely isolated from work of the previous session.
    #[test]
    fn new_session_is_isolated_from_previous_session_work() {
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        let t1 = speak_utterance(&mut vc, s1, 100, 600, 500);
        let _ = vc.handle_event(Event::EndSession);

        let s2 = start_continuous(&mut vc);
        assert!(s2 > s1);

        // Late events from s1/t1 cannot affect s2.
        for stale in [
            Event::CaptureStarted {
                capture_id: vc.capture_id,
                session: s1,
            },
            Event::CaptureStopped {
                capture_id: vc.capture_id,
                session: s1,
            },
            Event::SpeechStarted {
                capture_id: vc.capture_id,
                session: s1,
                at_ms: 900,
            },
            Event::SpeechEnded {
                capture_id: vc.capture_id,
                session: s1,
                at_ms: 1100,
            },
            Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session: s1,
                speech_ended_at_ms: 1100,
                elapsed_ms: 700,
            },
            Event::RecognitionCompleted {
                session: s1,
                turn: t1,
            },
            Event::RecognitionFailed {
                session: s1,
                turn: t1,
            },
            Event::ResponseReady {
                session: s1,
                turn: t1,
            },
            Event::PlaybackStarted {
                session: s1,
                turn: t1,
            },
            Event::PlaybackFinished {
                session: s1,
                turn: t1,
            },
            Event::PlaybackFailed {
                session: s1,
                turn: t1,
            },
        ] {
            assert_eq!(vc.handle_event(stale), vec![]);
            assert_eq!(vc.active_session(), Some(s2));
            assert_eq!(vc.state(), ConversationState::Listening);
            assert!(vc.adapter_state().capture_active);
        }
    }

    // 23. State machine emits only local ID-scoped effects (no cloud requests or secrets).
    #[test]
    fn effects_contain_only_local_session_and_turn_identifiers() {
        let mut vc = VoiceConversation::default();
        let session = start_single_turn(&mut vc);
        let turn = speak_utterance(&mut vc, session, 50, 450, 500);
        let effects = vc.handle_event(Event::RecognitionCompleted { session, turn });
        assert_eq!(effects, vec![Effect::RequestResponse { session, turn }]);
    }

    // 25. Starting a new session while old playback stop is still pending defers StartCapture until PlaybackStopped.
    #[test]
    fn new_session_waits_for_previous_session_playback_stopped_before_capture() {
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        let t1 = speak_utterance(&mut vc, s1, 100, 500, 500);
        advance_to_speaking(&mut vc, s1, t1);
        assert_eq!(
            vc.handle_event(Event::EndSession),
            vec![Effect::StopPlayback {
                session: s1,
                turn: t1
            }]
        );

        // User starts session 2 before adapter confirms s1's playback stopped.
        let effects = vc.handle_event(Event::StartSession(StartOptions::continuous()));
        let s2 = vc.active_session().unwrap();
        assert_ne!(s1, s2);
        assert_eq!(effects, vec![]);
        assert_eq!(vc.state(), ConversationState::Listening);
        assert!(vc.adapter_state().playback_stop_pending);

        // Once s1's playback stop is confirmed, s2 can safely open the microphone.
        assert_eq!(
            vc.handle_event(Event::PlaybackStopped {
                session: s1,
                turn: t1
            }),
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session: s2
            }]
        );
    }

    // 26. Short silence below threshold does not commit a turn; resuming speech cancels pending silence.
    #[test]
    fn short_silence_and_resumed_speech_stay_in_single_turn() {
        let mut vc = VoiceConversation::new(TurnDetectionConfig {
            silence_commit_ms: 600,
        });
        let session = start_continuous(&mut vc);

        assert_eq!(
            vc.handle_event(Event::SpeechStarted {
                capture_id: vc.capture_id,
                session,
                at_ms: 100
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: 500
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 500,
                elapsed_ms: 300
            }),
            vec![]
        );
        assert_eq!(vc.active_turn(), None);

        // User resumes speaking before 600 ms threshold.
        assert_eq!(
            vc.handle_event(Event::SpeechStarted {
                capture_id: vc.capture_id,
                session,
                at_ms: 850
            }),
            vec![]
        );
        assert_eq!(
            vc.handle_event(Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 500,
                elapsed_ms: 700
            }),
            vec![]
        );
        assert_eq!(vc.active_turn(), None);

        // Now user finishes speaking and silence reaches threshold -> commits one turn.
        assert_eq!(
            vc.handle_event(Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: 1200
            }),
            vec![]
        );
        // A delayed timer from the first pause cannot commit the second pause.
        assert!(vc
            .handle_event(Event::SilenceElapsed {
                session,
                capture_id: vc.capture_id,
                speech_ended_at_ms: 500,
                elapsed_ms: 800,
            })
            .is_empty());
        let effects = vc.handle_event(Event::SilenceElapsed {
            capture_id: vc.capture_id,
            session,
            speech_ended_at_ms: 1200,
            elapsed_ms: 600,
        });
        let turn = vc.active_turn().expect("turn should commit");
        assert_eq!(
            effects,
            vec![
                Effect::StopCapture { session },
                Effect::RequestRecognition { session, turn },
            ]
        );
    }

    // 27. Mute during Speaking keeps microphone muted when playback finishes.
    #[test]
    fn mute_during_speaking_transitions_to_muted_after_playback_finishes() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 600, 500);
        advance_to_speaking(&mut vc, session, turn);

        assert_eq!(vc.handle_event(Event::Mute), vec![]);
        assert_eq!(
            vc.handle_event(Event::PlaybackFinished { session, turn }),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Muted);
        assert_eq!(
            vc.handle_event(Event::Unmute),
            vec![Effect::StartCapture {
                capture_id: vc.capture_id,
                session
            }]
        );
        assert_eq!(vc.state(), ConversationState::Listening);
    }

    // 28. CompanionHidden while waiting for PlaybackStopped prevents capture on late PlaybackStopped.
    #[test]
    fn companion_hidden_while_waiting_for_playback_stop_never_reopens_mic() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let turn = speak_utterance(&mut vc, session, 100, 500, 500);
        advance_to_speaking(&mut vc, session, turn);

        assert_eq!(
            vc.handle_event(Event::Interrupt),
            vec![Effect::StopPlayback { session, turn }]
        );
        assert_eq!(vc.handle_event(Event::CompanionHidden), vec![]);
        assert_eq!(vc.state(), ConversationState::Idle);
        assert_eq!(
            vc.handle_event(Event::PlaybackStopped { session, turn }),
            vec![]
        );
        assert_eq!(vc.state(), ConversationState::Idle);
    }

    // 29. StartSession while a session is already active is rejected without disrupting it.
    #[test]
    fn start_session_while_active_is_rejected_without_disruption() {
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        assert_eq!(
            vc.handle_event(Event::StartSession(StartOptions::single_turn())),
            vec![]
        );
        assert_eq!(vc.active_session(), Some(s1));
        assert_eq!(vc.active_mode(), Some(ConversationMode::Continuous));
        assert_eq!(vc.state(), ConversationState::Listening);
    }

    // 30. Explicit StartSession after MicrophonePermissionRevoked starts a fresh session.
    #[test]
    fn explicit_start_session_starts_fresh_session_after_permission_revoked() {
        let mut vc = VoiceConversation::default();
        let s1 = start_continuous(&mut vc);
        let _ = vc.handle_event(Event::MicrophonePermissionRevoked);
        assert_eq!(
            vc.state(),
            ConversationState::Error(FailureReason::MicrophonePermissionRevoked)
        );
        assert_eq!(vc.handle_event(Event::MicrophonePermissionRevoked), vec![]);

        let s2 = start_single_turn(&mut vc);
        assert!(s2 > s1);
        assert_eq!(vc.active_mode(), Some(ConversationMode::SingleTurn));
    }

    // 31. SessionId and TurnId are strictly monotonic and never reused across sessions.
    #[test]
    fn session_and_turn_ids_never_repeat_across_sessions() {
        let mut vc = VoiceConversation::default();

        let s1 = start_single_turn(&mut vc);
        let t1 = speak_utterance(&mut vc, s1, 10, 200, 500);
        advance_to_speaking(&mut vc, s1, t1);
        let _ = vc.handle_event(Event::PlaybackFinished {
            session: s1,
            turn: t1,
        });

        let s2 = start_single_turn(&mut vc);
        let t2 = speak_utterance(&mut vc, s2, 10, 200, 500);
        assert_eq!(s1.get(), 1);
        assert_eq!(s2.get(), 2);
        assert_eq!(t1.get(), 1);
        assert_eq!(t2.get(), 2);
    }

    #[test]
    fn mute_survives_interrupt_and_recovery() {
        for speaking in [false, true] {
            for failed in [false, true] {
                let mut vc = VoiceConversation::default();
                let session = start_continuous(&mut vc);
                let turn = speak_utterance(&mut vc, session, 10, 100, 500);
                if speaking {
                    advance_to_speaking(&mut vc, session, turn);
                }
                vc.handle_event(Event::Mute);
                if failed {
                    vc.handle_event(if speaking {
                        Event::PlaybackFailed { session, turn }
                    } else {
                        Event::RecognitionFailed { session, turn }
                    });
                }
                let effects = vc.handle_event(if failed {
                    Event::Recover
                } else {
                    Event::Interrupt
                });
                assert!(!effects
                    .iter()
                    .any(|e| matches!(e, Effect::StartCapture { .. })));
                assert!(vc
                    .handle_event(Event::PlaybackStopped { session, turn })
                    .is_empty());
                assert_eq!(vc.state(), ConversationState::Muted);
                assert_eq!(
                    vc.handle_event(Event::Unmute),
                    vec![Effect::StartCapture {
                        capture_id: vc.capture_id,
                        session
                    }]
                );
            }
        }
    }

    #[test]
    fn stale_capture_after_unmute_is_ignored() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let late = [
            Event::CaptureStopped {
                capture_id: vc.capture_id,
                session,
            },
            Event::SpeechStarted {
                capture_id: vc.capture_id,
                session,
                at_ms: 10,
            },
            Event::SpeechEnded {
                capture_id: vc.capture_id,
                session,
                at_ms: 20,
            },
            Event::SilenceElapsed {
                capture_id: vc.capture_id,
                session,
                speech_ended_at_ms: 20,
                elapsed_ms: 500,
            },
        ];
        vc.handle_event(Event::Mute);
        vc.handle_event(Event::Unmute);
        vc.handle_event(Event::CaptureStarted {
            capture_id: vc.capture_id,
            session,
        });
        for event in late {
            assert!(vc.handle_event(event).is_empty());
            assert!(vc.adapter_state().capture_active);
            assert_eq!(vc.utterance_phase(), UtterancePhase::WaitingForSpeech);
        }
    }

    #[test]
    fn out_of_order_speech_end_cannot_commit_a_turn() {
        let mut vc = VoiceConversation::default();
        let session = start_continuous(&mut vc);
        let capture_id = vc.capture_id;
        vc.handle_event(Event::SpeechStarted {
            session,
            capture_id,
            at_ms: 100,
        });
        vc.handle_event(Event::SpeechEnded {
            session,
            capture_id,
            at_ms: 50,
        });
        assert_eq!(
            vc.utterance_phase(),
            UtterancePhase::InSpeech { started_at_ms: 100 }
        );
    }
}
