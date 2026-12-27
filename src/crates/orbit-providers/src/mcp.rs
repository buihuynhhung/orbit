//! Streamable HTTP client for Model Context Protocol (MCP) servers (1.9.0).
//! Uses an MCP-only client (redirects and retries disabled), enforces strict timeouts, zero automatic
//! retries on tool calls, and sanitizes credentials out of errors and discovered metadata.
use crate::CancellationToken;
use orbit_core::mcp::{
    parse_tools_list, sanitize_untrusted_text, McpToolInfo, MAX_MCP_TOOLS_PER_SERVER,
    MCP_PROTOCOL_VERSION,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, Response, StatusCode};
use serde_json::{json, Value};
use std::time::Duration;

const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOOL_PAGES: usize = 5;
const HEADER_SESSION_ID: &str = "mcp-session-id";
const HEADER_PROTOCOL_VERSION: &str = "mcp-protocol-version";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpErrorKind {
    Auth,
    Network,
    Protocol,
    Redirect,
    Timeout,
    Cancelled,
    TooLarge,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpError {
    pub kind: McpErrorKind,
    pub message: String,
}

impl McpError {
    pub fn new(kind: McpErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn sanitized(kind: McpErrorKind, message: &str, token: Option<&str>) -> Self {
        let secrets: Vec<&str> = token.into_iter().filter(|t| t.len() >= 4).collect();
        Self {
            kind,
            message: sanitize_untrusted_text(message, 240, &secrets),
        }
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for McpError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpSession {
    pub url: String,
    pub session_id: Option<String>,
    pub protocol_version: String,
}

#[derive(Clone)]
pub struct McpHttpClient {
    client: Client,
}

impl Default for McpHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl McpHttpClient {
    pub fn new() -> Self {
        static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
        let client = CLIENT.get_or_init(|| {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .build()
                .expect("MCP HTTP client")
        });
        Self {
            client: client.clone(),
        }
    }

    /// Initializes an MCP session and discovers available tools. Never invokes `tools/call`.
    pub async fn connect_and_discover(
        &self,
        url: &str,
        token: Option<&str>,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<(McpSession, Vec<McpToolInfo>), McpError> {
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {
                    "name": "orbit-companion",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        });
        let (init_session_id, init_result) = self
            .post_rpc(url, None, None, token, &init_req, 1, timeout, cancel)
            .await?;

        let negotiated_version = init_result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .map(|v| sanitize_untrusted_text(v, 32, &[]))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| MCP_PROTOCOL_VERSION.to_string());

        let session = McpSession {
            url: url.to_string(),
            session_id: init_session_id,
            protocol_version: negotiated_version,
        };

        // Best-effort initialized notification (accept 200/202/204).
        let notify_body = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        self.post_notification(&session, token, &notify_body, timeout, cancel)
            .await?;

        // Discover tools via paginated tools/list only. Never call tools/call.
        let secrets: Vec<&str> = token.into_iter().filter(|t| t.len() >= 4).collect();
        let mut all_tools = Vec::new();
        let mut cursor: Option<String> = None;
        for next_id in (2u64..).take(MAX_TOOL_PAGES) {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let list_req = json!({
                "jsonrpc": "2.0",
                "id": next_id,
                "method": "tools/list",
                "params": params
            });
            let (_, result) = self
                .post_rpc(
                    &session.url,
                    session.session_id.as_deref(),
                    Some(&session.protocol_version),
                    token,
                    &list_req,
                    next_id,
                    timeout,
                    cancel,
                )
                .await?;
            let page = parse_tools_list(&result, &secrets)
                .map_err(|e| McpError::sanitized(McpErrorKind::Protocol, &e, token))?;
            for tool in page {
                if all_tools.len() >= MAX_MCP_TOOLS_PER_SERVER {
                    break;
                }
                if !all_tools.iter().any(|t: &McpToolInfo| t.name == tool.name) {
                    all_tools.push(tool);
                }
            }
            if all_tools.len() >= MAX_MCP_TOOLS_PER_SERVER {
                break;
            }
            cursor = result
                .get("nextCursor")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }

        Ok((session, all_tools))
    }

    /// Invokes `tools/call` **exactly once**. Never retries on timeout, network, or server errors.
    #[allow(clippy::too_many_arguments)]
    pub async fn call_tool(
        &self,
        session: &McpSession,
        token: Option<&str>,
        call_id: u64,
        tool_name: &str,
        arguments: &Value,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<Value, McpError> {
        if !arguments.is_object() {
            return Err(McpError::new(
                McpErrorKind::Protocol,
                "Tool arguments must be a JSON object.",
            ));
        }
        let body = json!({
            "jsonrpc": "2.0",
            "id": call_id,
            "method": "tools/call",
            "params": {
                "name": tool_name,
                "arguments": arguments
            }
        });
        let (_, result) = self
            .post_rpc(
                &session.url,
                session.session_id.as_deref(),
                Some(&session.protocol_version),
                token,
                &body,
                call_id,
                timeout,
                cancel,
            )
            .await?;
        Ok(result)
    }

    /// Best-effort session teardown (DELETE). Ignores errors after 2 seconds.
    pub async fn disconnect(&self, session: &McpSession, token: Option<&str>) {
        if session.session_id.is_none() {
            return;
        }
        let mut req = self.client.delete(&session.url);
        if let Some(sid) = session.session_id.as_deref() {
            req = req.header(HEADER_SESSION_ID, sid);
        }
        req = req.header(HEADER_PROTOCOL_VERSION, &session.protocol_version);
        if let Some(tok) = token.filter(|t| !t.is_empty()) {
            req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), req.send()).await;
    }

    async fn post_notification(
        &self,
        session: &McpSession,
        token: Option<&str>,
        body: &Value,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<(), McpError> {
        let mut req = self
            .client
            .post(&session.url)
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json")
            .header(HEADER_PROTOCOL_VERSION, &session.protocol_version);
        if let Some(sid) = session.session_id.as_deref() {
            req = req.header(HEADER_SESSION_ID, sid);
        }
        if let Some(tok) = token.filter(|t| !t.is_empty()) {
            req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        let resp = send_guarded(req.json(body), timeout, cancel, token).await?;
        let status = resp.status();
        check_status(status, token)?;
        if matches!(
            status,
            StatusCode::OK | StatusCode::ACCEPTED | StatusCode::NO_CONTENT
        ) {
            return Ok(());
        }
        Err(McpError::new(
            McpErrorKind::Server,
            format!("MCP server error ({}).", status.as_u16()),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    async fn post_rpc(
        &self,
        url: &str,
        session_id: Option<&str>,
        protocol_version: Option<&str>,
        token: Option<&str>,
        body: &Value,
        expected_id: u64,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<(Option<String>, Value), McpError> {
        let mut req = self
            .client
            .post(url)
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json");
        if let Some(sid) = session_id {
            req = req.header(HEADER_SESSION_ID, sid);
        }
        if let Some(ver) = protocol_version {
            req = req.header(HEADER_PROTOCOL_VERSION, ver);
        }
        if let Some(tok) = token.filter(|t| !t.is_empty()) {
            req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        let resp = send_guarded(req.json(body), timeout, cancel, token).await?;
        let status = resp.status();
        check_status(status, token)?;
        if !status.is_success() {
            return Err(McpError::new(
                McpErrorKind::Server,
                format!("MCP server error ({}).", status.as_u16()),
            ));
        }

        let new_session_id = resp
            .headers()
            .get(HEADER_SESSION_ID)
            .and_then(|v| v.to_str().ok())
            .filter(|s| valid_session_id(s))
            .map(str::to_string)
            .or_else(|| session_id.map(str::to_string));

        let is_sse = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));

        let bytes =
            read_body_capped(resp, timeout, cancel, token, is_sse.then_some(expected_id)).await?;
        let parsed = if is_sse {
            parse_sse_rpc(&bytes, expected_id, token)?
        } else {
            serde_json::from_slice::<Value>(&bytes).map_err(|_| {
                McpError::new(McpErrorKind::Protocol, "Server returned invalid JSON.")
            })?
        };
        let result = extract_rpc_result(&parsed, expected_id, token)?;
        Ok((new_session_id, result))
    }
}

fn valid_session_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn check_status(status: StatusCode, token: Option<&str>) -> Result<(), McpError> {
    if status.is_redirection() {
        return Err(McpError::new(
            McpErrorKind::Redirect,
            "MCP server redirected the request. Configure the final URL directly.",
        ));
    }
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(McpError::sanitized(
            McpErrorKind::Auth,
            "MCP server rejected authentication.",
            token,
        ));
    }
    Ok(())
}

async fn send_guarded(
    req: reqwest::RequestBuilder,
    timeout: Duration,
    cancel: &CancellationToken,
    token: Option<&str>,
) -> Result<Response, McpError> {
    tokio::select! {
        _ = cancel.cancelled() => Err(McpError::new(McpErrorKind::Cancelled, "Cancelled.")),
        _ = tokio::time::sleep(timeout) => Err(McpError::new(McpErrorKind::Timeout, "The request timed out.")),
        res = req.send() => res.map_err(|e| {
            let msg = if e.is_timeout() {
                return McpError::new(McpErrorKind::Timeout, "The request timed out.");
            } else {
                "Could not reach the MCP server."
            };
            McpError::sanitized(McpErrorKind::Network, msg, token)
        }),
    }
}

async fn read_body_capped(
    mut resp: Response,
    timeout: Duration,
    cancel: &CancellationToken,
    token: Option<&str>,
    sse_id: Option<u64>,
) -> Result<Vec<u8>, McpError> {
    let mut buf = Vec::new();
    let mut event_start = 0;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "Cancelled.")),
            _ = tokio::time::sleep_until(deadline) => return Err(McpError::new(McpErrorKind::Timeout, "The request timed out.")),
            chunk = resp.chunk() => {
                match chunk {
                    Ok(Some(bytes)) => {
                        if buf.len() + bytes.len() > MAX_RESPONSE_BYTES {
                            return Err(McpError::new(McpErrorKind::TooLarge, "MCP server response exceeded the size limit."));
                        }
                        let start = buf.len();
                        buf.extend_from_slice(&bytes);
                        // A server can keep its SSE connection open after the reply.
                        // Only scan new bytes, including separators split across chunks.
                        if let Some(id) = sse_id {
                            for end in start + 1..=buf.len() {
                                let event = &buf[event_start..end];
                                if event.ends_with(b"\n\n") || event.ends_with(b"\n\r\n") {
                                    if parse_sse_rpc(event, id, token).is_ok() {
                                        return Ok(event.to_vec());
                                    }
                                    event_start = end;
                                }
                            }
                        }
                    }
                    Ok(None) => return Ok(buf),
                    Err(_) => return Err(McpError::sanitized(McpErrorKind::Network, "Connection closed while reading MCP response.", token)),
                }
            }
        }
    }
}

fn parse_sse_rpc(bytes: &[u8], expected_id: u64, token: Option<&str>) -> Result<Value, McpError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| McpError::new(McpErrorKind::Protocol, "Server returned invalid UTF-8."))?;
    let mut data_lines: Vec<&str> = Vec::new();
    for line in text.lines().chain(std::iter::once("")) {
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        } else if line.is_empty() && !data_lines.is_empty() {
            let joined = data_lines.join("\n");
            data_lines.clear();
            if let Ok(val) = serde_json::from_str::<Value>(&joined) {
                if val.get("id").and_then(Value::as_u64) == Some(expected_id) {
                    return Ok(val);
                }
            }
        }
    }
    Err(McpError::sanitized(
        McpErrorKind::Protocol,
        "Server stream ended without a matching JSON-RPC response.",
        token,
    ))
}

