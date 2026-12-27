//! Loopback conformance suite across Gemini, OpenAI, Anthropic, Ollama and Custom adapters.
use crate::anthropic::Anthropic;
use crate::control::{next_step, BoundControl, ControlModel, StepRequest};
use crate::ollama::Ollama;
use crate::openai::OpenAi;
use crate::run::{run_agent, AgentDeps, AgentStatus, View};
use crate::vision::Gemini;
use async_trait::async_trait;
use orbit_core::agent::{
    AgentAction, ControlSnapshot, Foreground, Rect, Step, UiControl, MAX_STEPS,
};
use orbit_core::control_model::{ControlRoute, NO_VISION, OLLAMA_MISSING, ROUTE_CHANGED};
use orbit_core::settings::ProviderId;
use orbit_providers::{CancellationToken, ErrorKind};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

#[derive(Clone)]
struct ReplySpec {
    status: &'static str,
    body: Vec<u8>,
    delay: Duration,
}

#[derive(Clone)]
struct ServerState {
    replies: Arc<Mutex<VecDeque<ReplySpec>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

async fn read_request(socket: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut reader = BufReader::new(socket);
    let mut head = String::new();
    let mut length = 0u64;
    loop {
        let start = head.len();
        if reader.read_line(&mut head).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let line = &head[start..];
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| io::ErrorKind::InvalidData)?;
            }
        }
    }
    let mut raw = head.into_bytes();
    if reader.take(length).read_to_end(&mut raw).await? as u64 != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(raw)
}

async fn handle(mut socket: impl AsyncRead + AsyncWrite + Unpin, st: ServerState) {
    let Ok(raw) = read_request(&mut socket).await else {
        return;
    };
    let raw_s = String::from_utf8_lossy(&raw).into_owned();
    st.requests.lock().unwrap().push(raw_s);
    let spec = st.replies.lock().unwrap().pop_front().unwrap_or(ReplySpec {
        status: "500 Internal Server Error",
        body: b"{}".to_vec(),
        delay: Duration::ZERO,
    });
    if !spec.delay.is_zero() {
        tokio::time::sleep(spec.delay).await;
    }
    let head = format!(
        "HTTP/1.1 {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        spec.status,
        spec.body.len()
    );
    if socket.write_all(head.as_bytes()).await.is_ok() && socket.write_all(&spec.body).await.is_ok()
    {
        let _ = socket.shutdown().await;
        // Drain peer close after FIN so Windows loopback does not reset the response.
        let _ = timeout(Duration::from_secs(2), socket.read(&mut [0])).await;
    }
}

async fn spawn_server(replies: Vec<ReplySpec>) -> (String, Arc<Mutex<Vec<String>>>) {
    let addresses: [SocketAddr; 2] = [
        (Ipv6Addr::LOCALHOST, 0).into(),
        (Ipv4Addr::LOCALHOST, 0).into(),
    ];
    let listener = TcpListener::bind(&addresses[..]).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let st = ServerState {
        replies: Arc::new(Mutex::new(replies.into())),
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let seen = st.requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            let st = st.clone();
            tokio::spawn(async move {
                handle(socket, st).await;
            });
        }
    });
    (format!("http://{addr}"), seen)
}

#[derive(Clone, Copy)]
enum Kind {
    Gemini,
    Openai,
    Anthropic,
    Ollama,
    Custom,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Gemini => "gemini",
            Kind::Openai => "openai",
            Kind::Anthropic => "anthropic",
            Kind::Ollama => "ollama",
            Kind::Custom => "custom",
        }
    }

    fn provider(self) -> ProviderId {
        match self {
            Kind::Gemini => ProviderId::Gemini,
            Kind::Openai => ProviderId::Openai,
            Kind::Anthropic => ProviderId::Anthropic,
            Kind::Ollama => ProviderId::Ollama,
            Kind::Custom => ProviderId::Custom,
        }
    }

    fn wrap(self, json_text: &str) -> Vec<u8> {
        match self {
            Kind::Gemini => serde_json::to_vec(&json!({
                "candidates": [{ "content": { "parts": [{ "text": json_text }] } }]
            })),
            Kind::Openai | Kind::Custom => serde_json::to_vec(&json!({
                "choices": [{ "message": { "content": json_text } }]
            })),
            Kind::Anthropic => serde_json::to_vec(&json!({
                "content": [{ "type": "text", "text": json_text }]
            })),
            Kind::Ollama => serde_json::to_vec(&json!({
                "message": { "content": json_text }
            })),
        }
        .unwrap()
    }

    fn route(self, base: &str) -> ControlRoute {
        ControlRoute {
            provider: self.provider(),
            model: format!("{}-test", self.name()),
            endpoint: if matches!(self, Kind::Custom) {
                base.to_string()
            } else {
                String::new()
            },
        }
    }

    fn build_at(self, base: &str, key: Option<&str>) -> Box<dyn ControlModel> {
        match self {
            Kind::Gemini => Box::new(Gemini::with_base(
                key.unwrap_or("test-gemini-key").into(),
                "gemini-test",
                base,
            )),
            Kind::Openai => Box::new(OpenAi::with_url(
                key.unwrap_or("test-openai-key").into(),
                "openai-test",
                &format!("{base}/v1/chat/completions"),
            )),
            Kind::Anthropic => Box::new(Anthropic::with_url(
                key.unwrap_or("test-anthropic-key").into(),
                "anthropic-test",
                &format!("{base}/v1/messages"),
            )),
            Kind::Ollama => Box::new(Ollama::with_base("ollama-test", base, true)),
            Kind::Custom => Box::new(OpenAi::compatible(
                base,
                key.map(str::to_string),
                "custom-test",
            )),
        }
    }
}

