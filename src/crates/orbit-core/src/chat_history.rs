//! Opt-in local conversation history core (1.4.0 CH-01).
//! Pure logic: no OS, UI, filesystem, credentials or network dependencies.
//!
//! Security & privacy invariants:
//! - Kept strictly separate from action history (`history.rs`).
//! - Never persists raw attachments (images, PDFs, text file bodies), screenshots,
//!   microphone recordings, API keys or plaintext private Custom URL paths.
//! - Stores only a SHA-256 destination fingerprint and safe display metadata so
//!   resumed conversations enforce 1.3.0 transfer boundaries on destination changes.
use crate::chat::{
    ChatMessage, Role, CHAT_MAX_CHARS, CHAT_MAX_FILES, CHAT_MAX_MESSAGES, CHAT_MAX_MESSAGE_CHARS,
};
use crate::chat_route::{ChatRoute, EndpointKey};
use crate::settings::ProviderId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CHAT_HISTORY_SCHEMA_VERSION: u32 = 1;
pub const CHAT_HISTORY_MAX_CONVERSATIONS: usize = 100;
pub const CHAT_HISTORY_MAX_TITLE_CHARS: usize = 120;
pub const CHAT_HISTORY_MAX_PREVIEW_CHARS: usize = 120;
pub const CHAT_HISTORY_MAX_ID_CHARS: usize = 64;
pub const CHAT_HISTORY_DEFAULT_RETENTION_DAYS: u16 = 30;
pub const CHAT_HISTORY_RETENTION_OPTIONS: [u16; 4] = [7, 30, 90, 0];
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Whether a retention setting value is one of the allowed choices (`7`, `30`, `90`, or `0` = manual).
pub fn valid_retention_days(days: u16) -> bool {
    CHAT_HISTORY_RETENTION_OPTIONS.contains(&days)
}

/// Safe persisted destination identity for a saved conversation.
///
/// `fingerprint` is a SHA-256 digest of `(provider, scheme, host, port, base_path)`
/// so two Custom base paths on the same host remain distinct across restarts
/// without persisting private URL paths in plaintext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedOrigin {
    pub provider: ProviderId,
    pub host: String,
    pub port: u16,
    pub local: bool,
    pub model: String,
    pub fingerprint: String,
}

impl SavedOrigin {
    pub fn from_route(route: &ChatRoute) -> Self {
        Self {
            provider: route.endpoint.provider(),
            host: route.endpoint.host().to_owned(),
            port: route.endpoint.port(),
            local: route.endpoint.is_local(),
            model: route.model.clone(),
            fingerprint: route.endpoint.fingerprint(),
        }
    }

    pub fn matches_endpoint(&self, endpoint: &EndpointKey) -> bool {
        self.fingerprint == endpoint.fingerprint()
    }

    pub fn is_local_to_remote(&self, target: &EndpointKey) -> bool {
        self.local && !target.is_local()
    }
}

/// One persisted turn of chat text.
///
/// Raw attachment payloads (`Attachment.data`) are never stored; only sanitized
/// filenames are kept for display notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedMessage {
    pub role: Role,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachment_names: Vec<String>,
}

/// One persisted conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedConversation {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub pinned: bool,
    pub origin: SavedOrigin,
    pub messages: Vec<SavedMessage>,
}

/// Lightweight list/search projection sent to the Chat UI without full message bodies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub pinned: bool,
    pub provider: ProviderId,
    pub host: String,
    pub port: u16,
    pub local: bool,
    pub model: String,
    pub message_count: usize,
    pub preview: String,
}

/// On-disk envelope for `chat-history.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatHistoryDocument {
    pub version: u32,
    pub conversations: Vec<SavedConversation>,
}

