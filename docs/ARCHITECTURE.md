# Orbit Companion architecture

Orbit is a Rust desktop client. A tray process coordinates native input and embedded web views, then calls the configured services directly. The product website is a separate static tree. Start with [main.rs](../src/crates/orbit-app/src/main.rs) for event dispatch and [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs) for request routing.

This is the implementation map for the fork. [Original design](../documentation/03-architecture.md) and [decision records](../documentation/04-technology-decisions.md) explain the port from Electron. Some proposed components changed during implementation. See [status](PROJECT_STATUS.md) for the audited revision and limits, and [handoff](HANDOFF.md) for the post-1.4.0 summary.

## Ownership and dependencies

The [workspace](../src/Cargo.toml) has seven members, Rust 2021 and resolver 2. Paths below are relative to `src/crates/<crate>/src/` unless qualified. Manifests declare compatible versions. [Cargo.lock](../src/Cargo.lock) records the resolved graph.

```mermaid
flowchart TD
    UI["src/ui · bundled pages and bridge"] <-->|IPC and events| App["orbit-app · Tao + Wry"]
    App --> Core["orbit-core · rules and data"]
    App --> Providers["orbit-providers · HTTP and streaming"]
    App --> Agent["orbit-agent · control loop"]
    Agent --> Providers
    Agent --> Core
    Providers --> Core
    App -->|cfg windows| Win["orbit-win"]
    App -->|cfg linux| Linux["orbit-linux"]
    Win --> Core
    Linux --> Core
    Setup["orbit-setup · Windows installer"] -. embeds release binary .-> App
```

| Entry point | Responsibility and reason for the boundary |
|---|---|
| [orbit-core](../src/crates/orbit-core/src/lib.rs) | Actions, prompts, settings, chat, i18n, layout, image operations and control rules. Serde, regex, Unicode normalization, base64 and PNG processing stay testable without a desktop. |
| [orbit-providers](../src/crates/orbit-providers/src/lib.rs) | Async `Provider` adapters, Reqwest with rustls, error mapping, stream decoding, transcription and speech. Provider-specific wire formats stay out of the UI. |
| [orbit-agent](../src/crates/orbit-agent/src/run.rs) | `run_agent` consumes injected `AgentDeps`. The loop can be tested with synthetic observations and actions. [vision.rs](../src/crates/orbit-agent/src/vision.rs) builds Gemini requests. |
| [orbit-app](../src/crates/orbit-app/Cargo.toml) | Binary `orbit`, tray, windows, IPC, settings store, global shortcuts and Tokio runtime. UI hosts and audio orchestration live here. There are no separate `orbit-ui` or `orbit-audio` workspace members. |
| [orbit-win](../src/crates/orbit-win/src/lib.rs) and [orbit-linux](../src/crates/orbit-linux/src/lib.rs) | Native services behind the same module names. `main.rs` aliases one as `sys` at compile time. Shared call sites depend on matching signatures, while behavior can vary by desktop. |
| [orbit-setup](../src/crates/orbit-setup/build.rs) | Separate Windows executable. Its build script copies a previously built `orbit.exe` into the installer payload. Cargo has no dependency edge that builds the app first. |

### Repository outside the runtime

- [src/ui](../src/ui/) contains HTML, CSS, plain JavaScript, icons and fonts embedded at compile time. [data](../data/) holds translation tables and Linux package metadata. ADR-004 explains the choice of native web views for layout, input methods and bidirectional text.
- [src/site](../src/site/) contains Vietnamese and English landing pages and guides. [site.js](../src/site/site.js) looks up release assets and runs a simulated demo. The pages load Vercel analytics. Site scripts have no desktop IPC role.
- [scripts](../scripts/) holds packaging, release, mock and desktop measurement tools. [src/spikes](../src/spikes/) contains four excluded experiments. [knowledge/plans](../knowledge/plans/), [results](../results/) and [media](../media/) contain earlier plans, measurements and presentation assets. `tests/` and `METADATA/` contain placeholders. Rust tests live beside their modules.

## From shortcut to result