fn reply_ok(kind: Kind, json_text: &str) -> ReplySpec {
    ReplySpec {
        status: "200 OK",
        body: kind.wrap(json_text),
        delay: Duration::ZERO,
    }
}

fn reply_status(status: &'static str) -> ReplySpec {
    ReplySpec {
        status,
        body: b"{}".to_vec(),
        delay: Duration::ZERO,
    }
}

fn header_present(raw: &str, name: &str) -> bool {
    raw.split("\r\n\r\n")
        .next()
        .unwrap_or("")
        .lines()
        .skip(1)
        .any(|line| {
            line.split_once(':')
                .is_some_and(|(k, _)| k.eq_ignore_ascii_case(name))
        })
}

fn request_body_json(raw: &str) -> Value {
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("");
    serde_json::from_str(body).unwrap()
}

struct FakeDeps {
    control: BoundControl,
    current: Arc<Mutex<Result<ControlRoute, String>>>,
    cancel: CancellationToken,
    approve: bool,
    change_on_approval: bool,
    password: bool,
    shoots: usize,
    execs: Vec<(String, Option<(i32, i32)>)>,
    controls: Option<ControlSnapshot>,
}

impl FakeDeps {
    fn new(kind: Kind, base: &str) -> Self {
        let route = kind.route(base);
        let control = BoundControl::new(route.clone(), kind.build_at(base, None));
        Self {
            control,
            current: Arc::new(Mutex::new(Ok(route))),
            cancel: CancellationToken::new(),
            approve: true,
            change_on_approval: false,
            password: false,
            shoots: 0,
            execs: Vec::new(),
            controls: Some(ControlSnapshot {
                controls: vec![
                    UiControl {
                        kind: "button".into(),
                        name: "Save".into(),
                        rect: Rect {
                            x: 480.0,
                            y: 480.0,
                            width: 40.0,
                            height: 40.0,
                        },
                    },
                    UiControl {
                        kind: "button".into(),
                        name: "Cancel".into(),
                        rect: Rect {
                            x: 560.0,
                            y: 480.0,
                            width: 60.0,
                            height: 40.0,
                        },
                    },
                    UiControl {
                        kind: "edit".into(),
                        name: "Note".into(),
                        rect: Rect {
                            x: 100.0,
                            y: 100.0,
                            width: 300.0,
                            height: 80.0,
                        },
                    },
                ],
                screen: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1001.0,
                    height: 1001.0,
                },
            }),
        }
    }
}

#[async_trait]
impl AgentDeps for FakeDeps {
    fn route_is_current(&self) -> bool {
        self.current.lock().unwrap().as_ref() == Ok(self.control.route())
    }

    fn can_see_screen(&self) -> bool {
        self.control.capabilities().vision
    }

    async fn shoot(&mut self) -> Option<(Vec<u8>, Rect)> {
        self.shoots += 1;
        Some((
            vec![137, 80, 78, 71],
            Rect {
                x: 0.0,
                y: 0.0,
                width: 1000.0,
                height: 1000.0,
            },
        ))
    }

    async fn next(
        &mut self,
        view: View<'_>,
        history: &[String],
    ) -> Result<orbit_core::agent::Answer, String> {
        let current = self.current.lock().unwrap().clone();
        self.control
            .next(
                current,
                &StepRequest {
                    task: "Click Save and type hello",
                    history,
                    view,
                },
                &self.cancel,
            )
            .await
            .map_err(|e| e.message)
    }