impl Default for ChatHistoryDocument {
    fn default() -> Self {
        Self {
            version: CHAT_HISTORY_SCHEMA_VERSION,
            conversations: Vec::new(),
        }
    }
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

fn is_ctrl(c: char) -> bool {
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

fn clean_single_line(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for c in raw.chars() {
        let ch = if c == '\n' || c == '\r' || c == '\t' {
            ' '
        } else if is_ctrl(c) {
            continue;
        } else {
            c
        };
        if ch.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.trim().to_owned()
}

pub fn valid_conversation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= CHAT_HISTORY_MAX_ID_CHARS
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn valid_fingerprint(fp: &str) -> bool {
    let Some(hex) = fp.strip_prefix("ep:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sanitize_title(raw: &str) -> Option<String> {
    let cleaned = clean_single_line(raw, CHAT_HISTORY_MAX_TITLE_CHARS);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !is_ctrl(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect();
    if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned
    }
}

/// Use only filenames retained by the final review, never attachment bodies.
pub fn attachment_note(question: &ChatMessage) -> Option<String> {
    let names: Vec<_> = question
        .attachments
        .as_ref()?
        .iter()
        .take(CHAT_MAX_FILES)
        .map(|a| sanitize_filename(&a.name))
        .collect();
    (!names.is_empty()).then(|| file_note(&names))
}

fn file_note(names: &[String]) -> String {
    format!("[Earlier files not saved: {}]", names.join(", "))
}

/// Derive a default single-line title from the first user turn (or attachment note).
pub fn derive_title(messages: &[SavedMessage]) -> String {
    if let Some(first_user) = messages.iter().find(|m| m.role == Role::User) {
        if let Some(t) = sanitize_title(&first_user.content) {
            return t;
        }
        if !first_user.attachment_names.is_empty() {
            let joined = first_user.attachment_names.join(", ");
            if let Some(t) = sanitize_title(&joined) {
                return t;
            }
        }
    }
    "Untitled chat".to_owned()
}

/// Convert live in-memory `ChatMessage` turns into sanitized persisted `SavedMessage` turns.
///
/// - Requires alternating `user` / `assistant` turns ending with `assistant` (completed turns only).
/// - Strips all raw attachment bytes and text-file bodies, retaining only sanitized filenames.
/// - Applies message count, per-message length and total character caps.
pub fn sanitize_messages(messages: &[ChatMessage]) -> Option<Vec<SavedMessage>> {
    if messages.is_empty() || messages.len() > CHAT_MAX_MESSAGES {
        return None;
    }
    let mut out = Vec::with_capacity(messages.len());
    for (i, m) in messages.iter().enumerate() {
        let want = if i % 2 == 0 {
            Role::User
        } else {
            Role::Assistant
        };
        if m.role != want {
            return None;
        }
        let content = m.content.trim().to_owned();
        if len16(&content) > CHAT_MAX_MESSAGE_CHARS {
            return None;
        }
        let attachment_names: Vec<String> = if want == Role::User {
            m.attachments
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .take(CHAT_MAX_FILES)
                .map(|a| sanitize_filename(&a.name))
                .collect()
        } else {
            Vec::new()
        };
        if content.is_empty() && attachment_names.is_empty() {
            return None;
        }
        out.push(SavedMessage {
            role: want,
            content,
            attachment_names,
        });
    }
    if out.last()?.role != Role::Assistant {
        return None;
    }
    Some(trim_saved_messages(&out, CHAT_MAX_CHARS))
}

/// Extend native history only with a completed, reviewed pair.
pub fn append_completed_pair(
    previous: &[SavedMessage],
    pair: [ChatMessage; 2],
) -> Option<Vec<SavedMessage>> {
    let mut saved = previous.to_vec();
    saved.extend(sanitize_messages(&pair)?);
    let start = saved.len().saturating_sub(CHAT_MAX_MESSAGES);
    Some(trim_saved_messages(&saved[start..], CHAT_MAX_CHARS))
}

fn saved_msg_size(m: &SavedMessage) -> usize {
    len16(&m.content) + m.attachment_names.iter().map(|n| len16(n)).sum::<usize>()
}

fn trim_saved_messages(messages: &[SavedMessage], max: usize) -> Vec<SavedMessage> {
    let mut from = 0;
    let mut total: usize = messages.iter().map(saved_msg_size).sum();
    while total > max && messages.len() - from > 2 {
        total = total.saturating_sub(
            saved_msg_size(&messages[from])
                + messages.get(from + 1).map(saved_msg_size).unwrap_or(0),
        );
        from += 2;
    }
    messages[from..].to_vec()
}

/// Convert persisted turns back into text-only `ChatMessage` turns for display or resume.
/// Never fabricates attachment payloads.
pub fn to_chat_messages(saved: &[SavedMessage]) -> Vec<ChatMessage> {
    saved
        .iter()
        .map(|m| {
            let content = if m.attachment_names.is_empty() {
                m.content.clone()
            } else {
                let note = file_note(&m.attachment_names);
                if m.content.is_empty() {
                    note
                } else {
                    format!("{}\n{}", m.content, note)
                }
            };
            ChatMessage {
                role: m.role,
                content,
                attachments: None,
            }
        })
        .collect()
}

pub fn summarize(c: &SavedConversation) -> ConversationSummary {
    let preview = c
        .messages
        .iter()
        .rev()
        .find_map(|m| {
            let p = clean_single_line(&m.content, CHAT_HISTORY_MAX_PREVIEW_CHARS);
            (!p.is_empty()).then_some(p)
        })
        .unwrap_or_default();
    ConversationSummary {
        id: c.id.clone(),
        title: c.title.clone(),
        created_at: c.created_at,
        updated_at: c.updated_at,
        pinned: c.pinned,
        provider: c.origin.provider,
        host: c.origin.host.clone(),
        port: c.origin.port,
        local: c.origin.local,
        model: c.origin.model.clone(),
        message_count: c.messages.len(),
        preview,
    }
}

/// Pinned conversations first, then most recently updated, tie-broken by `id`.
pub fn sort_conversations(list: &mut [SavedConversation]) {
    list.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Insert or update a conversation by `id`, preserving existing `title`, `pinned` and `created_at`
/// on updates. Enforces `max` by evicting the oldest unpinned conversations first.
pub fn upsert_conversation(
    list: &[SavedConversation],
    mut conv: SavedConversation,
    max: usize,
) -> Vec<SavedConversation> {
    let mut next: Vec<SavedConversation> = list.to_vec();
    if let Some(existing) = next.iter().find(|c| c.id == conv.id) {
        conv.created_at = existing.created_at;
        conv.pinned = existing.pinned;
        if !existing.title.trim().is_empty() {
            conv.title = existing.title.clone();
        }
        next.retain(|c| c.id != conv.id);
    }
    if conv.title.trim().is_empty() {
        conv.title = derive_title(&conv.messages);
    }
    next.push(conv);
    sort_conversations(&mut next);
    while next.len() > max {
        if let Some(pos) = next.iter().rposition(|c| !c.pinned) {
            next.remove(pos);
        } else {
            next.pop();
        }
    }
    next
}

pub fn rename_conversation(
    list: &[SavedConversation],
    id: &str,
    title: &str,
) -> Result<Vec<SavedConversation>, &'static str> {
    let Some(clean) = sanitize_title(title) else {
        return Err("Conversation title cannot be empty.");
    };
    let mut next = list.to_vec();
    let Some(item) = next.iter_mut().find(|c| c.id == id) else {
        return Err("Conversation not found.");
    };
    item.title = clean;
    Ok(next)
}

pub fn set_pinned(
    list: &[SavedConversation],
    id: &str,
    pinned: bool,
) -> Option<Vec<SavedConversation>> {
    let mut next = list.to_vec();
    let item = next.iter_mut().find(|c| c.id == id)?;
    item.pinned = pinned;
    sort_conversations(&mut next);
    Some(next)
}

pub fn delete_conversation(list: &[SavedConversation], id: &str) -> Option<Vec<SavedConversation>> {
    let pos = list.iter().position(|c| c.id == id)?;
    let mut next = list.to_vec();
    next.remove(pos);
    Some(next)
}

/// Remove unpinned conversations older than `retention_days`.
/// Returns `None` when `retention_days == 0` (manual retention) or nothing expired.
pub fn prune_conversations(
    list: &[SavedConversation],
    now_ms: i64,
    retention_days: u16,
) -> Option<Vec<SavedConversation>> {
    if retention_days == 0 {
        return None;
    }
    let cutoff = i64::from(retention_days) * DAY_MS;
    let next: Vec<SavedConversation> = list
        .iter()
        .filter(|c| c.pinned || now_ms.saturating_sub(c.updated_at) <= cutoff)
        .cloned()
        .collect();
    (next.len() != list.len()).then_some(next)
}

/// Case-insensitive search across title, model, host and message text.
/// Empty query returns all summaries in display order (pinned first, newest first).
pub fn search_conversations(list: &[SavedConversation], query: &str) -> Vec<ConversationSummary> {
    let q = query.trim().to_lowercase();
    let mut ordered = list.to_vec();
    sort_conversations(&mut ordered);
    ordered
        .iter()
        .filter(|c| {
            if q.is_empty() {
                return true;
            }
            c.title.to_lowercase().contains(&q)
                || c.origin.model.to_lowercase().contains(&q)
                || c.origin.host.to_lowercase().contains(&q)
                || c.messages
                    .iter()
                    .any(|m| m.content.to_lowercase().contains(&q))
        })
        .map(summarize)
        .collect()
}

/// Strictly validate an on-disk `chat-history.json` document.
/// Fails closed on corrupt JSON shape or unsupported schema version so callers
/// never silently overwrite unreadable user data.
pub fn parse_document(raw: &Value) -> Result<ChatHistoryDocument, &'static str> {
    let obj = raw
        .as_object()
        .ok_or("Chat history file is not a valid object.")?;
    let version = obj
        .get("version")
        .and_then(Value::as_u64)
        .ok_or("Chat history schema version is missing.")?;
    if version != u64::from(CHAT_HISTORY_SCHEMA_VERSION) {
        return Err("Chat history schema version is not supported.");
    }
    let arr = obj
        .get("conversations")
        .and_then(Value::as_array)
        .ok_or("Chat history conversations list is invalid.")?;
    let mut conversations = Vec::with_capacity(arr.len().min(CHAT_HISTORY_MAX_CONVERSATIONS));
    let mut seen = std::collections::HashSet::new();
    for item in arr.iter().take(CHAT_HISTORY_MAX_CONVERSATIONS) {
        let mut conv: SavedConversation = serde_json::from_value(item.clone())
            .map_err(|_| "Chat history contains an invalid conversation entry.")?;
        if !valid_conversation_id(&conv.id) || !seen.insert(conv.id.clone()) {
            return Err("Chat history contains an invalid or duplicate conversation id.");
        }
        if !valid_fingerprint(&conv.origin.fingerprint) || conv.origin.host.is_empty() {
            return Err("Chat history contains an invalid destination origin.");
        }
        if conv.messages.is_empty() || conv.messages.len() > CHAT_MAX_MESSAGES {
            return Err("Chat history contains an invalid message list.");
        }
        for (i, m) in conv.messages.iter_mut().enumerate() {
            let want = if i % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            };
            if m.role != want || len16(&m.content) > CHAT_MAX_MESSAGE_CHARS {
                return Err("Chat history contains an invalid message turn.");
            }
            if want == Role::Assistant {
                m.attachment_names.clear();
            } else {
                m.attachment_names = m
                    .attachment_names
                    .iter()
                    .take(CHAT_MAX_FILES)
                    .map(|n| sanitize_filename(n))
                    .collect();
            }
            if m.content.trim().is_empty() && m.attachment_names.is_empty() {
                return Err("Chat history contains an empty message.");
            }
        }
        if conv.messages.last().map(|m| m.role) != Some(Role::Assistant) {
            return Err("Chat history contains an incomplete conversation.");
        }
        conv.title = sanitize_title(&conv.title).unwrap_or_else(|| derive_title(&conv.messages));
        conversations.push(conv);
    }
    sort_conversations(&mut conversations);
    Ok(ChatHistoryDocument {
        version: CHAT_HISTORY_SCHEMA_VERSION,
        conversations,
    })
}

/// Pure-Rust FIPS 180-4 SHA-256 (lowercase hex) so `orbit-core` needs no extra crate dependencies.
pub(crate) fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut buf = input.to_vec();
    buf.push(0x80);
    while (buf.len() % 64) != 56 {
        buf.push(0);
    }
    buf.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in buf.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Attachment, AttachmentKind};
    use crate::settings::Settings;
    use serde_json::json;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