```mermaid
sequenceDiagram
    participant User
    participant App as Tao event loop
    participant Native as Native capture
    participant Job as pipeline run_pick
    participant AI as Selected adapter
    User->>App: Ctrl+Alt+Space
    App->>App: Show menu and bind temporary keys
    App->>Native: Start selection worker
    Native-->>App: Captured with menu generation
    User->>App: Pick a prompt action
    App->>Job: Action ID and watch receiver
    Native-->>Job: Selection or empty text
    opt Empty selection
        Job->>App: AskText via one-shot channel
        App-->>Job: Manual input or cancel
    end
    alt Automatic or on-demand preview
        Job->>App: Show prepared request and optional fields
        App-->>Job: Send once with omissions or cancel
        Job->>Job: Recheck settings and cancellation before dispatch
    else Destination needs approval
        Job->>App: Confirm host on card
        App-->>Job: Send or cancel
    end
    Job->>AI: CompletionRequest and cancellation token
    AI-->>Job: Text deltas
    Job-->>App: Partial then result or error
    opt Eligible selection and explicit Ctrl+Alt+V
        App->>Native: Paste and attempt clipboard restore
    end
```

The diagram follows a successful prompt action. A pick can precede capture. In `main.rs`, `ring_show` opens immediately, then the worker publishes to both a watch channel and `Ev::Captured`. `on_captured` only reorders a still-open, untouched menu of the same generation. `run_pick` waits for text if needed. Cancelling manual input or refusing a new destination ends the request.

1. [actions.rs](../src/crates/orbit-core/src/actions.rs) builds visible actions and sub-options. [kind.rs](../src/crates/orbit-core/src/kind.rs) classifies text. Screen tools branch to [screen_tool.rs](../src/crates/orbit-app/src/screen_tool.rs). User-defined website, program and shortcut actions call native services directly.
2. [settings.rs](../src/crates/orbit-core/src/settings.rs) resolves per-action overrides and global defaults. `build_provider` selects Gemini, Anthropic, OpenAI, Ollama or `OpenAi::compatible` for Custom. [destination.rs](../src/crates/orbit-core/src/destination.rs) supplies the host label. `destination_ok` handles ordinary destination confirmation for actions, follow-ups and voice answers. Text actions, follow-ups, Chat and Companion can also require a one-time review. Speech and computer control retain separate consent paths.
3. [prompts.rs](../src/crates/orbit-core/src/prompts.rs) builds the request. Optional [context](../src/crates/orbit-core/src/context.rs) adds app and title. [stream.rs](../src/crates/orbit-providers/src/stream.rs) buffers bytes across chunks for SSE or Ollama line-delimited JSON. `orbit_providers::complete` accumulates deltas, retries eligible streaming errors once without streaming and waits 2 s then 5 s on `Busy`. `run_follow_up` calls the adapter directly without that wrapper.
4. `Shared` keeps distinct cancellation tokens for the result card, chat and companion. Jobs return `Ev` through `EventLoopProxy`. `LastRun` holds follow-up state in memory. A successful selection result can be replaced. Manual and OCR input cannot. Opt-in action history is separate from chat.

### Privacy review and dispatch

[Privacy rules](../src/crates/orbit-core/src/privacy.rs) bind the preview and outbound request to one `Prepared` value. Standard keeps ordinary prompts. Remote review includes LAN destinations, while Always also covers loopback. Manual review applies once. App exclusions suppress automatic context and Companion capture independently of menu profiles. Explicit full-display sharing can still include excluded windows and requires confirmation when exclusions exist.

[Pending::authorize_with](../src/crates/orbit-app/src/pipeline.rs) waits for the review ID and omission choices from the [result card](../src/ui/result-popup/result.html). Rust applies `Prepared::restricted`, checks cancellation and reloads settings. Changes can require another review or block a conversation destination change. A one-time Send leaves saved approvals unchanged. Retries reuse the filtered request. [Provider clients](../src/crates/orbit-providers/src/lib.rs) disable automatic redirects so a server cannot silently move an approved request to another endpoint. This policy also applies to calls sharing that client, including voice.

[Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs) handles privacy choices and revocation. The [store](../src/crates/orbit-app/src/store.rs) keeps approvals separate from history. Invalid settings require explicit recovery before overwriting the file.

### Chat destinations and model switching

[Chat](../src/ui/chat/chat.html) receives provider, host, port, local/remote status, model, override state and an opaque destination ID on open and after a successful settings save. [Conversation routing](../src/crates/orbit-core/src/chat_route.rs) keeps each session's choice in memory, separating endpoint identity (provider, scheme, host, port and Custom base path) from model ID. Global defaults, per-action overrides, Smart Context Profiles, Companion, voice and computer control remain independent.

