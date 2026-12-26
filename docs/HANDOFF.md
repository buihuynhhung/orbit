# Orbit Companion — Engineering Handoff (Post-1.3.0 & 1.4.0)

This document summarizes the verified state of the Orbit Companion repository after completing **1.3.0 — Model Freedom** and **1.4.0 — Conversation History**, to hand off cleanly into **1.5.0 — Offline Voice**.

---

## 1.4.1 patch handoff

The release history below describes 1.4.0. See [project status](PROJECT_STATUS.md) for the patch checks and remaining desktop coverage.

For Chat fixes, start with [native save eligibility](../src/crates/orbit-app/src/chat_saves.rs), then trace `Ev::ChatCompleted` through [main.rs](../src/crates/orbit-app/src/main.rs). Use [chat privacy tests](../tests/chat-privacy.cjs) for destination changes and [history tests](../tests/chat-history.cjs) for Resume and Temporary Chat. Preserve the panel origin when continuing in Chat. A page reset during import must not issue a second native New command.

## 1. Current Version & Git State

- **Latest published release on `main`:** `v1.4.0` — commit `5f8066e` (`Released: version 1.4.0 (built from 1ebecba). Tag v1.4.0, installers for Windows and Linux.`)
- **Recent release lineage on `origin/main`:**
  - `8842a03` (`tag: v1.3.0`) — Released `1.3.0` from PR #32 merge `4e15c0b` (branch `codex/model-freedom-1.3.0`, commit `8856b39`).
  - `b7046dd` — Merged PR #33 (`codex/docs-site-1.3.0`, commit `caa613e`, 3 READMEs + 4 website pages for 1.3.0).
  - `1ebecba` — Merged PR #34 (`codex/conversation-history-1.4.0`, commit `c8dbec3`, CH-01 through CH-06).
  - `5f8066e` (`tag: v1.4.0`) — Released `1.4.0` via GitHub Actions `release` workflow (`51889653778`).
  - `8bd565e` (`origin/main`) — Merged PR #35 (`codex/docs-site-1.4.0`, commit `faf3267`, 3 READMEs + 4 website pages for 1.4.0).
- **Note on local `main`:** Local `main` in this checkout may still sit behind `origin/main`. Always branch new work from `origin/main` after `git fetch origin --tags`.

---

## 2. Features Implemented in 1.3.0 & 1.4.0

### 1.3.0 — Model Freedom (AI Model Switcher, MS-01 to MS-06)

- **In-memory Chat routing (`orbit-core/src/chat_route.rs`):** Separates endpoint identity (`EndpointKey`: provider, scheme, host, port, private `base_path`) from model ID; distinguishes `FollowSettings` from `Explicit` per-conversation overrides; preserves global defaults, per-action overrides, Smart Context Profiles, Companion, voice, and computer control.
- **Rust-owned provider/model catalog (`orbit-app/src/chat_models.rs`):** Local-only snapshot on picker open (using settings + key presence, zero network calls or downloads); explicit `chat-models-refresh` queries Ollama or Custom endpoints with generation tracking to discard stale/out-of-order responses; opaque `p:<sha256>` provider tokens keep credentials and private Custom URL paths out of IPC.
- **Chat header selector & feedback (`src/ui/chat/chat.html`, `main.rs`, `bridge.js`):** Displays effective model, provider, host, port, local/remote scope, and `Default` / `Custom choice` badge; supports manual model entry, Refresh models, Use default, Esc-first dismissal preserving draft/attachments/scroll/selection/focus, and disables switching during streaming, dictation, and pending review.
- **Turn binding, cancellation & recovery (`pipeline.rs`, `main.rs`, `companion_win.rs`):** Binds turn ID, accepted selection, approved content, and cancellation token; rechecks credentials, endpoint availability, and host approvals before dispatch without silently falling back from an unavailable explicit selection; drops late events after Stop/New; resets unrelated Chat overrides on Companion `Continue in chat`.
- **Destination changes & reviewed transfers (`privacy.rs`, `pipeline.rs`, `chat.html`, `result.html`):** Warns before local-to-remote switching; defaults to empty context (holding prior turns, attachments, and cached app/title metadata back); maintains per-destination history separation across `A -> B -> A` switches; enforces a mandatory one-time Privacy Center transfer review (`Prepared::chat_transfer`) before prior turns or attachments cross a destination boundary; blocks unsupported PDF attachments on Ollama.

