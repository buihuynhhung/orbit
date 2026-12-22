# Proposed engineering roadmap

These are review recommendations for the [audited snapshot](PROJECT_STATUS.md). No item represents an approved feature, scheduled release or completed fix. The [original roadmap](../documentation/08-roadmap.md) tracks the Rust port. Keep its historical phases intact. Record accepted behavior changes in [scope section 1.5](../documentation/01-vision-and-scope.md) and update the [parity ledger](../documentation/02-feature-parity-spec.md) with evidence.

## P0 · Address before the next release

### 1. Restrict companion capture to the authorized window

**Why.** [window_shot](../src/crates/orbit-core/src/shot.rs) uses the first display when bounds are missing. [companion_ask](../src/crates/orbit-app/src/companion_win.rs) reuses the password decision from panel open. The documented Wayland fallback can exceed what a user expects from a window toggle.

**Scope.** Revalidate the intended window and password state on every turn. Suppress attachments when the target, visible area or authorization is uncertain. Keep full-display sharing a separate explicit action. Align the notice and the old fallback test with the agreed behavior.

**Acceptance.** Synthetic tests cover missing, minimized, obscured and switched targets, newly focused passwords, disabled sharing and a dismissed chip. The mock receives no window image or text in those cases. A valid target sends only its authorized area, with the companion masked. Verify the refusal path on Windows and GNOME Wayland.

### 2. Bind companion replies and actions to one turn

**Why.** [Panel capture and completion](../src/crates/orbit-app/src/companion_win.rs) span asynchronous work. [run_chat](../src/crates/orbit-app/src/pipeline.rs) starts cancellation tracking after capture. The active target can change while work is pending.

**Scope.** Carry a turn identifier and target through capture, send, response and [bridge actions](../src/ui/bridge.js). Invalidate pending work on Stop, close, New or target change. Reject unknown handles and recheck focus before native input. Preserve explicit insertion and existing auto-run restrictions.

**Acceptance.** Delay capture and replies in tests. Stop before send produces no request. Closing and reopening over another app causes no stale typing, URL opening, paste or highlight. Unknown or blocked targets receive no input. A current reply inserts only on a click and never adds Enter. Test with fake input sinks.

### 3. Stop dictation when chat becomes hidden

**Why.** [Chat dispatch](../src/crates/orbit-app/src/main.rs) and [screen capture](../src/crates/orbit-app/src/screen_share.rs) can hide chat outside the explicit close handler. [Voice deadlines](../src/crates/orbit-app/src/voice.rs) can still end a recording by requesting transcription.

**Scope.** Audit every hide and close path. Cancel active dictation or prevent conflicting actions while recording. Keep the page and Rust recording state synchronized.

**Acceptance.** Use a synthetic recorder and transcription stub. Exercise Alt+Q, close, Esc, New chat, Do it and Show my screen during startup and recording. No hidden recording survives, no cancelled audio reaches transcription and reopening starts idle. Explicit Stop still transcribes exactly once.

### 4. Restore a reliable provider test gate