The [Chat model catalog](../src/crates/orbit-app/src/chat_models.rs) reads local settings and key presence on picker open without network calls or downloads. Only an explicit refresh queries configured Ollama or Custom model endpoints, discarding stale or out-of-order responses and never exposing secrets or private URL paths over IPC. Switching is disabled during streaming, dictation and pending review.

Send echoes the displayed information. [Native IPC](../src/crates/orbit-app/src/main.rs) binds each turn ID, accepted selection and cancellation token, comparing displayed state against current settings and the conversation's origin. [The worker](../src/crates/orbit-app/src/pipeline.rs) revalidates credentials, endpoint availability, host approvals and unsupported attachments before dispatch without falling back from an unavailable explicit selection. Passive destination changes from Settings still block history reuse until New chat or a return to the original destination. Explicit destination switches in the Chat picker warn on local-to-remote transitions, default to empty context (holding prior turns, attachments and cached app/title metadata back), keep per-destination history separate across A → B → A switches, and enforce a mandatory one-time Privacy Center transfer review before prior messages or attachments cross a boundary. [Companion](../src/crates/orbit-app/src/companion_win.rs) keeps its own destination and resets unrelated Chat overrides on Continue in chat. Disabling context sharing clears both cached app/title notes. Request construction checks the setting again. Window images and explicit screen attachments have separate controls.

## Window and IPC lifecycle

[main.rs](../src/crates/orbit-app/src/main.rs) installs the panic hook, claims the single instance, starts Tokio, builds the Tao loop and tray, and queues warm-up and startup. A second ordinary launch signals the existing process. A worker posts ticks while needed. Window state, hotkeys, Esc ownership and dispatch live on the event thread. Capture and blocking native calls use workers.

[overlay.rs](../src/crates/orbit-app/src/overlay.rs), [chat_win.rs](../src/crates/orbit-app/src/chat_win.rs) and [settings_win.rs](../src/crates/orbit-app/src/settings_win.rs) reuse a Wry web context. [platform.rs](../src/crates/orbit-app/src/platform.rs) selects WebView2 or GTK 3 and WebKitGTK. Overlays preserve source focus. Settings, full chat and explicit text entry need keyboard focus.

- [bridge.js](../src/ui/bridge.js) exposes `window.orbit`. It posts JSON with `ch`, `a` and optional request `id`. Rust tags the message by window in `Ev::Ipc`. Handlers validate it and use `__resolve` for replies or `__emit` for events. Check both sides when changing names, arguments or lifecycle.
- Ordinary pages restrict navigation to `about:` and `data:`, deny new windows and deny permission requests. [voice.rs](../src/crates/orbit-app/src/voice.rs) hosts the hidden recorder on a separate secure origin with [rec-bridge.js](../src/ui/rec-bridge.js) and a microphone exception.
- [i18n.rs](../src/crates/orbit-core/src/i18n.rs) loads [translation tables](../data/i18n/) with English keys, pattern substitutions and Linux overrides. Arabic and Persian use RTL. [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs) embeds [src/ui/languages.json](../src/ui/languages.json) for translation targets.

## Where data and actions go