### 1.4.0 — Conversation History & Temporary Chat (CH-01 to CH-06)

- **Scope & F-42 opt-in exception:** Recorded in `documentation/01-vision-and-scope.md` §1.5 and `documentation/02-feature-parity-spec.md`. Persistence remains **off by default** for fresh installs and 1.3.x upgrades.
- **Pure core schema & sanitization (`orbit-core/src/chat_history.rs`):** `ChatHistoryDocument` (`version = 1`), `SavedConversation`, `SavedMessage`, `SavedOrigin`, `ConversationSummary`, pin-first sorting, retention pruning (`7`, `30`, `90` days or `0` = until deleted; pinned chats exempt from expiry; max 100 conversations evicting oldest unpinned first), case-insensitive search, rename, delete, and fail-closed `parse_document`. Strips all raw attachment bytes (`Image`/`Pdf`/`Text` bodies), screenshots, audio, and credentials, retaining only sanitized filename notes.
- **Destination fingerprinting (`orbit-core/src/chat_route.rs`):** `EndpointKey::fingerprint()` uses a pure-Rust FIPS 180-4 SHA-256 (`ep:<64-hex>`) over `(provider, scheme, host, port, base_path)` so resumed chats enforce 1.3.0 destination boundaries (including distinct Custom paths on the same host) across restarts without persisting plaintext private URL paths.
- **Atomic separate storage & Settings (`store.rs`, `settings.rs`, `settings_ipc.rs`, `settings.html`):** Stored in `chat-history.json` (strictly separate from action `history.json`), written atomically via `replace_json_with_mode` (staged temp file + `sync_all` + `rename`, `0o600` on Unix), removed when empty, fail-closed on corrupt files. Settings → History separates **Conversation history** (`chatHistory`, `chatHistoryRetentionDays`, Clear saved chats, explicit off-state explanation) from **Action history**.
- **Chat lifecycle, Temporary Chat & UI (`main.rs`, `chat.html`, `bridge.js`):** Non-retroactive persistence when newly enabled; `chat-temp` / **Temporary** chat always bypasses storage even when history is enabled; atomic save only after valid completed `chat-done` turns with recoverable error reporting (`chat-history-error`); **Saved chats** drawer supports search, zero-request Resume, inline Rename, Pin/Unpin, Delete, Clear saved chats, Esc-first dismissal, busy-state gating, and RTL-safe CSS across all 8 languages.

---

## 3. Architectural Decisions & Rationale

1. **Zero new Cargo dependencies:** `orbit-core/src/chat_history.rs` implements a compact pure-Rust SHA-256 (`sha256_hex`, verified against NIST test vectors) rather than adding `sha2` to `orbit-core`, keeping `Cargo.lock` completely unchanged across 1.3.0 and 1.4.0.
2. **Plain atomic JSON (`chat-history.json`) with strict permissions (`0o600` on Unix) instead of keyring/DPAPI blob encryption:** Avoids Linux Secret Service item-size/daemon limits and keeps Windows portable installs self-contained, while guaranteeing no raw media, audio, credentials, or private Custom URL paths are ever written.
3. **Metadata stripping in `accept_chat`:** `chat_info_payload` embeds `historyEnabled`, `temporary`, and `conversationId` in `chat-info` for the page, while `main.rs::strip_chat_meta` removes those three keys before destination comparison in `accept_chat` so toggling history in Settings never triggers a false destination-changed error.
4. **Compact single-line JSON for `data/i18n/*.json`:** Preserves the repository's existing single-line format to avoid multi-thousand-line diffs; exact key counts are enforced by unit tests in `orbit-core/src/i18n.rs` (`554 + linux` for Fr/Es/De/Ar, `573` for Fa/Zh).
5. **UI test compatibility (`classList.toggle`):** `tests/chat-dictation.cjs` mocks `classList` with `toggle` only (no `add`/`remove`). New Chat UI code uses `classList.toggle(cls, force)` consistently.

---

## 4. Key Files & Modules Changed (1.3.0 & 1.4.0)

