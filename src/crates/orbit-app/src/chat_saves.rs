//! Native Chat persistence eligibility. A clear or opt-out invalidates the whole
//! current session because later sends can contain earlier turns.
use orbit_core::{
    chat::ChatMessage, chat_history::SavedOrigin, chat_route::ConversationState, settings::Settings,
};

#[derive(Default)]
pub(crate) struct ChatSaves {
    pub id: Option<String>,
    pub temporary: bool,
    pub eligible: bool,
    pub completed: Vec<orbit_core::chat_history::SavedMessage>,
    pub pending: Option<PendingChatSave>,
}

pub(crate) struct PendingChatSave {
    pub turn_id: u64,
    pub id: Option<String>,
    transfer: bool,
    pub origin: SavedOrigin,
}

impl ChatSaves {
    pub fn fresh(temporary: bool) -> Self {
        Self {
            temporary,
            eligible: !temporary,
            ..Default::default()
        }
    }

    pub fn begin(&mut self, id: u64, cfg: &Settings, state: &ConversationState, transfer: bool) {
        self.settings_changed(cfg.chat_history);
        self.pending = None;
        if self.temporary || !self.eligible {
            return;
        }
        self.pending = state.resolve(cfg).ok().map(|route| PendingChatSave {
            turn_id: id,
            // A one-shot transfer never reassigns the source conversation.
            id: if transfer { None } else { self.id.clone() },
            transfer,
            origin: SavedOrigin::from_route(&route),
        });
    }

    pub fn complete(
        &mut self,
        id: u64,
        question: ChatMessage,
        reply: &str,
    ) -> Option<(PendingChatSave, Vec<orbit_core::chat_history::SavedMessage>)> {
        if self.pending.as_ref()?.turn_id != id {
            return None;
        }
        let pending = self.pending.take()?;
        if pending.transfer {
            self.completed.clear();
        }
        if self.temporary || !self.eligible || reply.trim().is_empty() {
            return None;
        }
        let answer = ChatMessage {
            role: orbit_core::chat::Role::Assistant,
            content: reply.to_owned(),
            attachments: None,
        };
        let messages =
            orbit_core::chat_history::append_completed_pair(&self.completed, [question, answer])?;
        self.completed.clone_from(&messages);
        Some((pending, messages))
    }

    pub fn settings_changed(&mut self, enabled: bool) {
        if !enabled {
            self.invalidate();
        }
    }

    pub fn invalidate(&mut self) {
        self.id = None;
        self.pending = None;
        self.completed.clear();
        self.eligible = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbit_core::chat::Role;
    fn active() -> ChatSaves {
        ChatSaves {
            id: Some("original".into()),
            eligible: true,
            ..Default::default()
        }
    }
    fn begin(s: &mut ChatSaves, transfer: bool) {
        let cfg = Settings {
            chat_history: true,
            ..Default::default()
        };
        s.begin(42, &cfg, &ConversationState::new(), transfer);
    }
    #[test]
    fn a_later_completion_cannot_persist_an_interrupted_pair() {
        let mut s = ChatSaves::fresh(false);
        begin(&mut s, false);
        s.pending = None; // stop after a partial reply, still visible on the page
        begin(&mut s, false);
        let question = ChatMessage {
            role: Role::User,
            content: "completed".into(),
            attachments: None,
        };
        let (_, saved) = s.complete(42, question.clone(), "reply").unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].content, "completed");
        begin(&mut s, false);
        let (_, saved) = s.complete(42, question, "next").unwrap();
        assert_eq!(saved.len(), 4);
        assert_eq!(saved[1].content, "reply");
    }

    #[test]
    fn settings_clear_invalidates_inflight_and_later_saves() {
        let mut s = active();
        begin(&mut s, false);
        assert!(s.pending.is_some());
        s.invalidate();
        assert!(s.pending.is_none() && s.id.is_none());
        begin(&mut s, false);
        assert!(s.pending.is_none());
    }
    #[test]
    fn off_then_on_cannot_retroactively_save() {
        let mut s = active();
        begin(&mut s, false);
        s.settings_changed(false);
        s.settings_changed(true);
        assert!(s.pending.is_none());
        begin(&mut s, false);
        assert!(s.pending.is_none());
    }
    #[test]
    fn transfer_does_not_stage_unreviewed_history() {
        let mut s = active();
        begin(&mut s, true);
        assert!(s.pending.unwrap().transfer);
    }
    #[test]
    fn only_the_final_question_and_reply_resume_on_the_new_route() {
        let mut s = active();
        let old = orbit_core::chat::parse_history(&serde_json::json!([
            {"role":"user","content":"old"},{"role":"assistant","content":"old reply"}
        ]))
        .unwrap();
        s.completed = orbit_core::chat_history::sanitize_messages(&old).unwrap();
        begin(&mut s, true);
        let question = ChatMessage {
            role: Role::User,
            content: "reviewed".into(),
            attachments: None,
        };
        assert!(s.complete(41, question.clone(), "stale").is_none());
        let (save, messages) = s.complete(42, question.clone(), "reply").unwrap();
        assert!(save.id.is_none());
        let resumed = orbit_core::chat_history::to_chat_messages(&messages);
        assert_eq!(resumed.len(), 2);
        assert_eq!(resumed[0], question);
        assert_eq!(resumed[1].content, "reply");
        assert!(s.complete(42, question, "duplicate").is_none());
    }
    #[test]
    fn temporary_and_invalidated_sessions_do_not_restart_on_single_message() {
        let mut s = ChatSaves::fresh(true);
        begin(&mut s, false);
        assert!(s.pending.is_none());
        let mut s = active();
        s.invalidate();
        begin(&mut s, true);
        assert!(s.pending.is_none());
        let mut s = ChatSaves::fresh(false);
        begin(&mut s, false);
        assert!(s.pending.is_some());
    }
    #[test]
    fn empty_context_never_overwrites_source_id() {
        let mut s = active();
        begin(&mut s, true);
        assert!(s.pending.unwrap().id.is_none());
        assert_eq!(s.id.as_deref(), Some("original")); // Cancel retains source
    }
}