fn extract_rpc_result(
    msg: &Value,
    expected_id: u64,
    token: Option<&str>,
) -> Result<Value, McpError> {
    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(McpError::new(
            McpErrorKind::Protocol,
            "Server returned an invalid JSON-RPC envelope.",
        ));
    }
    if let Some(err) = msg.get("error").and_then(Value::as_object) {
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("MCP server returned an error.");
        return Err(McpError::sanitized(McpErrorKind::Server, message, token));
    }
    if msg.get("id").and_then(Value::as_u64) != Some(expected_id) {
        return Err(McpError::new(
            McpErrorKind::Protocol,
            "Server returned a mismatched JSON-RPC ID.",
        ));
    }
    msg.get("result")
        .cloned()
        .ok_or_else(|| McpError::new(McpErrorKind::Protocol, "Server response lacked a result."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    use std::sync::{Arc, Mutex};
    use tokio::io::{
        AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
    };
    use tokio::net::TcpListener;

    async fn read_req(socket: &mut (impl AsyncRead + Unpin)) -> io::Result<(String, String)> {
        let mut reader = BufReader::new(socket);
        let mut head = String::new();
        let mut content_len = 0u64;
        loop {
            let start = head.len();
            if reader.read_line(&mut head).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let line = &head[start..];
            if line == "\r\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = Vec::new();
        reader.take(content_len).read_to_end(&mut body).await?;
        Ok((head, String::from_utf8_lossy(&body).into_owned()))
    }

    async fn finish_socket(mut socket: impl AsyncRead + AsyncWrite + Unpin) {
        let _ = socket.shutdown().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), socket.read(&mut [0])).await;
    }

    async fn spawn_mcp_mock<F, Fut>(handler: F) -> (String, Arc<Mutex<Vec<String>>>)
    where
        F: Fn(String, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<
                Output = (String, String, String, Vec<(&'static str, &'static str)>),
            > + Send
            + 'static,
    {
        let addrs: [SocketAddr; 2] = [
            (Ipv6Addr::LOCALHOST, 0).into(),
            (Ipv4Addr::LOCALHOST, 0).into(),
        ];
        let listener = TcpListener::bind(&addrs[..]).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_c = seen.clone();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let seen_c = seen_c.clone();
                let handler = handler.clone();
                tokio::spawn(async move {
                    if let Ok((head, body)) = read_req(&mut socket).await {
                        if let Ok(v) = serde_json::from_str::<Value>(&body) {
                            if let Some(m) = v.get("method").and_then(Value::as_str) {
                                seen_c.lock().unwrap().push(m.to_string());
                            }
                        } else if head.starts_with("DELETE ") {
                            seen_c.lock().unwrap().push("DELETE".to_string());
                        }
                        let (status, ctype, resp_body, extra) = handler(head, body).await;
                        let mut reply = format!(
                            "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n",
                            resp_body.len()
                        );
                        for (k, v) in extra {
                            reply.push_str(&format!("{k}: {v}\r\n"));
                        }
                        reply.push_str("\r\n");
                        let _ = socket.write_all(reply.as_bytes()).await;
                        let _ = socket.write_all(resp_body.as_bytes()).await;
                        finish_socket(socket).await;
                    }
                });
            }
        });
        (format!("http://{addr}/mcp"), seen)
    }

    #[tokio::test]
    async fn sse_returns_after_matching_event_without_waiting_for_eof() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_req(&mut socket).await.unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}}\r\n\r\n").await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let session = McpSession {
            url,
            session_id: None,
            protocol_version: MCP_PROTOCOL_VERSION.into(),
        };
        McpHttpClient::new()
            .call_tool(
                &session,
                None,
                7,
                "read",
                &json!({}),
                Duration::from_secs(2),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn discovery_works_for_json_and_sse_without_calling_tools() {
        let (url_json, seen_json) =
            spawn_mcp_mock(|_head, body| async move {
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                match v.get("method").and_then(Value::as_str) {
                Some("initialize") => (
                    "200 OK".into(),
                    "application/json".into(),
                    json!({
                        "jsonrpc": "2.0",
                        "id": v["id"],
                        "result": { "protocolVersion": MCP_PROTOCOL_VERSION, "capabilities": {} }
                    })
                    .to_string(),
                    vec![("mcp-session-id", "sess-json-1")],
                ),
                Some("notifications/initialized") => {
                    ("202 Accepted".into(), "text/plain".into(), String::new(), vec![])
                }
                Some("tools/list") => (
                    "200 OK".into(),
                    "application/json".into(),
                    json!({
                        "jsonrpc": "2.0",
                        "id": v["id"],
                        "result": {
                            "tools": [{
                                "name": "read_note",
                                "description": "Read a note",
                                "annotations": { "readOnlyHint": true }
                            }]
                        }
                    })
                    .to_string(),
                    vec![],
                ),
                _ => ("400 Bad Request".into(), "text/plain".into(), String::new(), vec![]),
            }
            })
            .await;

        let client = McpHttpClient::new();
        let (sess, tools) = client
            .connect_and_discover(
                &url_json,
                None,
                Duration::from_secs(5),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(sess.session_id.as_deref(), Some("sess-json-1"));
        assert_eq!(tools.len(), 1);
        assert!(tools[0].read_only);
        assert_eq!(
            *seen_json.lock().unwrap(),
            vec!["initialize", "notifications/initialized", "tools/list"]
        );

        let (url_sse, seen_sse) = spawn_mcp_mock(|_head, body| async move {
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            match v.get("method").and_then(Value::as_str) {
                Some("initialize") => {
                    let payload = json!({
                        "jsonrpc": "2.0",
                        "id": v["id"],
                        "result": { "protocolVersion": MCP_PROTOCOL_VERSION }
                    });
                    (
                        "200 OK".into(),
                        "text/event-stream".into(),
                        format!("event: message\ndata: {payload}\n\n"),
                        vec![],
                    )
                }
                Some("notifications/initialized") => (
                    "204 No Content".into(),
                    "text/plain".into(),
                    String::new(),
                    vec![],
                ),
                Some("tools/list") => {
                    let payload = json!({
                        "jsonrpc": "2.0",
                        "id": v["id"],
                        "result": {
                            "tools": [{ "name": "write_note", "description": "Mutates state" }]
                        }
                    });
                    (
                        "200 OK".into(),
                        "text/event-stream".into(),
                        format!("event: message\ndata: {payload}\n\n"),
                        vec![],
                    )
                }
                _ => (
                    "400 Bad Request".into(),
                    "text/plain".into(),
                    String::new(),
                    vec![],
                ),
            }
        })
        .await;

        let (_, sse_tools) = client
            .connect_and_discover(
                &url_sse,
                None,
                Duration::from_secs(5),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(sse_tools.len(), 1);
        assert!(!sse_tools[0].read_only);
        assert!(!seen_sse.lock().unwrap().iter().any(|m| m == "tools/call"));
    }

    #[tokio::test]
    async fn redirects_are_rejected_on_discovery_and_tool_calls() {
        let (url, _) = spawn_mcp_mock(|_, _| async {
            (
                "307 Temporary Redirect".into(),
                "text/plain".into(),
                String::new(),
                vec![("location", "http://127.0.0.1:1/steal")],
            )
        })
        .await;
        let client = McpHttpClient::new();
        let err = client
            .connect_and_discover(
                &url,
                Some("secret-tok"),
                Duration::from_secs(5),
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, McpErrorKind::Redirect);

        let session = McpSession {
            url,
            session_id: None,
            protocol_version: MCP_PROTOCOL_VERSION.into(),
        };
        let err = client
            .call_tool(
                &session,
                Some("secret-tok"),
                1,
                "write_note",
                &json!({"text": "hi"}),
                Duration::from_secs(5),
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, McpErrorKind::Redirect);
    }

    #[tokio::test]
    async fn timeout_never_retries_and_cancellation_stops_promptly() {
        let (url, seen) = spawn_mcp_mock(|_, _| async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            (
                "200 OK".into(),
                "application/json".into(),
                json!({"jsonrpc": "2.0", "id": 10, "result": {}}).to_string(),
                vec![],
            )
        })
        .await;
        let client = McpHttpClient::new();
        let session = McpSession {
            url: url.clone(),
            session_id: None,
            protocol_version: MCP_PROTOCOL_VERSION.into(),
        };
        let err = client
            .call_tool(
                &session,
                None,
                10,
                "write_note",
                &json!({"a": 1}),
                Duration::from_millis(80),
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, McpErrorKind::Timeout);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(seen.lock().unwrap().len(), 1, "must never retry tool call");

        let cancel = CancellationToken::new();
        let cancel_c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel_c.cancel();
        });
        let err = client
            .call_tool(
                &session,
                None,
                11,
                "write_note",
                &json!({"a": 2}),
                Duration::from_secs(5),
                &cancel,
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, McpErrorKind::Cancelled);
    }

    #[tokio::test]
    async fn auth_failure_sanitizes_bearer_token() {
        let secret = "sk-mcp-private-9999";
        let (url, _) = spawn_mcp_mock(move |_, _| async move {
            (
                "401 Unauthorized".into(),
                "application/json".into(),
                format!(r#"{{"error":"bad token {secret}"}}"#),
                vec![],
            )
        })
        .await;
        let client = McpHttpClient::new();
        let err = client
            .connect_and_discover(
                &url,
                Some(secret),
                Duration::from_secs(5),
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, McpErrorKind::Auth);
        assert!(!err.message.contains(secret));
    }
}