**Why.** The [Windows runs](PROJECT_STATUS.md#reproducing-the-failures) failed on different local fixtures, including repeated failures in OpenAI and TTS error mapping. This blocks confidence in the release check.

**Scope.** Reproduce with loopback enabled. Compare [serve and serve_capture](../src/crates/orbit-providers/src/testutil.rs), request completeness and socket shutdown. Separate transport issues from adapter behavior before choosing a fix. Keep split-chunk, cancellation, HTTP status and empty-body assertions.

**Acceptance.** Both named tests pass in isolation. Five consecutive default-parallel runs and five serial runs of `orbit-providers` pass on Windows and Linux without live keys or extra retries. Full workspace gates pass on controlled runners. Record toolchains and counts.

## P1 · Improve reliability and release evidence

### 5. Protect clipboard contents and report actual outcomes

**Why.** [Windows capture](../src/crates/orbit-win/src/capture.rs) can proceed after an empty snapshot. [Screenshot handling](../src/crates/orbit-app/src/screen_tool.rs) discards copy failure.

**Scope.** Distinguish an empty clipboard from an unreadable snapshot, guard restoration against newer clipboard contents and report copy and save outcomes independently. Cover [Linux selection limits](../src/crates/orbit-linux/src/xsel.rs).

**Acceptance.** Tests cover lock failure, unsupported formats, concurrent copy and all four copy/save outcomes. Failed snapshots leave existing data intact. A failed copy never reports success. Demonstrate plain and rich text restoration in a disposable session on each OS.

### 6. Make settings saves recoverable

**Why.** [Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs) applies effects before [disk writes](../src/crates/orbit-app/src/store.rs). [Typed migration](../src/crates/orbit-core/src/settings.rs) can discard fields unknown to an older build.

**Scope.** Define an explicit compatibility policy, preserve unrelated fields, stage writes and restore prior runtime state on failure. Cover hotkeys, theme and autostart.

**Acceptance.** A late shortcut collision and a failed file write leave the old file and bindings usable. Round trips retain unknown fields, popup geometry and companion position. Tests cover BOM input, old files and restart after interruption.

### 7. Require evidence from both platforms before publishing

**Why.** [Release jobs](../.github/workflows/release.yml) can publish independently of [Windows](../.github/workflows/windows.yml) and [Linux](../.github/workflows/linux.yml) checks. Existing [parity results](../results/linux-parity/) predate the fork's panel behavior.

**Scope.** Gate publication on passing checks for the release source, verify packaged versions and checksums, and document recovery after a tag-only failure. Refresh FK-07–10 and Wayland F-70–75 evidence on isolated desktops.

**Acceptance.** A non-publishing workflow test shows either OS failure prevents publication. Verify two Windows and ten Linux artifacts, matching version and checksums, and record install/upgrade results. Each reviewed parity row links to a dated check or states its remaining limitation.

### 8. Keep privacy notices and actual destinations in sync

**Why.** The [first-run notice](../src/crates/orbit-core/src/first_run.rs) describes upstream behavior. The [chat header](../src/ui/chat/chat.html) and [request builder](../src/crates/orbit-app/src/pipeline.rs) read provider information at different times.

**Scope.** Correct the first-run text and translations. Refresh the provider label and check the current sharing setting before sending. Decide how existing chat history should be handled when switching destinations.

**Acceptance.** A fresh profile shows accurate update and history defaults. Switch between two loopback mocks with chat open. The displayed destination matches the receiver before Send, and a disabled context setting prevents cached app and title data from being attached. Test the agreed history policy and translated notices.

## P2 · Measure and maintain

### 9. Rebaseline desktop latency and rendering

**Why.** [Earlier measurements](../results/benchmarks.md) show a GNOME Wayland shortcut delay. [GNOME bindings](../src/crates/orbit-linux/src/gnome.rs) and the first-destination card in [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs) affect what the [measurement scripts](../scripts/parity/) exercise.

**Scope.** Measure the same revision on Windows, X11 and GNOME Wayland. Separate first approval from repeat timings. Include RTL, fractional scaling and multiple monitors. Defer shortcut redesign until the current bottleneck is measured.

**Acceptance.** Report hardware, session, scale, sample count, median and tail latency for cold start, shortcut-to-ring and action-to-request. Include sanitized visual comparisons and a decision on whether to investigate the shortcut implementation.

### 10. Detect documentation and localization drift

**Why.** [Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs) embeds one of two language lists. Historical [testing plans](../documentation/07-testing-and-parity.md) describe assets absent from this checkout.

**Scope.** Check local Markdown links, language-list equality, translated placeholders and the documented workspace commands. Keep historical plans identified as such.

**Acceptance.** A read-only check passes on the reconciled tree and fails on a broken link, divergent target list or removed placeholder in a fixture. It requires no desktop, keys or release permissions.