| User path | Processing and boundary |
|---|---|
| Full chat | [chat.html](../src/ui/chat/chat.html) supplies messages. [chat.rs](../src/crates/orbit-core/src/chat.rs) validates attachments, replaces older images and PDFs with filename notes, keeps text files and trims old pairs against a 60,000-character budget. `run_chat` reads the current provider on each send. [screen_share.rs](../src/crates/orbit-app/src/screen_share.rs) hides chat and offers a removable display PNG before sending. |
| Companion | [companion_win.rs](../src/crates/orbit-app/src/companion_win.rs) remembers the target at panel open. App/title sharing, window visibility and automatic execution are independent opt-ins. Panel input is limited to 12 messages. When allowed, `companion_ask` adds a fresh PNG and optionally Windows UI Automation text to the latest turn. [Windows](../src/crates/orbit-win/src/shots.rs) and [X11](../src/crates/orbit-linux/src/shots.rs) read the target window directly. [shot.rs](../src/crates/orbit-core/src/shot.rs) crops, masks and shrinks to 1,600 px. Unverified targets, changed bounds, password focus, obstruction or Wayland suppress both files. Full-display sharing remains a separate chat action. |
| Panel actions | [companion.rs](../src/crates/orbit-core/src/companion.rs) parses pointing hints, suggested replies, commands and links. A native turn serial, cancellation token and target snapshot bind capture, send, reply and delayed actions. The bridge sends the original reply ID on clicks. Rust resolves the action from that turn and checks focus again before input. A frame only highlights. Insert pastes without Enter. Manual command typing leaves Enter to the user. Auto-run can open links or type and press Enter for commands outside the risk filter. This path is independent of the agent loop. |
| Screen tools | [region.rs](../src/crates/orbit-core/src/region.rs) maps the drag to pixels. Screenshot attempts a clipboard copy and optional save. Screen text uses local Windows OCR or Linux Tesseract and reopens the menu on recognized text. |
| Audio | [voice.rs](../src/crates/orbit-app/src/voice.rs) handles held keys and click-driven chat dictation. [hide_chat](../src/crates/orbit-app/src/chat_win.rs) cancels dictation before hiding the window. The page and recorder use separate attempt IDs to ignore late events. [stt.rs](../src/crates/orbit-providers/src/stt.rs) sends WAV to Gemini. [speech.rs](../src/crates/orbit-app/src/speech.rs) coordinates system speech, Gemini or OpenAI. Linux system speech uses [tts.rs](../src/crates/orbit-app/src/tts.rs). |
| Do it and computer control | [agent_run.rs](../src/crates/orbit-app/src/agent_run.rs) handles a recognized single-app request locally, even with control off. Longer tasks require control enabled. The agent starts with text, can request controls or screenshots, asks for plan approval and checks steps, cancellation and repetition. [agent.rs](../src/crates/orbit-core/src/agent.rs) defines limits including 25 actions, six steps per batch and 500 typed characters. |

### Control model adapters (1.8.0)

Computer control resolves its route independently of Chat and per-action settings via [control_model.rs](../src/crates/orbit-core/src/control_model.rs) and runs behind the `ControlModel` trait in [control.rs](../src/crates/orbit-agent/src/control.rs). `BoundControl` pins the starting route. [The host](../src/crates/orbit-app/src/agent_run.rs) checks the route and key before each model step and desktop action. Changing the active route or updating its key in Settings cancels pending work. Changes to unrelated providers leave the run intact. Requests never follow redirects.

| Provider | Default model | Screenshots | JSON mode | Destination | Key |
|---|---|---|---|---|---|
| Gemini | `gemini-flash-lite-latest` | Yes | `responseMimeType: application/json` | Remote | Required (`gemini`) |
| OpenAI | `gpt-6-luna` | Yes | `response_format: json_object` (`reasoning_effort: none` for `gpt-6*`) | Remote | Required (`openai`) |
| Anthropic | `claude-haiku-5-5` | Yes | Prompted JSON | Remote | Required (`anthropic`) |
| Ollama | `qwen3.5:4b` | Only if `/api/show` reports `vision` | `format: "json"` | Local (`127.0.0.1:11434`) | None |
| Custom | User-entered (`agentModel`) | No (`vision: false`) | Prompted JSON (`max_tokens`) | Host of `customUrl` | Optional (`custom`) |

The plan approval and focus-revalidation HUD in [agent.html](../src/ui/agent/agent.html) displays the destination label (`<provider> · <model> · <host>`, never credentials or private paths) and local/remote scope.

### MCP client and tool permissions (1.9.0)

[orbit-core/src/mcp.rs](../src/crates/orbit-core/src/mcp.rs) holds pure MCP rules: URL validation (rejecting embedded credentials, fragments and non-http(s) schemes), endpoint fingerprinting, per-server tool permissions (`deny` default, `ask`, `allow`), deterministic canonical JSON hashing, `ToolApprovalScope` token binding, untrusted description/result sanitization with secret redaction, and uncertain-timeout messaging. External-change tools (`read_only == false || destructive == true`) always require destination and argument preview even under `allow`.

[orbit-providers/src/mcp.rs](../src/crates/orbit-providers/src/mcp.rs) implements the Streamable HTTP client (`initialize`, `notifications/initialized`, paginated `tools/list`, single-shot `tools/call`, best-effort `DELETE`) over a dedicated client with redirects and retries disabled, supporting JSON and SSE replies with zero automatic retries on `tools/call`.