    fn sample_origin(url: &str, model: &str) -> SavedOrigin {
        let cfg = Settings {
            provider: ProviderId::Custom,
            custom_url: url.into(),
            model: model.into(),
            ..Default::default()
        };
        let ep = EndpointKey::from_settings(&cfg, ProviderId::Custom).unwrap();
        let route = ChatRoute {
            endpoint: ep,
            model: model.into(),
            is_override: false,
        };
        SavedOrigin::from_route(&route)
    }

    fn conv(id: &str, title: &str, updated_at: i64, pinned: bool, body: &str) -> SavedConversation {
        SavedConversation {
            id: id.into(),
            title: title.into(),
            created_at: updated_at,
            updated_at,
            pinned,
            origin: sample_origin("http://127.0.0.1:18080/v1", "mock/a"),
            messages: vec![
                SavedMessage {
                    role: Role::User,
                    content: body.into(),
                    attachment_names: vec![],
                },
                SavedMessage {
                    role: Role::Assistant,
                    content: format!("reply to {body}"),
                    attachment_names: vec![],
                },
            ],
        }
    }

    #[test]
    fn ch01_sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn ch01_sanitize_strips_raw_attachments_and_preserves_safe_filename_notes() {
        let messages = vec![
            ChatMessage {
                role: Role::User,
                content: "Check these".into(),
                attachments: Some(vec![
                    Attachment {
                        kind: AttachmentKind::Image,
                        name: "screen\nshot.png".into(),
                        mime: "image/png".into(),
                        data: PNG.into(),
                    },
                    Attachment {
                        kind: AttachmentKind::Text,
                        name: "secret.txt".into(),
                        mime: "text/plain".into(),
                        data: "RAW_FILE_SECRET_CONTENT".into(),
                    },
                ]),
            },
            ChatMessage {
                role: Role::Assistant,
                content: "Looks good".into(),
                attachments: None,
            },
        ];
        let saved = sanitize_messages(&messages).unwrap();
        assert_eq!(
            attachment_note(&messages[0]).as_deref(),
            Some("[Earlier files not saved: screenshot.png, secret.txt]")
        );
        let serialized = serde_json::to_string(&saved).unwrap();
        assert!(!serialized.contains(PNG));
        assert!(!serialized.contains("RAW_FILE_SECRET_CONTENT"));
        assert_eq!(
            saved[0].attachment_names,
            vec!["screenshot.png", "secret.txt"]
        );

        let restored = to_chat_messages(&saved);
        assert!(restored[0].attachments.is_none());
        assert!(restored[0]
            .content
            .contains("[Earlier files not saved: screenshot.png, secret.txt]"));

        // Incomplete conversation (ending with user) is rejected.
        assert!(sanitize_messages(&messages[..1]).is_none());
    }