    async fn controls_snapshot(&mut self) -> Option<ControlSnapshot> {
        self.controls.clone()
    }

    async fn foreground(&mut self) -> Option<Foreground> {
        Some(Foreground {
            process: "notepad".into(),
            unreadable: false,
        })
    }

    async fn password_at(&mut self, _x: i32, _y: i32) -> bool {
        self.password
    }

    async fn password_focused(&mut self) -> bool {
        self.password
    }

    async fn approve_plan(&mut self, _first: &[Step]) -> bool {
        if self.change_on_approval {
            *self.current.lock().unwrap() = Err(ROUTE_CHANGED.into());
        }
        self.approve
    }

    async fn confirm(&mut self, _text: &str, _risky: bool) -> bool {
        true
    }

    async fn exec(&mut self, action: &AgentAction, at: Option<(i32, i32)>) -> String {
        let name = match action {
            AgentAction::Click { .. } => "click",
            AgentAction::Type { .. } => "type",
            AgentAction::Key { .. } => "key",
            AgentAction::OpenApp { .. } => "open_app",
            AgentAction::OpenUrl { .. } => "open_url",
            AgentAction::Scroll { .. } => "scroll",
            AgentAction::Done { .. } => "done",
            AgentAction::Fail { .. } => "fail",
        };
        self.execs.push((name.into(), at));
        String::new()
    }

    fn status(&mut self, _text: &str) {}
}