[orbit-app/src/mcp_host.rs](../src/crates/orbit-app/src/mcp_host.rs) manages runtime sessions, session/permission epochs, single-use approvals and in-flight cancellation. Settings → MCP manages servers, optional Bearer tokens (`mcp:<id>` in DPAPI or Secret Service, key presence only in IPC), discovery and revocation. Changing a server URL requires removing its saved token first and resets tool permissions. Chat's Tools drawer previews and runs permitted tools, discards late results after disconnect/revocation/timeout, displays uncertain outcomes without replay, and inserts untrusted output into the draft only on explicit click without auto-sending. Tool approvals stay independent of Computer control, host approvals and Companion auto-run.

### Chat tool calling (1.9.1–1.9.2)

Chat defaults to **Mention only**. A leading @ selects a permitted tool. Use @server-id::tool for duplicate names. With Composio search enabled, @gmail, @github, @calendar, @drive, @slack and @notion are shortcuts for toolkit searches. Use @composio:APP for other alphanumeric toolkit identifiers. Suggestions do not imply account authorization. App-scoped execution requires a prior search and every dispatched slug must match the selected app prefix. **Off** treats mentions as text and leaves manual tools available.

**Auto** snapshots the connected servers that have permitted tools. The model receives the filtered catalog with server-qualified names when multiple servers are present. Rust resolves the name to a discovered server and tool. An explicit mention narrows that turn. Opening another conversation, changing destination or losing the session or permission snapshot clears Auto. A newly connected server requires enabling Auto again.

In Chat → Tools, **Use this server for the next message** selects one connected server for one turn. The page sends only its ID and session and permission epochs alongside the normal Chat payload. Rust filters the catalog and checks the displayed route. After the usual privacy review, [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs) uses the approved request and the same provider for the entire turn. Ordinary Chat retains streaming. Voice and Companion receive no tool catalog.

[The tool loop](../src/crates/orbit-app/src/chat_tools.rs) uses a strict [JSON response protocol](../src/crates/orbit-core/src/mcp_chat.rs) over the existing text adapters. The model must follow JSON instructions. An invalid response, an unknown tool, a repeated call or a seventh call ends the loop. Only a permitted read-only first call under Allow can run directly. Composio dispatch and all calls after an external result require review. Denial or cancellation ends the turn. Check the server before resubmitting if an earlier action may have succeeded.