    #[test]
    fn ch01_origin_fingerprint_distinguishes_custom_paths_without_persisting_path() {
        let a = sample_origin("http://127.0.0.1:18080/private-token-a/v1", "mock/a");
        let b = sample_origin("http://127.0.0.1:18080/private-token-b/v1", "mock/a");
        let serialized = serde_json::to_string(&a).unwrap();
        assert!(!serialized.contains("private-token-a"));
        assert_eq!(a.host, b.host);
        assert_ne!(a.fingerprint, b.fingerprint);

        let cfg_a = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/private-token-a/v1".into(),
            ..Default::default()
        };
        let ep_a = EndpointKey::from_settings(&cfg_a, ProviderId::Custom).unwrap();
        let cfg_b = Settings {
            provider: ProviderId::Custom,
            custom_url: "http://127.0.0.1:18080/private-token-b/v1".into(),
            ..Default::default()
        };
        let ep_b = EndpointKey::from_settings(&cfg_b, ProviderId::Custom).unwrap();
        assert!(a.matches_endpoint(&ep_a));
        assert!(!a.matches_endpoint(&ep_b));

        let remote_ep =
            EndpointKey::from_settings(&Settings::default(), ProviderId::Openai).unwrap();
        assert!(a.is_local_to_remote(&remote_ep));
    }

    #[test]
    fn ch01_upsert_rename_pin_search_delete_and_retention() {
        let now = 100 * DAY_MS;
        let mut list = vec![];
        list = upsert_conversation(
            &list,
            conv("c1", "", now - 40 * DAY_MS, false, "Rust borrow checker"),
            10,
        );
        list = upsert_conversation(
            &list,
            conv("c2", "Old pinned", now - 40 * DAY_MS, true, "Keep me"),
            10,
        );
        list = upsert_conversation(
            &list,
            conv("c3", "Recent", now - 2 * DAY_MS, false, "Hello world"),
            10,
        );

        // Derived title + pin-first sort.
        assert_eq!(list[0].id, "c2");
        assert_eq!(list[1].id, "c3");
        assert_eq!(list[2].id, "c1");
        assert_eq!(list[2].title, "Rust borrow checker");

        // Rename and pin.
        list = rename_conversation(&list, "c1", "  Ownership notes\n").unwrap();
        assert!(rename_conversation(&list, "c1", "   ").is_err());
        list = set_pinned(&list, "c3", true).unwrap();
        assert_eq!(list[0].id, "c3");
        assert_eq!(list[1].id, "c2");

        // Search across title and message content (case-insensitive).
        let hits = search_conversations(&list, "BORROW");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "c1");
        assert_eq!(hits[0].title, "Ownership notes");

        // Prune 30 days: removes unpinned c1 (40 days old), keeps pinned c2 (40 days old) and c3.
        let pruned = prune_conversations(&list, now, 30).unwrap();
        assert_eq!(pruned.len(), 2);
        assert!(pruned.iter().any(|c| c.id == "c2"));
        assert!(pruned.iter().any(|c| c.id == "c3"));
        assert!(prune_conversations(&list, now, 0).is_none());

        // Delete one.
        let after_del = delete_conversation(&pruned, "c2").unwrap();
        assert_eq!(after_del.len(), 1);
        assert!(delete_conversation(&after_del, "missing").is_none());
    }

    #[test]
    fn ch01_upsert_cap_evicts_oldest_unpinned_first() {
        let mut list = vec![];
        list = upsert_conversation(&list, conv("p1", "Pinned", 1, true, "a"), 2);
        list = upsert_conversation(&list, conv("u1", "Unpinned old", 2, false, "b"), 2);
        list = upsert_conversation(&list, conv("u2", "Unpinned new", 3, false, "c"), 2);
        let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["p1", "u2"]);
    }

    #[test]
    fn ch01_parse_document_fails_closed_on_corrupt_or_unsupported_data() {
        let doc = ChatHistoryDocument {
            version: CHAT_HISTORY_SCHEMA_VERSION,
            conversations: vec![conv("c1", "Hello", 10, false, "hi")],
        };
        let val = serde_json::to_value(&doc).unwrap();
        assert_eq!(parse_document(&val).unwrap(), doc);

        assert!(parse_document(&json!(null)).is_err());
        assert!(parse_document(&json!({"version": 99, "conversations": []})).is_err());
        assert!(parse_document(&json!({"version": 1, "conversations": "bad"})).is_err());
        assert!(parse_document(&json!({
            "version": 1,
            "conversations": [{"id": "bad id!", "title": "x", "createdAt": 1, "updatedAt": 1, "origin": {}, "messages": []}]
        }))
        .is_err());
    }
}