- **Core (`src/crates/orbit-core/src/`):**
  - `chat_route.rs` *(new in 1.3.0, extended in 1.4.0)* — `EndpointKey`, `EndpointKey::fingerprint()`, `ChatSelection`, `ConversationState`.
  - `chat_history.rs` *(new in 1.4.0)* — schema, sanitization, retention pruning, search, rename, pin, delete, fail-closed parsing, SHA-256.
  - `privacy.rs` — `Route::resolve_for`, `TransferInfo`, `Prepared::chat_with_route`, `Prepared::chat_transfer`, `unsupported_chat_content`.
  - `settings.rs` — `chat_history` (`chatHistory`, default `false`) and `chat_history_retention_days` (`chatHistoryRetentionDays`, default `30`, valid `0|7|30|90`).
  - `i18n.rs` & `lib.rs` — exported new modules and updated exact locale table counts.
- **App (`src/crates/orbit-app/src/`):**
  - `chat_models.rs` *(new in 1.3.0)* — `ChatModelCatalog`, local snapshot, explicit refresh, generation counter.
  - `store.rs` — `replace_json_with_mode` (`0o600` on Unix) and `chat_history_*` atomic CRUD + Windows lock-failure and upgrade/leak-audit tests.
  - `pipeline.rs` — `chat_info_for`, `chat_info_for_selection`, `ChatDraft` explicit route & transfer review authorization, loopback tests.
  - `main.rs` — Chat IPC (`chat-models`, `chat-models-refresh`, `chat-select`, `chat-select-default`, `chat-new`, `chat-temp`, `chat-history-*`, `chat-send` transfer modes, `persist_completed_chat_turn`).
  - `settings_ipc.rs` & `companion_win.rs` — `settings-chat-history-clear`, `chatHistoryCount`/`chatHistoryError`, `chat_info_payload` sync, Companion handoff reset.
- **UI & Translations:**
  - `src/ui/bridge.js`, `src/ui/chat/chat.html`, `src/ui/result-popup/result.html`, `src/ui/settings/settings.html`.
  - `data/i18n/{ar,de,es,fa,fr,tr,zh}.json`.
- **Tests, Release & Docs:**
  - `tests/chat-history.cjs` *(new in 1.4.0)*, `tests/chat-privacy.cjs` *(extended in 1.3.0)*, `tests/test_release_workflow.py`.
  - `scripts/set_version.py` (automatic version floor set to `(1, 4, 0)`).
  - `documentation/01-vision-and-scope.md`, `documentation/02-feature-parity-spec.md`, `docs/ARCHITECTURE.md`, `docs/PROJECT_STATUS.md`, `docs/DEVELOPMENT.md`, `docs/ROADMAP.md`, `AGENTS.md`, plus 3 READMEs and 4 `src/site/` pages.

---

## 5. Dependencies & Configuration Changes

- **Cargo dependencies:** **None added or upgraded.** `git diff v1.2.0..v1.4.0 -- src/Cargo.lock src/Cargo.toml src/crates/*/Cargo.toml` confirms only the `orbit-app` and `orbit-setup` package versions changed (`1.2.0` → `1.4.0`).
- **New `settings.json` fields (backward-compatible, opt-in):**
  - `chatHistory`: `bool`, default `false`.
  - `chatHistoryRetentionDays`: `u16`, default `30`, allowed values `0 | 7 | 30 | 90`.
- **New local data file:** `chat-history.json` in `Store::dir` (created only when `chatHistory` is enabled and a non-temporary turn completes; deleted when cleared or emptied; never read from legacy `orbit` dir).
- **Unchanged invariants:** `UPDATES_ENABLED = false`, `approved-destinations.json` host scope, `history.json` action history format, DPAPI/Secret Service key storage, and install identifiers.

---

## 6. Build, Test & CI Results

- **Hosted GitHub Actions (1.4.0):**
  - PR #34 `windows` (`51888791830`, 7m15s): **success**
  - PR #34 `linux` (`51888791837`, 3m25s): **success**
  - `main` push `windows` (`51889653868`, 7m25s): **success**
  - `main` push `linux` (`51889653851`, 1m55s): **success**
  - `main` push `release` (`51889653778`, 6m31s): **success** (built and published `v1.4.0` at `5f8066e`)
