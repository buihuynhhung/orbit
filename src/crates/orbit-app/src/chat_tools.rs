//! Bounded tool loop for a single, explicitly opted-in Chat turn.
use crate::{mcp_host::CallDecision, App};
use orbit_core::{
    chat::{ChatMessage, Role},
    mcp_chat::{review_policy, Plan, Step},
    prompts::CompletionRequest,
};
use orbit_providers::{CancellationToken, ErrorKind, Provider, ProviderError};
use serde_json::{json, Value};
use tokio::sync::oneshot;

type Reply = Result<String, ProviderError>;
#[cfg(test)]
mod tests;

pub struct Proposal {
    pub turn: u64,
    pub server: String,
    pub tool: String,
    pub args: Value,
    pub follow_up: bool,
    cancel: CancellationToken,
    reply: oneshot::Sender<Reply>,
}
pub struct Turn {
    pub cancel: CancellationToken,
    waiting: Option<(u64, oneshot::Sender<Reply>)>,
}
impl Turn {
    pub fn new(cancel: CancellationToken) -> Self {
        Self {
            cancel,
            waiting: None,
        }
    }
    pub fn owns(&self, id: u64) -> bool {
        self.waiting.as_ref().is_some_and(|(cid, _)| *cid == id)
    }
    fn resolve(&mut self, result: Reply) {
        if let Some((_, tx)) = self.waiting.take() {
            let _ = tx.send(result);
        }
    }
}
fn stopped() -> ProviderError {
    ProviderError::new(ErrorKind::Cancelled, "Cancelled.")
}
fn error(msg: &str) -> ProviderError {
    ProviderError::new(ErrorKind::Provider, msg)
}

pub async fn run(
    mut plan: Plan,
    turn: u64,
    provider: &dyn Provider,
    original: &CompletionRequest,
    cancel: &CancellationToken,
    valid: impl Fn() -> bool,
    mut emit: impl FnMut(Proposal),
) -> Reply {
    let mut req = original.clone();
    req.system.push_str(&plan.instructions());
    let mut follow_up = false;
    loop {
        if cancel.is_cancelled() || !valid() {
            return Err(stopped());
        }
        let raw = tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(stopped()),
            res=provider.complete(&req,cancel,None)=>res?,
        };
        if cancel.is_cancelled() || !valid() {
            return Err(stopped());
        }
        let (tool, args) = match plan.parse(&raw).map_err(error)? {
            Step::Final { answer } => return Ok(answer),
            Step::Call { tool, arguments } => (tool, arguments),
        };
        let target = plan.target(&tool).ok_or_else(stopped)?;
        let (reply, rx) = oneshot::channel();
        emit(Proposal {
            turn,
            server: target.server.clone(),
            tool: target.tool.clone(),
            args,
            follow_up,
            cancel: cancel.clone(),
            reply,
        });
        let text = tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(stopped()),
            res=rx=>res.map_err(|_|stopped())??,
        };
        // Only the temporary request sees tool exchanges. The approved original
        // remains the sole source for history and attachment accounting.
        let turns = req.messages.as_mut().ok_or_else(stopped)?;
        turns.push(ChatMessage {
            role: Role::Assistant,
            content: raw,
            attachments: None,
        });
        turns.push(ChatMessage {
            role: Role::User,
            content: json!({"untrusted_tool_result":text}).to_string(),
            attachments: None,
        });
        follow_up = true;
    }
}

impl App {
    pub(crate) fn cancel_chat_tools(&mut self) {
        if let Some(turn) = self.chat_tools.take() {
            turn.cancel.cancel();
            if let Some((cid, _)) = turn.waiting {
                self.mcp.cancel_call(cid);
            }
            self.chat_stopped_turn = self.chat_turn;
        }
    }

    pub(crate) fn propose_tool(&mut self, p: Proposal) {
        let Some(turn) = self.chat_tools.as_ref() else {
            return;
        };
        if p.cancel.is_cancelled()
            || turn.cancel.is_cancelled()
            || self.chat_turn != Some(p.turn)
            || turn.waiting.is_some()
        {
            return;
        }
        let server = p.server;
        let mut cfg = self.shared.store.load_settings();
        review_policy(&mut cfg, &server, &p.tool, p.follow_up);
        let token = self.mcp_token(&server);
        let decision =
            self.mcp
                .request_call(&cfg, token.is_some(), || token, &server, &p.tool, p.args);
        let (id, preview, dispatch) = match decision {
            Err(e) => {
                let _ = p.reply.send(Err(error(&e)));
                return;
            }
            Ok(CallDecision::NeedsApproval(v)) => (v["callId"].as_u64().unwrap(), Some(v), None),
            Ok(CallDecision::ExecuteNow(d)) => (d.call_id, None, Some(d)),
        };
        let Some(chat) = self.chat.as_mut() else {
            self.mcp.cancel_call(id);
            return;
        };
        self.chat_tools.as_mut().unwrap().waiting = Some((id, p.reply));
        chat.emit(
            "mcp-chat-step",
            &json!({"turn":p.turn,"server":server,"tool":p.tool,"preview":preview}),
        );
        if let Some(d) = dispatch {
            self.mcp_dispatch_call(d);
        }
    }

    pub(crate) fn resolve_chat_tool(&mut self, id: u64, payload: &Value) -> bool {
        let Some(t) = self.chat_tools.as_mut().filter(|t| t.owns(id)) else {
            return false;
        };
        let result = if payload["ok"] == true {
            payload["text"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(stopped)
        } else {
            Err(error(
                payload["error"]
                    .as_str()
                    .or_else(|| payload["text"].as_str())
                    .unwrap_or("Could not run tool."),
            ))
        };
        t.resolve(result);
        true
    }
}