The server receives tool names and arguments. The model receives permitted tool definitions and sanitized results, which can contain private data. The intermediate exchanges stay in memory. The final answer can quote results and follows the existing history and Temporary Chat settings. The [loopback test](../src/crates/orbit-app/src/chat_tools/tests.rs) uses a simulated model and MCP server, including [Composio search](https://docs.composio.dev/toolkits/meta-tools/search_tools) and [execution](https://docs.composio.dev/toolkits/meta-tools/multi_execute_tool).

## Speech routing (OV-02, development branch)

The microphone shortcut and Chat dictation share a native preflight in [voice.rs](../src/crates/orbit-app/src/voice.rs). [Recognition policy](../src/crates/orbit-core/src/recognition.rs) resolves only the recognition preference. A single-use [Recognizer](../src/crates/orbit-app/src/recognizer.rs) owns one attempt and receives validated WAV bytes and its cancellation token. The engine returns text or an error through the existing attempt-ID guard. Dispatch never retries on another engine.

| Stage | Authority at operation start | If settings change |
| --- | --- | --- |
| Recognition | `sttProvider` and a stable `sttModelId`. Only the Gemini adapter can resolve a key. | A successful route change cancels active capture or transcription. Recheck before handing off audio. A cancelled request cannot recall bytes already sent. |
| Text | Chat dictation returns editable text. Voice questions snapshot the AI provider and model. Translation also honors action overrides. | A change of destination before or during selection capture cancels the request. Custom URL drift during credential lookup also aborts the old request. Check computer-control permission again before starting the existing Gemini agent. |
| Playback | `ttsProvider`, `voice` and `rate` form a separate playback snapshot carried through asynchronous events. | Changing the playback provider or effective translation destination cancels pending selection capture and manual input for the shortcut. Already captured text keeps its original route. Disabling automatic read-aloud suppresses pending answers. |

Voice commands that refer to a selection and both read-aloud shortcuts check the effective destinations before and after reading the foreground selection. A successful Settings save invalidates affected pending captures even if the user switches back. A cancelled capture discards its text and skips the paste box.

Automatic answer playback requires permission at the start of the voice command. Turning it off or changing the playback provider revokes permission for pending answers, including those already queued on the UI thread. Turning it back on applies to new commands only. The UI checks the original permission and current provider before starting playback. A silent answer can still appear on the result card.

Only Gemini STT is implemented. The native readiness source reports a missing local model. File readiness is reported separately in the catalog. Even a simulated ready state cannot instantiate a local adapter today. The settings bridge passes an opaque ID and native status, never model paths or keys. Legacy settings without either STT field retain Gemini. Invalid recognition data blocks recording until explicitly corrected. If the rest of the settings file is valid, unrelated saves preserve both STT fields exactly as stored, including absent fields. Users can still turn off history and preview a playback voice.

A future fully local command needs a local recognizer, a local command handler or local language model, and local playback if enabled. The existing computer-control agent still uses Gemini. Selecting local recognition alone makes no claim about downstream privacy.

## Speech model management (OV-03) and local recognition (OV-04)

[Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs) accepts an action, model ID and version. The [compiled catalog](../src/crates/orbit-app/src/model_catalog.rs) owns file names, HTTPS URLs and digests, starting with the OV-01 approved `whisper-small-q5-1` (`ggml-small-q5_1.bin`, MIT, 181.3 MiB). Only Download and Retry can start a request. A separate client rejects redirects and enforces each byte count while streaming. The UI shows the origin and the additional payload space needed to stage the complete bundle. Existing files and filesystem overhead consume separate space.

[Storage](../src/crates/orbit-app/src/model_store.rs) uses `speech-models/<id>` beneath the installed or portable data directory. A lock serializes mutations. A worker syncs the inactive slot, checks lengths and SHA-256 digests, then replaces the active marker by same-directory rename. Interrupted staging stays inactive and retry reclaims the slot. Scans verify the published files again. Links and Windows junctions are rejected. This assumes other processes cannot maliciously swap directory entries during an operation.

The UI thread checks current preferences and voice activity before removal. A blocking worker removes files and scans the store again. Settings reads during removal wait for that scan. Removing the selected bundle without a replacement requires confirmation and leaves the Local preference unchanged. If cleanup leaves a slot or pending marker without an active marker, the scan reports Damaged so the user can retry Remove.

Native Settings IPC and asynchronous replies carry the window generation. Reopening Settings can reuse a request ID without consuming an old reply. Each completed download or removal advances the store revision, including failed or cancelled attempts. Settings repeats a stale read and rejects an action based on a stale scan. The download worker distinguishes cancellation from installation failure, including when Cancel arrives late. Before loading local weights, [recognizer.rs](../src/crates/orbit-app/src/recognizer.rs) decodes and resamples PCM16 WAV in [orbit-core::voice](../src/crates/orbit-core/src/voice.rs), applies a pure-Rust silence energy gate, verifies SHA-256 and holds a shared `ModelLease` lock through `whisper.cpp` CPU inference on a serialized blocking worker with cancellation abort callbacks.

When Settings reopens during installation, it polls `settings-speech-model-status` every five seconds. The channel takes no arguments. During a download or removal it reports only that the store is busy. Once idle, a worker verifies the files and returns readiness by model ID. Polling never reads credentials, history or the settings file. Selecting a model refreshes the list from the action reply.

## Voice Companion

[companion_voice.rs](../src/crates/orbit-app/src/companion_voice.rs) translates panel commands, recorder events, recognition results, chat replies and playback acknowledgements into [session events](../src/crates/orbit-core/src/companion/voice_session.rs) on the Tao thread. One preview token binds the panel to three routes. Changes invalidate the token. Only the recorder can request microphone access. Each capture uses a fresh string ID, separate from numeric push-to-talk attempts. The recorder closes its tracks after 500 ms of silence and waits for the matching host request before sending a WAV. Each turn has a 30-second recording limit.

The voice chat pipeline keeps at most five previous completed pairs in memory and sends no window data, files or typed history. Recognition and chat workers use cancellation tokens. Playback must finish or acknowledge cancellation before continuous capture restarts. System speech and cloud audio use the same job ID checks. A session ends on errors without provider fallback.

## Smarter Computer Use (1.7.0)

The pure agent rules in [orbit-core/src/agent.rs](../src/crates/orbit-core/src/agent.rs) define `ControlSnapshot`, moved-target reconciliation (`reconcile_target` with `MOVE_TOLERANCE_PX`), privacy exclusion guards (`guard_with_exclusions`), post-action verification (`verify_step`), safe step summaries (never exposing raw typed text), side-effect deduplication keys (`side_effect_key`), confirmed-step reporting (`format_with_last_confirmed`) and progress snapshots (`AgentProgress`).

[run_agent_with_control](../src/crates/orbit-agent/src/run.rs) coordinates pause/resume via `PauseControl` / `PauseReceiver` (`tokio::sync::watch`), checks foreground readability and Privacy exclusions before every observation and step, prefers accessibility controls (`controls_snapshot`) over screenshots, enforces `capture_allowed()` before falling back to `shoot()`, and checks for foreground changes when control resumes. Confirmed steps are marked verified in history; stalled windows, moved targets and failed steps recheck state within existing limits (`MAX_STEPS = 25`, `MAX_REPEATS = 3`) with fresh approval for repeated text, app launches and URLs.

Platform layers mirror `controls`, `focused_info` and `verify_typed` across [orbit-win/src/uia.rs](../src/crates/orbit-win/src/uia.rs) and [orbit-linux/src/uia.rs](../src/crates/orbit-linux/src/uia.rs) (plus `foreground_hung` in `input.rs`). Only Windows reports a hung foreground window directly. Both `verify_typed` implementations check password status before reading any text and return only a boolean containment result so field contents never leave the accessibility helper. In [agent_run.rs](../src/crates/orbit-app/src/agent_run.rs), `settle_for(max, false)` polls accessibility stability without taking screenshots. The [HUD](../src/ui/agent/agent.html) is non-activating and interactive (Pause, Resume, Continue, Cancel, plus temporary `Control+Alt+P` and `Esc`), and `ClickThroughGuard` temporarily enables click-through only during pointer glide and click execution.

## Native services and storage

| Concern | Windows | Linux |
|---|---|---|
| Selection | [UI Automation then clipboard fallback](../src/crates/orbit-win/src/capture.rs) | [PRIMARY when appropriate, copy fallback and terminal handling](../src/crates/orbit-linux/src/capture.rs) |
| Input | [Win32 input](../src/crates/orbit-win/src/input.rs) and global hotkeys | [X11 input](../src/crates/orbit-linux/src/input.rs), [GNOME shortcuts](../src/crates/orbit-linux/src/gnome.rs), [Mutter remote input](../src/crates/orbit-linux/src/remote.rs) and [XWayland handling](../src/crates/orbit-linux/src/wayland.rs) |
| Settings root | [`%APPDATA%\orbit-rs`](../src/crates/orbit-win/src/paths.rs) | [`$XDG_CONFIG_HOME/orbit-rs` or `~/.config/orbit-rs`](../src/crates/orbit-linux/src/paths.rs) |
| Stored keys | [Per-user DPAPI in secrets.json and legacy read support](../src/crates/orbit-win/src/secrets.rs) | [Secret Service, service orbit-rs and provider account](../src/crates/orbit-linux/src/secrets.rs) |

[Store](../src/crates/orbit-app/src/store.rs) prefers `ORBIT_RS_DATA`, then Windows portable `data` beside an executable with `portable.txt`, then the settings root. Non-portable reads can fall back to the sibling legacy `orbit` folder under the roaming root. `Store::key` checks `ORBIT_API_KEY`, then `<PROVIDER>_API_KEY`, then platform storage. The normal web profile uses `sys::paths::local()/orbit-rs/webview` or portable `data/webview`.

### Settings compatibility and recovery

- [Store](../src/crates/orbit-app/src/store.rs) reads UTF-8 with or without a BOM. Only a missing local file permits a legacy settings read. Writes target the local folder only. [Migration](../src/crates/orbit-core/src/settings.rs) fills missing fields and tries shortcut fallbacks. If parsing or migration fails, loading can use defaults but saving refuses to overwrite the unrecognized document.
- A Settings page patch updates known fields on the current configuration. Width and height, and the two companion coordinates, each change as a pair. Unknown fields come from disk only. Custom actions retain extra fields by ID, even when reordered. Deleting an action drops its extras. Resetting a built-in override removes known values and keeps its extra fields.
- [Context profiles](../src/crates/orbit-core/src/profiles.rs) default to disabled. Partial saves can change `enabled` or replace the `profiles` list independently. Unknown profile fields follow stable IDs. Deleting a custom action removes references to it and drops profiles left with no IDs. The pure resolver uses the caller's current [ring actions](../src/crates/orbit-core/src/actions.rs), preserving labels, icons and children. The existing routing and prompt lookup still use action IDs.
- On menu open, [profile lookup](../src/crates/orbit-app/src/profile_lookup.rs) skips disabled or unassigned configurations. A single worker checks two foreground samples. The UI waits up to 25 ms for a consistent, accessible program. If a previous worker is still busy, the next opening immediately uses no match. Each opening has its own receiver. Only a matching profile ID is retained until dismissal.
- [RingState::prepare](../src/crates/orbit-app/src/main.rs) resolves that ID against the same settings snapshot before sizing and showing the menu. A visible profile keeps its order through OCR and delayed capture. A missing or empty match restores global ordering. Screen tools appear only outside the OCR result menu. Capture still supplies text to the chosen action.
- The [Profiles editor](../src/ui/settings/settings.html) keeps a separate draft. Save sends only `contextProfiles` through [Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs). Successful saves return the validated profiles so Cancel can restore the latest saved state, including action deletions from other tabs. Duplication copies ordered IDs and leaves app assignments with the original. The running-app picker requests program names on demand from [Windows](../src/crates/orbit-win/src/input.rs) or [Linux](../src/crates/orbit-linux/src/input.rs). The list can be incomplete when native services are unavailable or slow. Manual entry remains available.
- [Profile templates](../src/crates/orbit-core/src/profiles.rs) contain English name keys and built-in action IDs. Settings localizes the names when loading the page. Selecting a template copies its order into a new, unassigned draft. Save stores an ordinary profile, so later template or language changes leave the user's chosen name and order intact.
- **Execution and consent.** Matching and preparing the menu do not call a provider or grant approvals. [Menu selection](../src/crates/orbit-app/src/main.rs) passes an action ID to [`run_pick`](../src/crates/orbit-app/src/pipeline.rs). Website, program and key actions dispatch locally. For text actions, routing still comes from the action and global settings. The destination check uses the [host and port](../src/crates/orbit-core/src/destination.rs), and only `share_context` enables the foreground note. The [approval store](../src/crates/orbit-app/src/store.rs) is separate from profile assignments.
- [Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs) reserves new shortcuts while keeping existing registrations. The store syncs a new UTF-8 file without a BOM in the same directory, then renames it over `settings.json`. A collision or write failure releases only new registrations. Restart ignores leftover temporary files. Only after replacement does Orbit retire old bindings, switch roles and apply theme, mouse, voice and installed-build autostart settings. OS autostart requests remain best effort.

### Other local data

[ChatSaves](../src/crates/orbit-app/src/chat_saves.rs) holds sanitized completed pairs separately from the page transcript. The event loop matches the turn ID and checks Stop before committing a transfer or appending the approved question and answer. A successful transfer starts a new saved record. Clearing history, deleting the active record or disabling saving invalidates that conversation for subsequent saves. Temporary sessions never stage a save.

Chat binds cached foreground context to the destination at capture time. The page associates pending files with their source route and screen captures with a request ID and session. An empty-context switch starts a new context even when returning to an earlier destination. Reviewed file-only turns can retain a filename note without replaying the attachment.

`approved-destinations.json` stores host approvals. [History](../src/crates/orbit-core/src/history.rs) (`history.json`) is plain local JSON for action results, off by default and capped at 200 entries on insertion; reads and an hourly worker prune entries older than seven days. [Conversation history](../src/crates/orbit-core/src/chat_history.rs) (`chat-history.json`) is a separate opt-in local store for full Chat text, off by default, written atomically (with `0o600` permissions on Unix), fail-closed on unreadable files, capped at 100 conversations with configurable retention (`7`, `30`, `90` days or manual, keeping pinned chats until deleted). It strips raw attachments, screenshots, audio and API credentials, stores only a SHA-256 destination fingerprint so resumed chats enforce 1.3.0 transfer boundaries without persisting private Custom URL paths, and is always bypassed by Temporary Chat. [Crash logging](../src/crates/orbit-core/src/crash.rs) truncates panic messages. Treat diagnostics as private.

The [updater](../src/crates/orbit-app/src/updater.rs) retains upstream machinery behind `UPDATES_ENABLED = false`. The [release workflow](../.github/workflows/release.yml) publishes packages independently. See [development](DEVELOPMENT.md#release-process).