- **Local Windows x64 (`x86_64-pc-windows-msvc`):**
  - `cargo fmt --all -- --check`: **PASS**
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`: **PASS** (1 pre-existing Windows manifest warning: `orbit-linux` unused `orbit-core`)
  - `cargo test --workspace --locked --no-fail-fast -- --skip the_real_screen_can_be_captured --skip the_foreground_app_can_be_read`: **PASS** (`orbit-app` 78/78, `orbit-core` full suite incl. `chat_history` & `i18n`, `orbit-providers` 55/55, `orbit-agent` 22/22, `orbit-win` 20/20; 1 `#[ignore]`, 2 desktop probes skipped)
  - `node --test tests/*.cjs`: **55/55 PASS** (10 files, incl. `tests/chat-history.cjs` 5/5 and `tests/chat-privacy.cjs` 10/10)
  - `python -B -m unittest discover -s tests -p "test_release*.py" -v`: **14/14 PASS** (`scripts/set_version.py --next auto` returns `1.4.0` from `1.3.x`, `1.4.1` after `v1.4.0`)
  - `cargo build --release --locked -p orbit-app` (2m11s) & `cargo build --release --locked -p orbit-setup` (9.70s): **PASS**

---

## 7. Known Issues, Technical Debt & Unverified Areas

- **Live disposable desktop verification still open (1.3.0 & 1.4.0):**
  - Native Windows 10/11, Linux X11, and GNOME Wayland manual runs have **not** been executed for the new UI surfaces: light/dark themes, Arabic/Persian RTL, narrow Chat windows, long model names, live streaming + Stop + New + reopen, Saved chats drawer interactions, Temporary Chat across real process restart, destination-change transfer review in native WebView2/WebKitGTK, and verifying `0o600` file permissions on Linux.
  - Because of this, parity rows remain `done` (not `verified`), and desktop-specific acceptance boxes in `docs/ROADMAP.md` remain unchecked.
- **Pre-existing build/environment quirks:**
  - `orbit-linux/Cargo.toml` triggers a Cargo unused-dependency warning for `orbit-core` when building on Windows (`orbit-linux/src/lib.rs` is Linux-only).
  - On Windows, loopback mock servers in tests must prefer IPv6 `[::1]:0` with IPv4 fallback and drain peer closure after `shutdown().await` to avoid transient error `10054` connection resets.
  - Full unfiltered `cargo test` includes two live desktop probes (`the_real_screen_can_be_captured`, `the_foreground_app_can_be_read`) and one `#[ignore]` interactive window test.
- **Deferred items (intentional):** Multiple saved Custom endpoints, automatic provider fallback, side-by-side model comparisons, and opt-in AI memory remain deferred.

---

## 8. Guidance & Caveats for 1.5.0 — Offline Voice

Before implementing **1.5.0 — Local speech recognition and playback** (`docs/ROADMAP.md` §15):

1. **Engine benchmark first (Vietnamese + English CPU fixtures):** Evaluate `whisper.cpp` vs `sherpa-onnx` on the same synthetic Vietnamese and English audio fixtures (CPU first, optional GPU second) and record WER/transcript quality, latency, RAM, binary size, and model download size on both Windows and Linux before committing to dependencies.
2. **Dependency & CI packaging impact:** Native C/C++ or ONNX bindings will affect Windows MSVC (`orbit-app` + `orbit-setup` embedding `orbit.exe`) and Linux `ubuntu-22.04` x64 + ARM64 (`scripts/linux-package.sh` AppImage/deb/rpm/tar.gz) builds. Keep `--locked` builds deterministic and verify both architectures in CI early.
3. **Strict offline & privacy guarantees:**
   - **No silent cloud fallback:** When a local speech model is missing, corrupt, or fails to load, surface a recoverable error and never route microphone audio to Gemini STT.
   - **Separate destinations:** Display speech destination (Local model vs Gemini STT / System vs cloud TTS) independently from the Chat LLM destination. Sending a local transcript to a remote Chat model must still obey 1.2.0/1.3.0 destination consent and preview rules.
   - **Safe model lifecycle:** Use staged atomic downloads with SHA-256 verification and cancellation; never load incomplete/corrupt files; prompt for replacement if the active model is deleted.
4. **Cancellation & microphone hygiene:** Preserve `voice.rs` attempt-ID isolation, `hide_chat` dictation cancellation, recorder-only microphone permission exception, and independent cancellation of recording vs playback (`speech.rs` / `tts.rs`).
5. **Process rules:** Record agreed behavior/UI changes in `documentation/01-vision-and-scope.md` §1.5 first; update all 7 `data/i18n/*.json` files in compact single-line JSON and adjust `orbit-core/src/i18n.rs` exact counts; keep `UPDATES_ENABLED = false`; add failing version tests in `tests/test_release_workflow.py` before bumping the `scripts/set_version.py` automatic floor to `(1, 5, 0)`.