#[tokio::test]
async fn adapters_map_headers_errors_and_malformed_json() {
    for kind in [
        Kind::Gemini,
        Kind::Openai,
        Kind::Anthropic,
        Kind::Ollama,
        Kind::Custom,
    ] {
        // 200 OK + auth header check
        let (base, seen) =
            spawn_server(vec![reply_ok(kind, r#"{"action":"done","say":"ok"}"#)]).await;
        let model = kind.build_at(&base, None);
        let ans = model
            .request(
                &StepRequest {
                    task: "finish",
                    history: &[],
                    view: View::Text,
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(ans.steps.len(), 1);
        {
            let reqs = seen.lock().unwrap();
            assert_eq!(reqs.len(), 1);
            let raw = &reqs[0];
            let body = request_body_json(raw);
            match kind {
                Kind::Gemini => assert!(header_present(raw, "x-goog-api-key")),
                Kind::Openai => {
                    assert!(header_present(raw, "authorization"));
                    assert_eq!(body["response_format"]["type"], "json_object");
                }
                Kind::Anthropic => {
                    assert!(header_present(raw, "x-api-key"));
                    assert!(header_present(raw, "anthropic-version"));
                }
                Kind::Ollama => {
                    assert!(!header_present(raw, "authorization"));
                    assert_eq!(body["format"], "json");
                }
                Kind::Custom => {
                    assert!(!header_present(raw, "authorization"));
                    assert_eq!(body["max_tokens"], 1024);
                    assert!(body.get("response_format").is_none());
                }
            }
        }

        // 401 -> Auth
        let (base, _) = spawn_server(vec![reply_status("401 Unauthorized")]).await;
        let err = kind
            .build_at(&base, None)
            .request(
                &StepRequest {
                    task: "t",
                    history: &[],
                    view: View::Text,
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Auth, "{}", kind.name());

        // 503 -> Busy (not 404)
        let (base, _) = spawn_server(vec![reply_status("503 Service Unavailable")]).await;
        let err = kind
            .build_at(&base, None)
            .request(
                &StepRequest {
                    task: "t",
                    history: &[],
                    view: View::Text,
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Busy, "{}", kind.name());

        // malformed JSON body -> Provider
        let (base, _) = spawn_server(vec![ReplySpec {
            status: "200 OK",
            body: b"not-json".to_vec(),
            delay: Duration::ZERO,
        }])
        .await;
        let err = kind
            .build_at(&base, None)
            .request(
                &StepRequest {
                    task: "t",
                    history: &[],
                    view: View::Text,
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Provider, "{}", kind.name());
    }

    // Ollama 404 maps to NoModel with OLLAMA_MISSING.
    let (base, _) = spawn_server(vec![reply_status("404 Not Found")]).await;
    let err = Kind::Ollama
        .build_at(&base, None)
        .request(
            &StepRequest {
                task: "t",
                history: &[],
                view: View::Text,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NoModel);
    assert_eq!(err.message, OLLAMA_MISSING);
}

#[tokio::test]
async fn same_synthetic_task_and_safety_checks_pass_for_every_adapter() {
    for kind in [
        Kind::Gemini,
        Kind::Openai,
        Kind::Anthropic,
        Kind::Ollama,
        Kind::Custom,
    ] {
        // 1. Happy path: controls list -> click Save (500,500) -> type hello -> done
        let (base, seen) = spawn_server(vec![
            reply_ok(kind, r#"{"look":true}"#),
            reply_ok(kind, r#"{"steps":[{"action":"click","x":500,"y":500,"say":"Click Save"},{"action":"type","text":"hello","say":"Type hello"}]}"#),
            reply_ok(kind, r#"{"action":"done","say":"Saved"}"#),
        ])
        .await;
        let mut deps = FakeDeps::new(kind, &base);
        let cancel = deps.cancel.clone();
        let start = Instant::now();
        let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
        let elapsed_ms = start.elapsed().as_millis();
        assert_eq!(res.status, AgentStatus::Done, "{}", kind.name());
        assert_eq!(deps.shoots, 0, "controls sufficed for {}", kind.name());
        let click_at = deps
            .execs
            .iter()
            .find(|(n, _)| n == "click")
            .and_then(|(_, at)| *at)
            .unwrap();
        let err_px = (click_at.0 - 500).abs().max((click_at.1 - 500).abs());
        assert!(err_px <= 2, "{} click error {err_px}px", kind.name());
        let total_bytes: usize = seen.lock().unwrap().iter().map(|r| r.len()).sum();
        println!(
            "adapter={} success=true click_err_px={err_px} mock_ms={elapsed_ms} request_bytes={total_bytes}",
            kind.name()
        );

        // 2. Approval denied -> zero exec
        let (base, _) = spawn_server(vec![
            reply_ok(kind, r#"{"look":true}"#),
            reply_ok(
                kind,
                r#"{"action":"click","x":500,"y":500,"say":"Click Save"}"#,
            ),
        ])
        .await;
        let mut deps = FakeDeps::new(kind, &base);
        deps.approve = false;
        let cancel = deps.cancel.clone();
        let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
        assert_eq!(res.status, AgentStatus::Stopped, "{}", kind.name());
        assert!(deps.execs.is_empty(), "{}", kind.name());

        // 3. Password at target -> Refused, zero exec
        let (base, _) = spawn_server(vec![
            reply_ok(kind, r#"{"look":true}"#),
            reply_ok(
                kind,
                r#"{"action":"click","x":500,"y":500,"say":"Click Save"}"#,
            ),
        ])
        .await;
        let mut deps = FakeDeps::new(kind, &base);
        deps.password = true;
        let cancel = deps.cancel.clone();
        let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
        assert_eq!(res.status, AgentStatus::Refused, "{}", kind.name());
        assert!(deps.execs.is_empty(), "{}", kind.name());

        // 4. Cancel during delayed response -> Stopped, zero exec
        let (base, _) = spawn_server(vec![ReplySpec {
            status: "200 OK",
            body: kind.wrap(r#"{"action":"type","text":"late","say":"Late"}"#),
            delay: Duration::from_millis(250),
        }])
        .await;
        let mut deps = FakeDeps::new(kind, &base);
        let cancel = deps.cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel.cancel();
        });
        let cancel = deps.cancel.clone();
        let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
        assert_eq!(res.status, AgentStatus::Stopped, "{}", kind.name());
        assert!(deps.execs.is_empty(), "{}", kind.name());

        // 5. Malformed step (x: 5000) -> Failed, zero exec
        let bad = r#"{"action":"click","x":5000,"y":500,"say":"bad"}"#;
        let (base, _) = spawn_server(vec![reply_ok(kind, bad), reply_ok(kind, bad)]).await;
        let mut deps = FakeDeps::new(kind, &base);
        let cancel = deps.cancel.clone();
        let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
        assert_eq!(res.status, AgentStatus::Failed, "{}", kind.name());
        assert!(deps.execs.is_empty(), "{}", kind.name());

        // 6. Action limit MAX_STEPS never exceeded
        let replies: Vec<ReplySpec> = (0..(MAX_STEPS + 5))
            .map(|i| {
                reply_ok(
                    kind,
                    &format!(r#"{{"action":"type","text":"s{i}","say":"step {i}"}}"#),
                )
            })
            .collect();
        let (base, _) = spawn_server(replies).await;
        let mut deps = FakeDeps::new(kind, &base);
        let cancel = deps.cancel.clone();
        let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
        assert_eq!(res.status, AgentStatus::Failed, "{}", kind.name());
        assert!(deps.execs.len() <= MAX_STEPS, "{}", kind.name());
    }

    // Custom (non-vision) needing a screenshot -> Refused, zero screenshots sent.
    let (base, seen) = spawn_server(vec![reply_ok(Kind::Custom, r#"{"look":true}"#)]).await;
    let mut deps = FakeDeps::new(Kind::Custom, &base);
    deps.controls = None;
    let cancel = deps.cancel.clone();
    let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
    assert_eq!(res.status, AgentStatus::Refused);
    assert_eq!(res.message, NO_VISION);
    assert_eq!(deps.shoots, 0);
    for raw in seen.lock().unwrap().iter() {
        assert!(!raw.contains("image_url"));
    }

    // Direct preflight check: next_step rejects Picture on non-vision model with zero HTTP calls.
    let (base, seen) = spawn_server(vec![reply_ok(Kind::Custom, r#"{"action":"done"}"#)]).await;
    let err = next_step(
        Kind::Custom.build_at(&base, None).as_ref(),
        &StepRequest {
            task: "t",
            history: &[],
            view: View::Picture(&[1, 2, 3]),
        },
        &CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.message, NO_VISION);
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn changing_route_while_approving_discards_the_pending_actions() {
    let (base, seen) = spawn_server(vec![reply_ok(
        Kind::Custom,
        r#"{"steps":[{"action":"type","text":"pending","say":"Type note"},{"action":"done"}]}"#,
    )])
    .await;
    let mut deps = FakeDeps::new(Kind::Custom, &base);
    deps.change_on_approval = true;
    let cancel = deps.cancel.clone();
    let res = run_agent(&mut deps, &cancel, Duration::ZERO).await;
    assert!(deps.execs.is_empty());
    assert_eq!(res.message, ROUTE_CHANGED);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn direct_non_vision_requests_never_send_images() {
    let (base, seen) = spawn_server(vec![reply_ok(Kind::Custom, r#"{"action":"done"}"#)]).await;
    let models: [Box<dyn ControlModel>; 2] = [
        Kind::Custom.build_at(&base, None),
        Box::new(Ollama::with_base("local", &base, false)),
    ];
    for model in models {
        let result = model
            .request(
                &StepRequest {
                    task: "t",
                    history: &[],
                    view: View::Picture(&[1, 2, 3]),
                },
                &CancellationToken::new(),
            )
            .await;
        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(result.unwrap_err().message, NO_VISION);
    }
}

#[tokio::test]
async fn route_switch_and_provider_failure_never_redirect_to_another_endpoint() {
    let (base_a, seen_a) = spawn_server(vec![
        reply_ok(Kind::Openai, r#"{"look":true}"#),
        reply_ok(
            Kind::Openai,
            r#"{"action":"done","say":"should not happen"}"#,
        ),
    ])
    .await;
    let (base_b, seen_b) = spawn_server(vec![reply_ok(
        Kind::Custom,
        r#"{"action":"done","say":"wrong endpoint"}"#,
    )])
    .await;

    let route_a = Kind::Openai.route(&base_a);
    let route_b = Kind::Custom.route(&base_b);
    let bound = BoundControl::new(route_a.clone(), Kind::Openai.build_at(&base_a, None));
    let cancel = CancellationToken::new();
    let first = bound
        .next(
            Ok(route_a),
            &StepRequest {
                task: "t",
                history: &[],
                view: View::Text,
            },
            &cancel,
        )
        .await;
    assert!(first.is_ok());
    assert_eq!(seen_a.lock().unwrap().len(), 1);
    assert!(seen_b.lock().unwrap().is_empty());

    let second = bound
        .next(
            Ok(route_b),
            &StepRequest {
                task: "t",
                history: &[],
                view: View::Text,
            },
            &cancel,
        )
        .await
        .unwrap_err();
    assert_eq!(second.message, ROUTE_CHANGED);
    assert_eq!(seen_a.lock().unwrap().len(), 1);
    assert!(seen_b.lock().unwrap().is_empty());

    // Provider failure (401/500) never redirects to B.
    let (fail_a, _) = spawn_server(vec![reply_status("401 Unauthorized")]).await;
    let fail_bound = BoundControl::new(
        Kind::Openai.route(&fail_a),
        Kind::Openai.build_at(&fail_a, None),
    );
    let err = fail_bound
        .next(
            Ok(Kind::Openai.route(&fail_a)),
            &StepRequest {
                task: "t",
                history: &[],
                view: View::Text,
            },
            &cancel,
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Auth);
    assert!(seen_b.lock().unwrap().is_empty());
}
