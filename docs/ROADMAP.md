# Engineering roadmap

The [project status](PROJECT_STATUS.md) records releases and test evidence through [v1.9.3](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.3). The next proposed milestone is [Orbit 2.0](#ring-first). The [original roadmap](../documentation/08-roadmap.md) tracks the Rust port. Keep its historical phases intact. Record accepted behavior changes in [scope section 1.5](../documentation/01-vision-and-scope.md) and update the [parity ledger](../documentation/02-feature-parity-spec.md) with evidence.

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

## Release sequence · 1.1.0 to 2.0.0

Each release targets one complete user workflow. Versions through 1.9.3 have shipped. Later versions are planning targets. Use the acceptance checks and linked evidence to track readiness. Reserve patch releases for fixes to shipped features.

| Version | Milestone | User outcome |
| --- | --- | --- |
| 1.1.0 | Smart Context | Configure a different action menu for each app. |
| 1.2.0 | Privacy & Control | Inspect and limit what leaves the device. |
| 1.3.0 | Model Freedom | Choose a model for the current chat. |
| 1.4.0 | Conversation History | Resume saved chats or keep a session temporary. |
| 1.4.1 | Chat privacy and history fixes | Keep destination changes and saved turns isolated. |
| 1.5.0 | Offline Voice | Dictate and listen offline, or select a cloud voice for playback. |
| 1.5.1 | Offline voice fixes | Use only system voices identified as local. |
| [1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0) | Voice Companion | Speak once or continue a conversation. Mute the microphone or interrupt a reply. |
| [1.7.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.7.0) | Smarter Computer Use | Review, pause and recover multi-step desktop tasks. |
| [1.8.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.8.0) | Multi-model Agent | Choose a control model independently of Chat and text actions. |
| [1.9.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.0) | MCP Integration | Run tools from Chat with separate permissions for each server and tool. |
| [1.9.1](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.1) | AI tool calling | Let the model choose tools on one server for one turn. |
| [1.9.2](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.2) | Automatic selection | Introduce automatic routing and explicit tool mentions. |
| [1.9.3](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.3) | MCP in Chat | Toggle MCP on or off and use @ to select a server for one message. |
| 2.0.0 | Ring-first | Select text and get help at the pointer while staying in the source app. |

## 1.1.0 · Smart Context

Ship the complete SCP-01 through SCP-06 workflow, including the editor, templates and validation. Use P1 #6 for settings recovery, #8 for destination rules and #7 for release checks. Privacy Center, model selection and conversation storage have separate milestones.

### 11. Smart Context Profiles

**Scope.** Let users associate an application with an ordered set of existing built-in and custom actions. Offer editable Coding, Writing and Messaging examples. Match the foreground application locally when the menu opens. Keep the global menu as the default. Reuse [action limits](../src/crates/orbit-core/src/actions.rs) and [settings validation](../src/crates/orbit-core/src/settings.rs).

**Acceptance**

- [ ] Assign different profiles to an editor and a messenger. Switch between them and verify the next menu shows the configured actions in order. Editing one profile leaves the other and the global menu unchanged.
- [ ] Restart Orbit and verify assignments persist. Disabling profiles, deleting a mapping or failing to identify the app restores the global menu without exposing the previous app's actions.
- [ ] Reject more than 12 top-level actions without losing the last valid configuration. Preserve keyboard navigation, screen tools and non-activating menu behavior.
- [ ] Profile matching makes no network request, executes no action and grants no sharing permission. With context sharing off, a mock provider receives neither the app name nor the window title as metadata.

#### Proposed implementation sequence

Deliver SCP-01 through SCP-06 in order, one issue and PR per task from the latest `main`. Add focused tests before implementing each behavior. Record approved UI and behavior changes in [scope section 1.5](../documentation/01-vision-and-scope.md) before coding. Keep profiles off by default and avoid publishing incomplete stages. The initial estimate is 8.5–14 engineering days, subject to desktop testing, especially on Wayland.

#### SCP-01 — Profile core and settings

**Scope.** Add a pure `orbit-core/src/profiles.rs` module for matching and ordering. Extend [Settings](../src/crates/orbit-core/src/settings.rs) with `contextProfiles.enabled` and `contextProfiles.profiles`. Each profile has a stable `id`, editable `name`, `applications` and ordered `actionIds`. Resolve IDs against existing actions so prompts, icons, model overrides and sub-actions stay shared. Use [settings recovery](../src/crates/orbit-app/src/store.rs) from P1 #6.

**Acceptance**

- [ ] Fresh installs and 1.0.x upgrades start with profiles disabled. Round-trip settings through partial saves and a restart without losing unrelated fields or changing the global menu.
- [ ] Allow multiple apps per profile and one profile per app. Reject conflicting assignments, duplicate action IDs and lists outside 1–12 top-level actions. A failed save preserves the last valid configuration.
- [ ] Test matching and ordering without a desktop. Renaming a profile preserves assignments. Removing an action drops stale references and falls back to the global menu if no valid actions remain.

#### SCP-02 — Foreground application detection

**Scope.** Resolve the foreground program locally when opening a menu. Reuse `foreground()` in [Windows](../src/crates/orbit-win/src/input.rs) and [Linux](../src/crates/orbit-linux/src/input.rs) through `crate::sys`. Normalize configured and detected identifiers consistently for each platform.

**Acceptance**

- [ ] Test matching on Windows, X11 and GNOME Wayland where identity is available. Use synthetic cases for empty, inaccessible, ambiguous and changing foreground identities.
- [ ] For missing, blocked or slow lookups, show the global menu promptly. A late result cannot change an open menu or affect the next one.
- [ ] With profiles disabled, make no profile lookup. With profiles enabled, avoid background monitoring, window titles, document contents and network requests.

#### SCP-03 — Dynamic menu integration

**Scope.** Resolve the action list once per opening in [`ring_show()`](../src/crates/orbit-app/src/main.rs). Preserve profile order through `Ev::Captured` and screen-text handling. Retain [selection-based ordering](../src/crates/orbit-core/src/kind.rs) for the global menu. Keep Screenshot and Screen text separate from the profile limit and preserve their existing visibility rules.

**Acceptance**

- [ ] Open a menu in an editor, switch to a messenger and reopen. Each opening shows the correct list immediately. Focus changes and delayed capture events cannot reorder or replace a displayed profile.
- [ ] Check Ring, Stack, Arc and Dock from shortcuts, the selection button and Companion where supported. Verify sub-actions, number keys, arrows, Enter, Esc, mouse clicks, wheel navigation and release-to-choose against the displayed order.
- [ ] Keep focus in the source app. Matching alone executes nothing. Disabling profiles restores existing menu behavior, including automatic ordering.

#### SCP-04 — Profile management in Settings

**Scope.** Add a Profiles page to [Settings](../src/ui/settings/settings.html) with an enable switch, global default, profile list and editor. Support creation, renaming, duplication, deletion, app assignment and action ordering. Use the [bridge](../src/ui/bridge.js) and validate every save in [Rust](../src/crates/orbit-app/src/settings_ipc.rs).

**Acceptance**

- [ ] Choose a running application or enter its identifier manually. Show no window titles or document contents. Warn before reassigning an app. Duplicating a profile leaves existing assignments intact.
- [ ] Add or remove built-in and custom actions, show the count out of 12 and support reordering by drag or keyboard. Check translated labels, keyboard focus and RTL layout.
- [ ] Cancel leaves persisted settings unchanged. Failed saves show a recoverable error and retain edits. Saved changes take effect on the next opening. Removing a mapping or profile restores the global menu for affected apps.

#### SCP-05 — Editable profile templates

**Scope.** Offer three localized starting points in the profile editor. Use the following built-in action order.

| Template | Initial order |
| --- | --- |
| Coding | Explain → Fix → Simplify → Translate → Examples |
| Writing | Rewrite → Fix → Synonyms → Simplify → Translate |
| Messaging | Translate → Rewrite → Fix → Explain |

**Acceptance**

- [ ] Create each template as an independent editable draft with no assigned apps. Verify the initial order and allow renaming, reordering and adding custom actions before saving.
- [ ] Creating, editing or cancelling a draft preserves existing profiles, global settings and prompt definitions. Verify template names in [translations](../data/i18n/).

#### SCP-06 — Privacy, regression and release validation

**Scope.** Verify the complete workflow against P1 #8 [request handling](../src/crates/orbit-app/src/pipeline.rs) and P1 #7 [release checks](../.github/workflows/release.yml). Use synthetic data, loopback providers and disposable desktop sessions.

**Acceptance**

- [ ] Confirm matching sends no requests and changes no approvals. With context sharing off, inspect mock requests for absence of app and title metadata. A destination change still requires the existing consent checks.
- [ ] Verify website, program and shortcut actions run only on explicit selection. Check focus, Esc, clipboard restoration and screen tools with profiles enabled and disabled.
- [ ] Test a 1.0.x upgrade, restart, app switching and unavailable identity on Windows, Linux X11 and GNOME Wayland. Record limitations and evidence in the [parity ledger](../documentation/02-feature-parity-spec.md). Update README and [architecture](ARCHITECTURE.md).
- [ ] Run formatting, Clippy, Rust and JavaScript tests and release verification tests. For the 1.1.0 candidate, run the [release rehearsal](DEVELOPMENT.md) with `dry_run=true` and `bump=minor`. Verify artifacts and confirm publication was skipped.

**Deferred beyond this feature.** Revisit a Browsing template, AI-based matching, domain, title or project rules, automatic execution, cloud sync, profile-specific provider or model selection and per-profile menu styling separately.

## 1.2.0 · Privacy & Control

### 12. Privacy Center

**Scope.** Extend P1 #8 with a local preview for text actions, chat and companion requests. Show the effective provider, model, host and whether the endpoint is local or remote. List the selected text, app name, title, screenshot, files and prior messages that would be sent. Let users remove optional context, revoke [destination approvals](../src/crates/orbit-app/src/store.rs) and exclude apps from automatic companion window capture. Keep explicit full-display sharing separate.

**Acceptance**

- [ ] Compare previews against requests received by two loopback mocks using synthetic text, images and files. The destination and included data match. Preview and Cancel send nothing and expose no credentials.
- [ ] Remove a screenshot or disable context after opening the preview. The next request contains no removed data. A blocked app produces neither a window image nor accessibility text, even when window sharing is enabled.
- [ ] Revoke a destination approval and verify the next affected send requires consent again. If the destination changes during preview, invalidate the old confirmation and show the new destination before sending.

#### Proposed implementation sequence

Deliver PC-01 through PC-06 in order. Start each task with focused tests and record agreed behavior and UI changes in [scope section 1.5](../documentation/01-vision-and-scope.md) before implementation. Keep intermediate work off the automatic publication path. Bring the complete feature to `main` in one release PR after PC-06. The initial estimate is 11–18 engineering days, excluding time waiting for desktop validation and platform-specific fixes.

| Task | Deliverable | Priority | Engineering days |
| --- | --- | --- | --- |
| PC-01 | Privacy core and request metadata | P0 | 1.5–2.5 |
| PC-02 | Privacy settings and destination management | P0 | 1.5–2.5 |
| PC-03 | Application exclusion rules | P0 | 2–3 |
| PC-04 | Request preview UI | P0 | 2–3 |
| PC-05 | Per-request data controls and enforcement | P0 | 2–4 |
| PC-06 | Privacy audit, regression and release validation | P0 | 2–3 |

#### PC-01 — Privacy core and request metadata

**Scope.** Define pure privacy rules in a proposed `orbit-core/src/privacy.rs` module. Prepare each request in [the application pipeline](../src/crates/orbit-app/src/pipeline.rs) after resolving global settings and action overrides. Derive the preview and provider input from the same in-memory data. Keep credentials and transport headers out of the preview model. Reuse [destination classification](../src/crates/orbit-core/src/destination.rs).

**Acceptance**

- [ ] Cover text actions, follow-ups, Chat and Companion. Resolve the effective provider, model, host and port for each, including Custom endpoints. Classify loopback as local and LAN or external hosts as remote.
- [ ] Identify required and optional content separately. Account for user input, selected text, app name, title, window images, screen attachments, accessibility text, file names, types and sizes, and prior turns. Test absent and empty fields.
- [ ] Associate each prepared request with an ID and cancellation state. Preparing or inspecting it contacts no provider. Cancellation discards the preview copy without deleting the user's draft.
- [ ] Verify that API keys, authorization headers and credentials embedded in URLs never appear in preview data, IPC responses or diagnostics. Keep preview content out of persistent storage.

#### PC-02 — Privacy settings and destination management

**Scope.** Add a Privacy page to [Settings](../src/ui/settings/settings.html). Reuse existing context and Companion window controls with one source of truth across pages. Expose approval management through the [bridge](../src/ui/bridge.js), [Rust settings handlers](../src/crates/orbit-app/src/settings_ipc.rs) and [store](../src/crates/orbit-app/src/store.rs). Keep the existing `approved-destinations.json` host scope. Preview preferences never bypass required consent.

| Preview mode | Proposed behavior for supported requests |
| --- | --- |
| Standard (default) | Preserve existing confirmations and offer preview on demand. |
| Remote requests only | Automatically preview every remote request, including LAN destinations. Allow manual preview for local requests. |
| Always preview | Preview every request, including loopback requests. |

**Acceptance**

- [ ] Fresh installs and 1.1.x upgrades default to Standard without granting new permissions. Preserve existing approvals, context settings and Smart Context Profiles across partial saves and restart.
- [ ] Exercise all three modes with local and remote destinations. Persist mode changes and keep shared controls synchronized across Settings pages.
- [ ] List approved hosts with their local or remote status. Revoke one without affecting others. Require confirmation to revoke all. Neither operation deletes credentials, provider settings or history.
- [ ] Invalidate pending confirmations affected by revocation. After restart, the next send subject to that approval must ask again. Simulate a failed write and show a recoverable error without claiming success.
- [ ] Check keyboard navigation, focus, [translations](../data/i18n/) and RTL layout.

#### PC-03 — Application exclusion rules

**Scope.** Let users select a running program or enter its identifier, inspect blocked status and remove exclusions. Reuse the identity checks from [SCP-02](../src/crates/orbit-app/src/profile_lookup.rs) independently of profile matching. Check the actual [Companion target](../src/crates/orbit-app/src/companion_win.rs) before automatic capture. Keep [explicit display sharing](../src/crates/orbit-app/src/screen_share.rs) separate.

**Acceptance**

- [ ] Add and remove exclusions, restart and verify persistence with Smart Context Profiles both on and off. Menu selection and profile assignments remain unchanged.
- [ ] For an excluded target, skip automatic window capture and accessibility reads entirely. Suppress automatic app and title metadata. Verify with capture counters and a mock provider while window access and context sharing are enabled.
- [ ] Skip automatic capture if identity cannot be verified. Switch rapidly between allowed and excluded windows, including while capture is pending. Discard stale results and never reuse previous images, accessibility text or cached metadata.
- [ ] Keep typed questions and deliberately selected text subject to normal preview and consent. Warn that explicit full-display sharing can include excluded apps. Never start or expand sharing automatically.
- [ ] Exercise Windows, Linux X11 and GNOME Wayland. Record unsupported capture paths and verify safe fallback on each.

#### PC-04 — Request preview UI

**Scope.** Connect the preview to [native events](../src/crates/orbit-app/src/main.rs), the action and follow-up popup, [Chat](../src/ui/chat/chat.html) and Companion. Show the effective provider, model, host, port and local or remote status. Keep sensitive details collapsed until explicitly opened. Distinguish required content from optional items and provide Send and Cancel.

**Acceptance**

- [ ] For actions and follow-ups, show the selected text, action, question and applicable context. For Chat and Companion, show the current message, prior turns and any included files, images or accessibility text. Verify counts and expandable details against PC-01 fixtures.
- [ ] Check on-demand and automatic previews, including action overrides and Custom endpoints. Combine consent and review where appropriate without asking twice for the same permission or silently granting future access.
- [ ] Opening, inspecting, cancelling, pressing Esc or closing a preview sends nothing. Preserve the Chat draft and attachments on cancellation. Verify clipboard restoration, source focus and Esc ownership.
- [ ] Verify keyboard-only operation, light and dark themes, translated labels and RTL layout. No credential or authentication header is visible.

#### PC-05 — Per-request data controls and enforcement

**Scope.** Let the user exclude optional data for one send. Keep the primary question and any text required by the chosen action read-only in the preview. Pass only the request ID and user choices back through IPC. Enforce the approved content in [Rust](../src/crates/orbit-app/src/pipeline.rs) before [provider serialization](../src/crates/orbit-providers/src/). A single request cannot broaden global permissions.

**Acceptance**

- [ ] Independently remove app name, title, screenshot, accessibility text, individual attachments and prior messages. Compare the resulting payloads at two loopback providers. Excluded content, derived context and file metadata are absent. Global preferences stay unchanged.
- [ ] Reject unknown, stale, cancelled or already consumed request IDs and attempts to inject content or remove required input. Double Send starts one logical request. Retry preserves exclusions and never recaptures a removed image.
- [ ] Immediately before sending, revalidate provider, host, port, full Custom base URL including path, model, permissions and exclusions. A change invalidates the old confirmation. Show the updated review before sending and honor newly disabled sharing.
- [ ] Preserve P1 #8 conversation boundaries. On a provider or endpoint change, keep the conversation visible and block reuse until New or a return to the original destination. Test local-to-remote and remote-to-remote changes with no transfer of old turns.
- [ ] Cancel or supersede a pending request and deliver late capture or confirmation events. Verify they cannot send data, restore removed fields or approve a different request.

#### PC-06 — Privacy audit, regression and release validation

**Scope.** Validate the complete workflow using synthetic fixtures, two loopback providers and disposable desktops. Record evidence and gaps in the [parity ledger](../documentation/02-feature-parity-spec.md). Update the English, Vietnamese and Turkish READMEs, [website and guides](../src/site/), [architecture](ARCHITECTURE.md) and [project status](PROJECT_STATUS.md).

**Acceptance**

- [ ] Compare accepted previews with received requests for every supported flow and mode. Cover Cancel, revoked approval, context off, excluded apps, removed images and files, destination changes, double Send and retries. Inspect logs, history and temporary files for unauthorized copies of synthetic markers.
- [ ] Upgrade from 1.1.x, restart and exercise settings recovery after malformed input or a failed save. Preserve profiles and approvals without granting extra access. Recheck all four menu styles, custom actions, overrides, clipboard, focus, screen tools, Chat, Companion, voice and computer control.
- [ ] Test Windows 10/11, Linux X11 and GNOME Wayland, including light, dark and RTL layouts. Document skipped and unsupported cases. Resolve all P0 and P1 defects affecting Privacy Center before recommending release.
- [ ] Run [formatting, Clippy, Rust, JavaScript and release tests](DEVELOPMENT.md#verification). Add failing version tests before updating the [automatic release floor](../scripts/set_version.py). From 1.1.0 or 1.1.5 expect 1.2.0. With a tag or manifest at 1.2.0 expect 1.2.1, then 1.2.2. A higher version continues from the highest matching tag or app version. Preserve explicit manual bumps.
- [ ] On the exact release PR commit, run the [release workflow](../.github/workflows/release.yml) with `dry_run=true` and `bump=auto`. Require 1.2.0, successful Windows and Linux x64/ARM64 builds, all 12 downloads verified against checksums and a skipped publish job. Confirm the rehearsal created no tag or release.

**Deferred beyond this feature.** Keep model switching and cross-destination transfers in 1.3.0, persistent conversations and Temporary Chat in 1.4.0, and voice, computer control and MCP changes in their later milestones. Evaluate automatic redaction, detailed outbound data logs and per-profile privacy rules separately.

## 1.3.0 · Model Freedom

### 13. AI Model Switcher

**Scope.** Add a provider and model selector to [chat](../src/ui/chat/chat.html) using configured providers. Apply the choice to the current conversation. Keep global defaults and per-action routing intact. Bind each [request](../src/crates/orbit-app/src/pipeline.rs) to its selected destination.

**Acceptance**

- [x] Switch between two configured mock endpoints without opening Settings. Each receives only the turns addressed to it. New chats use the global default and action overrides remain unchanged.
- [x] During streaming, prevent a switch from redirecting the active turn or mixing replies. Stop still cancels that turn. A missing key or unavailable model leaves the draft intact and causes no silent fallback.
- [x] Warn before switching from local to remote. On a destination change, start with empty context by default. Transferring earlier messages or attachments requires explicit approval after preview. Cancelling keeps the original destination and conversation.

#### Proposed implementation sequence

**Starting point in 1.2.0.** [Chat](../src/ui/chat/chat.html) displays the route from Settings. [`chat_info` and `accept_chat`](../src/crates/orbit-app/src/pipeline.rs) distinguish a model change from a provider or endpoint change, including a different Custom path on the same host. Today, a destination change blocks reuse of earlier turns until New chat or a return to the original destination. The following tasks propose an explicit, reviewed way to cross that boundary.

Deliver MS-01 through MS-06 in order. Start each task with failing tests and record agreed changes to [scope section 1.5](../documentation/01-vision-and-scope.md) and [F-41/F-42](../documentation/02-feature-parity-spec.md) before implementation. Keep intermediate work off the automatic publication path. Bring the complete feature to `main` in one release PR after MS-06. Estimate 12.5–20 engineering days, excluding time waiting for desktop validation and platform-specific fixes.

| Task | Deliverable | Priority | Engineering days |
| --- | --- | --- | --- |
| MS-01 | Conversation routing and lifecycle rules | P0 | 1.5–2.5 |
| MS-02 | Configured providers and model availability | P0 | 2–3 |
| MS-03 | Chat selector and destination feedback | P0 | 2–3 |
| MS-04 | Turn dispatch, cancellation and recovery | P0 | 2–3.5 |
| MS-05 | Destination changes and reviewed transfers | P0 | 3–5 |
| MS-06 | Privacy audit, regression and release validation | P0 | 2–3 |

#### MS-01 — Conversation routing and lifecycle rules

**Scope.** Define a pure conversation selection model in `orbit-core`. Reuse [provider defaults and model validation](../src/crates/orbit-core/src/settings.rs), [destination classification](../src/crates/orbit-core/src/destination.rs) and [Privacy Center routes](../src/crates/orbit-core/src/privacy.rs). Keep the selection in memory for full Chat. Distinguish following Settings from an explicit choice. Define these transitions before changing the UI.

| Event | Proposed behavior |
| --- | --- |
| First open, New chat or restart | Use the current global provider and model. Clear any prior override and transfer permission. |
| Hide and reopen Chat | Restore the current selection, visible conversation and unsent draft for this session. |
| Change only the model at the same destination | Keep eligible history. Apply the model to the next send. |
| Change provider or endpoint | Keep earlier turns visible behind a destination boundary. Start the next request with no prior context unless MS-05 authorizes a transfer. |
| Save Settings | Refresh a chat following defaults. Preserve a valid explicit choice. Require review of any changed destination before reuse. |

**Acceptance**

- [x] Test every transition without a desktop. Compare provider and endpoint identity separately from model ID. Cover scheme, host, port and Custom base path changes, including two paths on one approved host.
- [x] Verify that selecting a model writes no settings, history, approvals or credentials. Global defaults, action overrides, Smart Context Profiles, Companion, voice and computer control retain their existing routes.
- [x] Test [Continue in chat](../src/crates/orbit-app/src/companion_win.rs) with matching and different origins. Preserve the imported origin and apply the same transfer rules. Never inherit an unrelated Chat override.
- [x] Reject malformed selections and unavailable destinations. A change to Settings cannot silently redirect a draft or reassign earlier messages.

#### MS-02 — Configured providers and model availability

**Scope.** Build a Rust-owned list of Chat choices using [Settings](../src/crates/orbit-core/src/settings.rs), [key presence](../src/crates/orbit-app/src/store.rs) and existing [provider adapters](../src/crates/orbit-providers/src/). Reuse [model listing](../src/crates/orbit-app/src/settings_ipc.rs) where supported. Expose display labels, availability, safe destination details and opaque identifiers through the [bridge](../src/ui/bridge.js).

**Acceptance**

- [x] Cover Gemini, Anthropic and OpenAI with and without keys, Ollama with installed models or an unavailable server, and Custom with a validated base URL and optional key. Never reuse another provider's model name as a default.
- [x] Opening the selector uses local configuration only. Offer validated manual model IDs where listing is unavailable. Only an explicit refresh may query a configured model endpoint. Send no messages, files or app context and never start a download.
- [x] Simulate empty lists, timeouts, malformed responses and out-of-order refreshes. Discard results for a previous provider or URL. Keep the active selection and draft intact and offer a retry or Settings link.
- [x] Reject forged identifiers, arbitrary endpoint URLs and invalid model names in Rust. Expose no secrets, authorization headers or private URL paths in IPC, labels, errors or diagnostics.

#### MS-03 — Chat selector and destination feedback

**Scope.** Add a provider and model selector to the [Chat header](../src/ui/chat/chat.html). Connect it to [native Chat events](../src/crates/orbit-app/src/main.rs) and the [bridge](../src/ui/bridge.js). Show the effective model, provider, host, port and local or remote status. Keep the current destination active until a proposed switch is accepted.

**Acceptance**

- [x] Select two configured models without opening Settings. Distinguish a conversation override from the global default and provide a way to return to that default. Header, privacy notice and request preview agree.
- [x] Opening, browsing, cancelling or pressing Esc in the picker sends no chat request. Restore input focus and preserve draft text, attachments, scroll position and selection. Esc closes the picker before the chat window.
- [x] Disable switching during dictation, pending review and streaming. Keep Stop available for the active operation. Explain missing credentials and unavailable models without replacing the user's choice.
- [ ] Extend [Chat UI tests](../tests/chat-privacy.cjs) for keyboard navigation, stale responses, New chat and reopen. Check long model names, narrow windows, light and dark themes, [translations](../data/i18n/) and RTL layouts.

#### MS-04 — Turn dispatch, cancellation and recovery

**Scope.** Carry the accepted choice from [Chat IPC](../src/crates/orbit-app/src/main.rs) through [`run_chat`, review and provider construction](../src/crates/orbit-app/src/pipeline.rs). Bind the turn ID, effective route, approved content and cancellation token together. Resolve credentials in Rust. Retain the existing block on cross-destination history until MS-05.

**Acceptance**

- [x] Use two loopback servers with distinct model IDs. Compare the header and preview with the actual endpoint, model and body for streamed and non-streamed requests. Check a same-destination model switch and a new chat using global defaults.
- [x] Delay review, the first token and completion. Attempt to switch through both UI and IPC. Stop cancels only the active turn. Late events after Stop or New cannot append text, change the selector or send another request.
- [x] Change the endpoint, remove a key or revoke an approval before dispatch. Invalidate stale confirmation and require a fresh decision. An unavailable explicit selection never falls back to a global model or another provider.
- [x] Simulate authentication failure, missing model, unsupported attachment, timeout and interrupted streaming. Preserve recoverable input and avoid duplicate turns. Existing automatic retries stay on the same route with the same approved content. An explicit retry rechecks availability and permissions.

#### MS-05 — Destination changes and reviewed transfers

**Scope.** Extend [Privacy Center](../src/crates/orbit-core/src/privacy.rs) and [request authorization](../src/crates/orbit-app/src/pipeline.rs) with a one-time transfer review. Show source and target, mark LAN destinations as remote and warn before local-to-remote switching. Separate choosing a destination from sending data. Rust must enforce which messages and files can cross the boundary.

**Acceptance**

- [x] Test local-to-remote, remote-to-local, remote-to-remote and same-host path changes in all three preview modes. Switching alone contacts no chat endpoint. Cancel restores the old destination, transcript, draft and attachments.
- [x] Default to empty context at the new destination. Keep unsent text editable and hold existing attachments back for explicit inclusion. Verify that old turns, filenames, file bytes, screenshots, accessibility text and cached app or title metadata are absent from the default payload.
- [x] Require explicit selection and preview of prior messages and attachments before transfer, even in Standard mode or for an approved host. Apply [chat limits and history reduction](../src/crates/orbit-core/src/chat.rs) before confirmation. Show exactly what will travel, including any filename notes. Block unsupported content until the user removes it or changes the model.
- [x] Compare approved and received payloads using unique synthetic markers. Reject injected content, stale or replayed approvals and double Send. Changes to the model, destination, included data or permissions invalidate the pending review. Never grant permanent transfer permission.
- [x] Exercise A → B → A with and without an approved transfer. Keep each destination's eligible history separate. Returning to A must not silently include B's replies. Test [Companion handoff](../src/crates/orbit-app/src/companion_win.rs), cancellation and retries against the same rules.

#### MS-06 — Privacy audit, regression and release validation

**Scope.** Verify the complete workflow on disposable desktops using synthetic conversations and loopback providers. Record results and limitations in the [parity ledger](../documentation/02-feature-parity-spec.md). Update the English, Vietnamese and Turkish READMEs, [website and guides](../src/site/), [architecture](ARCHITECTURE.md) and [project status](PROJECT_STATUS.md).

**Acceptance**

- [x] Check fresh installation and upgrade from 1.2.x. Preserve provider settings, keys, per-action routes, profiles, exclusions, approvals and preview preferences. After restart, verify that chat text, transfers and model overrides have not been persisted.
- [ ] On Windows 10/11, Linux X11 and GNOME Wayland, verify selection, streaming, Stop, New, reopen, transfer, cancellation and failure recovery. Recheck dictation, screen sharing, Companion, action routing and clipboard behavior. Record platform gaps and resolve release-blocking P0/P1 defects.
- [x] Inspect mock requests, logs, settings, action history and temporary files for unintended synthetic markers or credentials. Include evidence for both the default empty-context path and explicit transfer.
- [x] Run [formatting, Clippy, Rust, JavaScript and release checks](DEVELOPMENT.md#verification). Add failing [version tests](../tests/test_release_workflow.py) before changing the [automatic release floor](../scripts/set_version.py). Expect 1.3.0 from 1.2.0 or 1.2.5, then 1.3.1 and 1.3.2 on subsequent patches. Preserve higher tags or manifest versions and explicit manual bumps.
- [ ] Rehearse the exact release PR commit with [`dry_run=true` and `bump=auto`](../.github/workflows/release.yml). Require version 1.3.0, successful Windows and Linux x64/ARM64 builds, all 12 downloads verified against checksums and a skipped publish job. Confirm no tag or release was created.

**Deferred beyond this feature.** Keep saved conversations and Temporary Chat in 1.4.0. Leave voice, control-model selection and MCP to their planned milestones. Defer multiple saved Custom endpoints, automatic provider fallback and side-by-side model comparisons.

## 1.4.0 · Conversation History

### 14. Conversation History and Temporary Chat

**Scope.** Offer opt-in local storage of chat text with search, resume, rename, pin and delete. Keep it separate from [action history](../src/crates/orbit-core/src/history.rs). Temporary Chat always bypasses storage. Before implementation, agree on storage protection, retention and deletion, then record the opt-in exception to [F-42](../documentation/02-feature-parity-spec.md) in [scope section 1.5](../documentation/01-vision-and-scope.md).

**Acceptance**

- [x] Fresh and upgraded profiles keep persistence off. Enabling it does not save earlier conversations retroactively. Temporary chats leave no messages, titles or search entries after restart, even with history enabled.
- [x] Save two synthetic conversations, rename and pin one, restart, search and resume it. Opening a saved chat sends nothing. Continuing with a different destination follows the consent rules in #13.
- [x] Delete one conversation and then clear all. Verify both the list and search results after restart. Turning storage off stops new writes and explains what happens to existing records.
- [x] Inspect stored fixtures for excluded data. Do not persist raw attachments, screenshots, microphone recordings or API credentials. A failed write preserves previously saved conversations and shows a recoverable error.

## 1.4.1 Chat privacy and history fixes

[PR #37](https://github.com/buihuynhhung/orbit/pull/37) merged at `10029c9`. [v1.4.1](https://github.com/buihuynhhung/orbit/releases/tag/v1.4.1) shipped at `d120708` on 2026-12-26. See [project status](PROJECT_STATUS.md) for CI, release checks and the limits of desktop testing.

### Shipped fixes and automated coverage

- [x] **P0 destination consent.** Bind cached context and pending files to their source. Ignore stale screenshots, keep reviewed omissions out of follow-ups and start a separate saved record after switching destinations. See [loopback tests](../src/crates/orbit-app/src/pipeline.rs) and [page tests](../tests/chat-privacy.cjs).
- [x] **P0 history lifecycle.** Save completed pairs only. Invalidate the active save after clear, deletion of the current chat or opt-out. Isolate Temporary Chat and guard Resume against late or duplicate requests. See [native saves](../src/crates/orbit-app/src/chat_saves.rs) and [history tests](../tests/chat-history.cjs).
- [x] **P1 Companion handoff.** Preserve the [panel origin](../src/crates/orbit-app/src/companion_win.rs) through import without starting another native chat or sending a request.
- [x] **P1 storage capacity.** Exercise 99 and 100 pinned chats, preserve existing records on failure and allow a later save after freeing space. See [store tests](../src/crates/orbit-app/src/store.rs).

## 1.5.0 · Offline Voice

### 15. Local speech recognition and selectable playback voices

**OV-01 decided (2026-12-27).** Selected **whisper.cpp** with **GGML multilingual Small Q5_1 (`ggml-small-q5_1.bin`)** (`181.3 MiB`, MIT, `424.9 MiB` peak RAM, `36.7%` mixed WER, `9.7%` VI WER, `0.0%` EN WER) with speech gating before decoding. See [OV-01 results and trade-offs](OV-01.md) for the Windows x64 benchmark, CPU latency trade-off (`6.74 s` gated mixed p95) and remaining Linux/native packaging checks for OV-04 and OV-07. OV-02 through OV-07 shipped in 1.5.0. The following sections preserve the original implementation plan and its evidence requirements.

**Scope.** Add a local speech-to-text option alongside [Gemini transcription](../src/crates/orbit-providers/src/stt.rs). Evaluate `whisper.cpp` and `sherpa-onnx` with Vietnamese, English and mixed Vietnamese–English sentences before choosing an engine. Support CPU inference first and evaluate optional GPU acceleration. Let users download, select and remove speech models. Expose offline playback through the existing [speech coordinator](../src/crates/orbit-app/src/speech.rs) and [Linux system speech](../src/crates/orbit-app/src/tts.rs). Add optional ElevenLabs, Fish Audio and VieNeu cloud voices in 1.5.0. Show recognition, Chat and playback destinations separately.

**Acceptance**

- [ ] With models installed, disconnect the network and transcribe and play back synthetic Vietnamese and English samples on CPU on Windows and Linux. Record transcript errors, latency, memory and model size against the same fixture set for each candidate.
- [ ] Benchmark language switches within a single utterance separately from monolingual dictation. Report how often the recognizer preserves both Vietnamese diacritics and English technical terms.
- [ ] Select, preview and use a voice from each new cloud provider for spoken answers. Switching voices leaves the microphone and Chat routes unchanged. Offline playback works without any cloud key.
- [ ] Interrupt a download, retry, select a model and restart. Verify the selection persists, incomplete files cannot load and deleting the active model prompts for a replacement.
- [ ] With a missing or corrupt model, show a recoverable error. Verify no audio or text reaches a cloud fallback. Sending a transcript to a remote chat model still follows the 1.2.0 destination rules.
- [ ] Cancel recording and playback independently. Verify [dictation](../src/crates/orbit-app/src/voice.rs) ignores late results and releases the microphone.

#### Outstanding desktop evidence from earlier releases

The maintainer reported a successful Windows test of the patch. Detailed desktop coverage remains open. Keep [MS-06](../documentation/02-feature-parity-spec.md#ms-06-release-readiness) and [CH-06](../documentation/02-feature-parity-spec.md#ch-06-release-readiness) evidence separate from release CI. A publishing run does not demonstrate a dry run on the original PR head.

- [ ] On disposable Windows 10/11, X11 and GNOME Wayland sessions, check Companion import, same-destination follow-up, switching, transfer review, Stop, Cancel and retry. Compare the two loopback receivers with the review and resumed context after restart.
- [ ] Repeat Clear from Settings and Chat, deletion, opt-out during a turn, re-enabling and Temporary Chat across restart. Inspect search results, saved records, the saving notice and Linux file mode `0600`.
- [ ] Record the revision and platform for focus, Esc, clipboard restoration, narrow windows, themes and RTL. Keep sensitive reproductions [private](../.github/SECURITY.md).

#### Proposed implementation sequence

**Starting point in 1.4.1.** Both held shortcuts and click-to-dictate in [voice.rs](../src/crates/orbit-app/src/voice.rs) require a Gemini key before capture. The [recorder](../src/ui/voice/recorder.html) supplies in-memory WAV audio. [Speech](../src/crates/orbit-app/src/speech.rs) already supports Gemini, OpenAI and system playback. [Voice questions and translation](../src/crates/orbit-app/src/pipeline.rs) can use remote models independently of either speech choice.

Use the dependencies below. The owner authorized OV-02 and OV-03 management while OV-01 remains paused. Start each change with a failing test. Agree on behavior and UI, then record the differences in [scope §1.5](../documentation/01-vision-and-scope.md) and the affected [parity rows](../documentation/02-feature-parity-spec.md) before implementation. Keep intermediate work off the automatic publication path. Estimate 23–38 engineering days, subject to OV-01, excluding prior fixes and time waiting for desktop verification.

| Task | Deliverable | Priority | Engineering days |
| --- | --- | --- | --- |
| OV-01 | CPU and Vietnamese–English code-switching benchmarks | P0 | 4–7 |
| OV-02 | Speech routing, settings and migration | P0 | 2–3 |
| OV-03 | Verified model installation and removal | P0 | 3–5 |
| OV-04 | Local dictation and push-to-talk | P0 | 3–5 |
| OV-05 | Offline playback, cloud voice selection and cancellation | P0 | 6–10 |
| OV-06 | Destination notices, consent and history | P0 | 2–3 |
| OV-07 | Regression, packaging and release evidence | P0 | 3–5 |

### Dependencies and release gates

| Task | Prerequisites |
| --- | --- |
| OV-01 | Decided (2026-12-27): `whisper.cpp` + `ggml-small-q5_1.bin` (MIT). Linux x64/ARM64 and native packaging checks deferred to OV-04/OV-07. |
| OV-02 | Starts from 1.4.1 independently of OV-01. Define interfaces and preferences only. |
| OV-03 | Management builds on OV-02 independently of OV-01. Publishing entries requires the OV-01 decision and approved distribution terms. |
| OV-04 | Requires the OV-01 engine decision, OV-02 routing and OV-03 verified assets. |
| OV-05 | Requires OV-02 playback boundaries. Playback work can proceed independently of STT selection once authorized. |
| OV-06 | Plan against OV-02 routes. Complete consent checks with OV-03, OV-04 and OV-05. |
| OV-07 | Requires all earlier acceptance evidence, including OV-01 platform and packaging decisions. |

#### OV-01 — CPU benchmark and engine decision

**Scope.** Compare `whisper.cpp` and `sherpa-onnx` in an isolated trial before adding production dependencies. Identify the exact runtime, model, quantization, license, distribution source and required native libraries for each candidate.

**Decision (2026-12-27).** Selected **whisper.cpp** + **`ggml-small-q5_1.bin`** (MIT, `190,085,487` bytes, SHA-256 `ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb`). See [OV-01.md](OV-01.md) and [paired-windows-x64.json](../documentation/ov01/paired-windows-x64.json). Linux x64/ARM64 timings, native binary growth and clean-machine offline packaging remain tracked for OV-04 and OV-07.

**Acceptance**

- [x] Freeze a synthetic Vietnamese and English fixture set with reference text, short commands, longer dictation, silence and noise. Use identical mono 16 kHz PCM inputs, normalization rules and CPU thread limits. Agree on quality, response time, memory and package size budgets before scoring.
- [x] Add a separate code-switching set with multiple voices, switch points in both directions and several switches in one recording. Include app names, acronyms, commands and phrases such as “Mở Visual Studio Code rồi review pull request này.” Run each clip in one pass without manual language changes. Require transcription in the original languages without translation.
- [x] For each engine and model, report mixed-sentence word error rate, Vietnamese character error rate with diacritics, exact English term match rate and p95 latency. Define accepted spellings and thresholds before testing. Compare with the monolingual controls and report failures separately so a high overall score cannot hide missed switches.
- [ ] On Windows x64 and Linux x64/ARM64, record hardware, sample count, per-language word and character error rates, false transcripts on silence, cold load, warm median and p95 transcription times, peak memory, binary growth and download/installed sizes. Run inference disconnected. *(Windows x64 synthetic trial complete; Linux x64/ARM64 and native binary growth deferred to OV-04/OV-07.)*
- [ ] Demonstrate a reproducible build and load on each target without a GPU or development tools on the end user's machine. Record optional GPU trade-offs separately. Select an engine and model only if the budgets, redistribution terms and packaging checks pass. Otherwise record the blocker and revisit scope. *(Engine and model selected with documented CPU p95 latency trade-off; clean-machine native load and GPU trade-offs deferred to OV-04/OV-07.)*

#### OV-02 — Speech routing, settings and migration

**Scope.** Local selection is a stored preference only. Do not open the microphone for an unavailable engine. Explicit Gemini reselection is the recovery path until installation exists. Define recognition choices and readiness in [orbit-core](../src/crates/orbit-core/src/settings.rs). Keep playback independent through the existing `ttsProvider`, `voice` and `rate` fields. Connect [Voice settings](../src/ui/settings/settings.html), the [bridge](../src/ui/bridge.js) and [Rust handlers](../src/crates/orbit-app/src/settings_ipc.rs). Keep model paths and credentials under native control.

**Branch evidence.** [Routing](../src/crates/orbit-app/src/recognizer.rs), [settings migration](../src/crates/orbit-core/src/settings.rs), [IPC](../src/crates/orbit-app/src/settings_ipc.rs) and [page tests](../tests/recognition-settings.cjs) cover these checks with synthetic data. Only missing is reachable for the known local model today. Other readiness states are simulated. Interactive desktop evidence remains open.

**Acceptance**

- [x] Fresh installs and 1.4.x upgrades retain Gemini recognition, existing playback preferences, shortcuts, provider overrides, approvals and history choices. Voice commands, spoken answers and control stay off on fresh installs. Opening Settings starts no download, capture or inference.
- [x] Round-trip local selection and a stable model ID through restart and unrelated partial saves. Reject unknown choices and malformed IPC in Rust. Preserve unknown settings fields and recover from failed writes without changing the active route.
- [x] Distinguish missing, installing, ready, damaged and incompatible models. An unavailable local choice remains local and offers repair or explicit reselection. A settings change during an operation cannot redirect its audio or text.

#### OV-03 — Verified model installation and removal

**Scope.** Offer Download, Cancel, Retry, Select and Remove in Voice settings. Use a versioned, trusted catalog with approved sources, file sizes, SHA-256 digests, languages and license information. Keep model files outside credentials and both history stores.

**Development evidence.** The [catalog and transport](../src/crates/orbit-app/src/model_catalog.rs), [storage tests](../src/crates/orbit-app/src/model_store.rs) and [Settings tests](../tests/recognition-settings.cjs) exercise synthetic assets, loopback responses and simulated choices. The compiled catalog is empty. No real model, engine or load path has been approved. Leave end-to-end acceptance open until a production bundle is exercised on Windows and Linux.

**Acceptance**

- [ ] Show source, size and disk requirements before download. Only explicit Download or Retry contacts the source. Reject arbitrary URLs, paths outside the model directory, unexpected redirects and oversized payloads. Send no provider keys or conversation data.
- [ ] Stage on the destination volume, verify every required file before atomic activation and check integrity before loading. Simulate interruption, cancellation, disk full, incorrect digest and restart. Reject partial files, keep the previous installation usable and verify that retry succeeds.
- [ ] Exercise installed and portable layouts. Prevent removal during active use. Prompt for a replacement before removing the selected model. Cancel preserves the current choice. With no replacement, keep local speech visibly unavailable until the user chooses one.

#### OV-04 — Local dictation and push-to-talk

**Scope.** Inject a local recognizer alongside [Gemini STT](../src/crates/orbit-providers/src/stt.rs). Run blocking work on a bounded worker outside the Tao event loop. Return results through `Ev::Transcript` with the original attempt ID. Keep native bindings behind the platform boundary and [audio validation](../src/crates/orbit-core/src/voice.rs) in core.

**Development evidence.** [orbit-core::voice](../src/crates/orbit-core/src/voice.rs) decodes/resamples PCM16 WAV and gates silence. [model_catalog.rs](../src/crates/orbit-app/src/model_catalog.rs) publishes the OV-01 approved `whisper-small-q5-1` (`ggml-small-q5_1.bin`). [model_store.rs](../src/crates/orbit-app/src/model_store.rs) enforces SHA-256 verification and a shared `ModelLease` usage lock during inference. [recognizer.rs](../src/crates/orbit-app/src/recognizer.rs) runs `whisper.cpp` (`whisper-rs`) on a serialized blocking worker with cancellation abort callbacks and no Gemini fallback. [chat-dictation.cjs](../tests/chat-dictation.cjs) covers delayed audio, duplicate completion and rapid restart. Interactive Windows/Linux desktop microphone checks remain open.

**Acceptance**

- [ ] With no Gemini key and external traffic blocked, dictate Vietnamese and English into [Chat](../src/ui/chat/chat.html) and exercise held voice commands against a loopback mock. Verify no automatic Chat send. Preserve the 400 ms hold threshold, 250 ms minimum audio and 30 s recording limit. Reject malformed, oversized or silent input without dispatch.
- [ ] Retain the recorder-only microphone permission and level indicator. Release stops capture before inference. Esc, [hide](../src/crates/orbit-app/src/chat_win.rs), minimize, New chat, screen sharing, permission loss and timeout cancel the relevant attempt. Extend [dictation tests](../tests/chat-dictation.cjs) for delayed audio, duplicate completion and rapid restart.
- [ ] A failed load or inference releases resources and permits a new attempt. A cancelled or stale result cannot edit a draft, start a command or trigger a retry. Gemini remains usable only when selected. Test its HTTP path with a loopback mock and reject redirects.

#### OV-05 — Offline playback, cloud voice selection and cancellation

**Scope.** Reuse [speech jobs](../src/crates/orbit-app/src/speech.rs), the [speech page](../src/ui/speech/speech.html) and [Linux system voices](../src/crates/orbit-linux/src/voices.rs) through [tts.rs](../src/crates/orbit-app/src/tts.rs). Establish which installed voices can operate locally on each platform before offering them as offline.

Add optional cloud adapters in [orbit-providers](../src/crates/orbit-providers/src/tts.rs). Let users choose a provider and voice in Settings, listen to a fixed sample and use that voice for Read aloud, Translate and read and spoken answers. Keep existing playback defaults on upgrade.

| Cloud provider | Voice selection for 1.5.0 |
| --- | --- |
| [ElevenLabs](https://elevenlabs.io/docs/api-reference/text-to-speech/convert) | Select an available voice or enter its `voice_id`. |
| [Fish Audio](https://docs.fish.audio/features/text-to-speech) | Select a saved voice or enter a Voice Library ID as `reference_id`. |
| [VieNeu](https://www.vieneu.io/giong-doc/api) | Select a Vietnamese preset or enter a supported `voice` identifier. |

**Development evidence.** [orbit-core/src/settings.rs](../src/crates/orbit-core/src/settings.rs) adds `Elevenlabs`, `Fishaudio`, `Vieneu` and per-provider `ttsVoices` validation/migration. [orbit-providers/src/tts.rs](../src/crates/orbit-providers/src/tts.rs) adds ElevenLabs, Fish Audio and VieNeu synthesis and voice-list adapters with loopback mock coverage for auth, voices, errors and cancellation. [speech.rs](../src/crates/orbit-app/src/speech.rs), [speech.html](../src/ui/speech/speech.html), [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs), [settings.html](../src/ui/settings/settings.html) and [tests/playback-voices.cjs](../tests/playback-voices.cjs) bind per-provider playback jobs, filter offline system voices (`localService === true`) and discard late voice refreshes. Interactive OS audio device checks on Windows and Linux remain open.

**Acceptance**

- [ ] With networking blocked, play Vietnamese and English via Test voice, Read aloud, translated text from a local fixture and opt-in spoken answers. Verify actual output, language matching, rate 0.5–2 and long-text ordering. Missing or unconfirmed local voices give setup guidance without cloud synthesis or warm-up.
- [ ] Bind engine, voice and rate to the playback job, including delayed translation. Change Settings mid-job and confirm the destination cannot change. Test the existing Gemini and OpenAI paths separately with mocks.
- [ ] Save and restore each provider's voice ID across provider switches, partial saves and restart. Validate IDs in Rust. Fetch available voices only on explicit refresh where supported. Discard late lists and preview responses after a switch.
- [ ] For all three adapters, use loopback mocks to verify the selected voice, provider-specific authentication, sample text and reply playback. Test missing keys, invalid voices, quota limits, timeouts and interrupted audio. Show a recoverable error without switching providers or replaying a potentially billable request automatically.
- [ ] Repeat the shortcut or use Esc to stop. Verify voice-first Esc, chip dismissal, independent recording and playback cancellation, and no late chunks after Stop or a new job. Preserve focus and clipboard contents.

#### OV-06 — Destination notices, consent and history

**Scope.** Show where audio, text and replies go before the relevant action. Keep recognition, downstream processing and playback permissions separate. Reuse [Privacy Center](../src/crates/orbit-core/src/privacy.rs) and [Chat routing](../src/crates/orbit-core/src/chat_route.rs).

| Entry point | Allowed next step after local recognition or selection |
| --- | --- |
| Chat microphone | Edit the draft. Only Send submits it to the displayed Chat route, subject to preview and transfer rules. |
| Voice shortcut | Resolve the configured answer provider. Include selection only when requested. Apply destination consent before dispatch. |
| Computer control | Keep the control switch, target, password, plan approval and cancellation checks. Recognition alone grants no execution permission. |
| Translate and read | Disclose and authorize the Translate action's route separately from the selected playback voice. |
| Cloud playback | Before enabling spoken replies or testing a voice, identify the provider, explain which text leaves the device and disclose potential charges. Preview uses only the fixed sample. |

**Development evidence.** [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs) authorizes the Translate action destination separately before translating or starting live Gemini playback. [speech.rs](../src/crates/orbit-app/src/speech.rs) and [main.rs](../src/crates/orbit-app/src/main.rs) gate speculative Gemini voice warm-up so fully local, unconfigured, or unapproved flows make zero outbound attempts. [settings.html](../src/ui/settings/settings.html), all seven `data/i18n/*.json` tables and [i18n.rs](../src/crates/orbit-core/src/i18n.rs) add platform-neutral consent prompts naming the provider, text scope and possible charges before enabling spoken answers or testing a cloud voice. [orbit-providers/src/tts.rs](../src/crates/orbit-providers/src/tts.rs) tests HTTP 307 redirect rejection across all cloud TTS synthesis and voice-list endpoints. [store.rs](../src/crates/orbit-app/src/store.rs) verifies per-provider secret isolation and confirms audio and unsent/temporary transcripts stay off disk. [tests/playback-voices.cjs](../tests/playback-voices.cjs) covers consent prompts and `{provider}` placeholder preservation across all seven locales. Interactive visual, RTL, narrow-window and live desktop checks on Windows and Linux remain open.

**Acceptance**

- [ ] Store user-supplied keys separately per provider using DPAPI or Secret Service. Return only key presence to Settings. Reject redirects and verify that only the selected service receives its key and the text to speak. Exclude microphone audio, unrelated chat context and attachments.
- [ ] Verify fully local, mixed and cloud choices with synthetic markers and two loopback receivers. Compare the notice, preview and actual payload. A route change, revocation or cancellation blocks stale dispatch. Monitor outbound attempts as well as successful requests. Require zero external attempts, including warm-up, during fully local use after installation.
- [ ] Check logs, temporary files, settings and both history stores after success, failure, cancellation and restart. Exclude audio and unsent transcripts. Only completed, eligible Chat turns may retain sent text under opt-in [conversation history](../src/crates/orbit-core/src/chat_history.rs). Temporary Chat always bypasses storage.
- [ ] Update English keys, all seven [translation tables](../data/i18n/), Linux wording and [exact counts](../src/crates/orbit-core/src/i18n.rs). Check placeholders, keyboard and screen reader labels, visible focus, narrow windows, themes and Arabic/Persian RTL.

#### OV-07 — Regression, packaging and release evidence

**Scope.** Validate the complete workflow on disposable systems. Update the three READMEs, [site and guides](../src/site/), [architecture](ARCHITECTURE.md), [development notes](DEVELOPMENT.md), [status](PROJECT_STATUS.md) and parity ledger with supported models, setup, offline limits, measurements and recovery steps.

**Development evidence.** [test_release_workflow.py](../tests/test_release_workflow.py) failed first on the `1.4.0` floor, then passed `14/14` after raising [set_version.py](../scripts/set_version.py) to `1.5.0` (keeping `UPDATES_ENABLED` `false`). Updated `README.md`, `README.vi.md`, `README.tr.md`, `src/site/`, [DEVELOPMENT.md](DEVELOPMENT.md), [PROJECT_STATUS.md](PROJECT_STATUS.md) and the [parity ledger](../documentation/02-feature-parity-spec.md#ov-07-release-readiness) with OV-01 results, the six-engine playback verification matrix and remaining checks. Local Windows x64 checks passed `cargo fmt`, locked `clippy` (existing `orbit-linux` manifest warning), `478` reported Rust passes (the original fixture check returned early, see the [corrected evidence](PROJECT_STATUS.md#ov-07-follow-up)), `94` JS tests across 12 files and locked release builds (`orbit.exe` `6.79 MiB`, `Orbit-Companion-Setup.exe` `7.07 MiB`). The [hosted rehearsal](https://github.com/buihuynhhung/orbit/actions/runs/52083111047) passed on `52be35a`. Clean-machine native library loads and disposable Windows/X11/GNOME Wayland desktop checks remain open.

**Acceptance**

- [ ] Run [formatting, locked Clippy, Rust, JS and Python checks](DEVELOPMENT.md#verification). Test fresh install, upgrade from 1.4.x, restart and removal on Windows 10/11, X11 and GNOME Wayland. Recheck F-41/42, F-50–56, F-70–75 and F-87, Companion, exclusions and the pre-1.5 checks above. Record SHA, platform, results and omissions. Resolve blocking P0/P1 findings before release.
- [ ] Attach the OV-01 mixed-language results and a playback matrix for offline voices and all three new providers. Record preview, spoken reply, Stop and failure recovery for each. Distinguish mock results from authorized live checks with synthetic text.
- [ ] Add failing [version tests](../tests/test_release_workflow.py) before changing the [automatic floor](../scripts/set_version.py). Expect 1.5.0 from 1.4.0, 1.4.1 or 1.4.5, then 1.5.1 and 1.5.2. Preserve higher tags, higher manifest versions and manual bumps. Keep `UPDATES_ENABLED` off.
- [ ] Rehearse the exact release PR head with [`dry_run=true` and `bump=auto`](../.github/workflows/release.yml). Require 1.5.0, Windows x64 app before setup, portable ZIP, Linux x64/ARM64 packages, all 12 assets verified against checksums and a skipped publish job. Check native library loading on clean machines. Confirm the rehearsal created no tag or release.

**Deferred beyond this feature.** Continuous listening, turn detection and interrupted Companion dialogue belong to 1.6.0. Keep GPU acceleration optional pending measurements. Global offline enforcement, new translation models and automatic cloud fallback are outside this milestone.

## 1.6.0 · Voice Companion

### 16. Two-way voice conversations

**Released on 2026-12-27** in [v1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0) via [PR #47](https://github.com/buihuynhhung/orbit/pull/47). See [release and test evidence](PROJECT_STATUS.md#160-voice-companion).

- [x] Connect the [session core](../src/crates/orbit-core/src/companion/voice_session.rs) to the recorder, recognizer, chat pipeline and playback in the [desktop adapter](../src/crates/orbit-app/src/companion_voice.rs).
- [x] Cover cancellation, delayed events, two synthetic utterances, playback stop acknowledgement and destination changes with automated checks.
- [x] Build and publish Windows x64 and Linux x64/ARM64 packages.

**Live acceptance checks still open**

- [ ] Use two scripted utterances separated by silence. Each produces one turn, the displayed state tracks recording and playback, and the microphone indicator remains visible while recording.
- [ ] Interrupt an answer and ask a second question. Playback stops, the old reply cannot resume and speaker output does not become another user turn.
- [ ] Mute, end the session, hide Companion or revoke microphone permission while listening. Verify capture stops, late audio is discarded and reopening does not resume listening automatically.
- [ ] With local recognition, a local chat model and offline speech selected, complete a conversation without external traffic. Switching to a remote destination requires consent before any transfer.

## 1.7.0 · Smarter Computer Use

### 17. Desktop control and multi-step recovery

**Released on 2026-12-27** in [v1.7.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.7.0) via [PR #49](https://github.com/buihuynhhung/orbit/pull/49). See [release and test evidence](PROJECT_STATUS.md#170-smarter-computer-use).

- [x] Prefer Windows UI Automation and Linux AT-SPI controls before taking a screenshot. Enforce app exclusions and capture permissions in the [desktop adapter](../src/crates/orbit-app/src/agent_run.rs).
- [x] Recheck click targets, distinguish attempts from confirmed steps and bound retries in the [control loop](../src/crates/orbit-agent/src/run.rs). Cover moved targets, stalled windows and repeat actions with synthetic tests.
- [x] Add Pause, Resume and Cancel to the [progress card](../src/ui/agent/agent.html). Test [card controls](../tests/agent-hud.cjs) and require fresh plan approval when the active app changes during a pause.
- [x] Pass Windows and Linux CI and publish Windows x64 and Linux x64/ARM64 packages.

**Live acceptance checks still open**

- [ ] In a disposable test app on Windows, X11 and GNOME Wayland, find a control, enter synthetic text and verify the result without screenshots. Confirm unavailable controls never broaden capture permissions.
- [ ] Simulate a moved target, a stalled window and repeated failed steps on live desktops. Confirm state rechecks, stopping within existing limits, and reporting the last confirmed step without repeating a completed side effect.
- [ ] Pause before a step (`Ctrl+Alt+P` or Pause button), change the foreground app and resume. Confirm focus and plan revalidation, password blocking, risky-step approval and `Esc` preventing further input.

## 1.8.0 · Multi-model Agent

### 18. Independent control model selection

**Released on 2026-12-27 UTC** in [v1.8.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.8.0) via [PR #51](https://github.com/buihuynhhung/orbit/pull/51). See [CI and package verification](PROJECT_STATUS.md#180-multi-model-agent) and [provider capabilities](ARCHITECTURE.md#control-model-adapters-180).

**Shipped**

- [x] Add independent `agentProvider` (default `gemini`) and `agentModel` settings in [settings.rs](../src/crates/orbit-core/src/settings.rs) and route/capability helpers in [control_model.rs](../src/crates/orbit-core/src/control_model.rs).
- [x] Implement the shared `ControlModel` trait and `BoundControl` in [control.rs](../src/crates/orbit-agent/src/control.rs) with Gemini, OpenAI/Custom, Anthropic and Ollama adapters plus Ollama `/api/show` vision probing.
- [x] Wire route binding, key-change checks and destination display into [agent_run.rs](../src/crates/orbit-app/src/agent_run.rs), [agent.html](../src/ui/agent/agent.html) and [settings.html](../src/ui/settings/settings.html), with 14 new keys across all seven translation tables.
- [x] Pass automated loopback conformance, safety, route-switch, HUD, settings and release-floor checks (see [project status](PROJECT_STATUS.md#180-multi-model-agent)).

**Acceptance**

- [x] Complete the same synthetic task with at least two supported adapters (scripted replies from Gemini, OpenAI, Anthropic, Ollama and Custom fixtures mapped to the expected pixel; changing the control model leaves chat and action settings unchanged). Live provider accuracy, latency and cost benchmarks remain open below.
- [x] Reject unsupported inputs, malformed steps and unavailable models before execution. Every adapter passes the same approval, password, cancellation and action-limit tests.
- [x] Switch endpoints during an active task using two loopback receivers. Verify the new endpoint receives no prior screenshots, control data or task history without preview and fresh consent. A provider failure never silently redirects a task.
- [ ] Run live provider benchmarks and desktop acceptance checks on Windows, Linux X11 and GNOME Wayland to record real targeting accuracy, latency and cost per qualifying adapter.

## 1.9.0–1.9.3 · MCP in Chat

### 19. Model Context Protocol client and tool permissions

**Current release.** [1.9.3](PROJECT_STATUS.md#193-mcp-in-chat) shipped on 2026-12-28 UTC. The Chat toggle and server mentions replace the earlier manual drawer and tool shortcuts. Server management stays in Settings.

**Initial release on 2026-12-27 UTC** in [v1.9.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.0) via [PR #53](https://github.com/buihuynhhung/orbit/pull/53). See [CI and package verification](PROJECT_STATUS.md#190-mcp-integration).

**Scope.** Add an MCP client with server configuration, connection status, tool discovery and per-server, per-tool permissions in [Settings](../src/ui/settings/settings.html). Preview the destination and arguments before external changes. Support timeouts, cancellation, disconnect and revocation. Treat server descriptions and tool results as untrusted input.

**Acceptance**

- [x] Connect two mock servers exposing identically named tools. Discovery executes nothing. Granting access on one server leaves the other blocked, including after restart.
- [x] Preview a write to a synthetic resource. Denial sends no call. Approval applies only to the reviewed server, tool and arguments. Changing any of them invalidates approval.
- [x] Simulate a timeout after a write, disconnect and revoke permission. Report an uncertain outcome without replaying the write. Ignore late results and block subsequent calls until reauthorized.
- [x] A tool result requesting additional access cannot grant it or trigger another action. Verify credentials stay out of model input, logs and conversation history.
- [x] Exercise Composio search and execution with a loopback server and simulated model. Denial, cancellation or an uncertain result stops the turn.
- [x] Check default Off, automatic selection, duplicate server names, a one-message @ selection, Esc denial and reset on revocation in the embedded Chat tests. Exercise narrow and RTL layouts in isolated Edge.
- [ ] Check focus, keyboard navigation and permission changes on native Windows, Linux X11 and GNOME Wayland desktops. Use a disposable account and synthetic data for a live server check. Record the OS, server and observed result.

## Ring-first

Orbit 2.0 puts the selected text and the pointer at the center of the workflow. The Clean Cut PR removes Computer control (`orbit-agent`), the corner mascot, the Companion panel, and Voice Companion while keeping Chat, Voice (TTS/STT/Dictation/Offline Whisper), Profiles, Privacy Center, and MCP.

5. **Clean Cut** (`orbit-2.0/clean-cut`, PR #63): Remove `orbit-agent`, `agent_run`, `companion_win`, `companion_voice`, mascot UI/settings, Chat "Do it", and voice computer-control dispatch; salvage `orbit-core::shortcuts` and `orbit-core::cursor_context`.
6. **Next — Context-on-Ring & MCP-on-Ring**: Reuse `cursor_context` for opt-in active-window actions (**Insert into `<app>`** / **Type into `<app>`**, never pressing Enter), and add `ActionKind::Mcp` so MCP tools can run directly from the Ring with inline Result Card review.

1. **Ring-first** (current). Teach selection and Ctrl+Alt+Space first. Keep the character off until enabled, honor saved preferences and protect focus, selection, clipboard and app profiles.
2. **Smart Ring** (current opt-in slice). After the Phase 1.1 smoke check, test four local suggestions, More / Back and a typed Ask or Write in the existing menus. Keep configured profiles and custom actions. The smoke check did not measure native latency or DPI behavior.
3. **Result Card** (Windows test build). Review and refine beside the selection. Recheck the target immediately before explicit replacement.
4. **Native acceptance** ([Phase 4 checklist and changelog](RING-RC.md)). Henry reported successful Windows smoke checks for Phase 1.1, 2 and 3. Native matrix and warm p95 remain open. In a disposable session, check fresh and upgraded settings, app switches, clipboard restoration, Escape, keyboard navigation, multiple monitors and scaling on each supported desktop.

Proposed warm target is p95 ≤ 150 ms. After warm-up, measure at least 100 shortcut activations from hotkey receipt to the first visible menu frame. Report misses, cold starts and profile matching separately. Exclude provider time. The ignored `warm_ring_prepare_baseline` test measures in-memory menu preparation only.

### Phase 1 acceptance

The local Windows x64 debug fixture on the Phase 1 diff based on `60a86f1` measured p95 of 3.2 µs with defaults and 4.3 µs with a preselected profile (100 warm-ups and 1,000 samples each). This excludes shortcut delivery, app detection, selection capture, rendering and network requests. Native latency is still unmeasured.

In a disposable desktop with synthetic text and no live credentials, check the following before accepting Phase 1.

- Start a fresh portable copy. Check the tray, first tutorial step and absence of the character. Select text, press Ctrl+Alt+Space, navigate the Ring and dismiss with Escape. Check focus and selection in the source app.
- Repeat with two app profiles and an unmatched app. Switch windows while capture is pending. Check for stale text, late reordering and changes to an unrelated clipboard copy.
- Enable the character from the tray with Settings open. Check the shortcut, temporary hide, Settings opt-out and restart. Repeat with saved on/off values and a custom Ring shortcut.

### Phase 1.1 reliability gate

The local Windows x64 checks passed 597 Rust tests and 141 Node tests. Four Rust cases were ignored and two desktop probes were filtered. This is synthetic and loopback evidence only.

| Path | Evidence | Still to verify on a disposable desktop |
|---|---|---|
| Selection and Replace | Simulated window, PID, field, range, password and clipboard changes. Check the original field before and after staging. | Use two fields with identical text and two windows. Change focus or selection during capture and before Ctrl+Alt+V. Check the decoy and any newer clipboard content. Repeat with read-only, protected and rich-text controls. |
| Ring lifecycle | Rust rejects retired manual, confirmation, partial and result events. Node exercises the embedded bridge and all four menu styles with synthetic pointer and keyboard input. | Try Esc before capture, during review and while streaming. Reopen quickly, hold Enter, test the floating selection button and cancel the screen picker. Check that only an explicit Send approves. |
| Follow-up | Mock decisions cover already approved remote destinations, local to remote, cancellation, revocation and configuration changes. Loopback HTTP checks retained and omitted prior text. | Use isolated test endpoints. Check model-only changes, two paths at one host, denied transfers and exact review text. Compare the receiver payload with the approved fields. |

Windows requires a focused UIA TextPattern with one range and stable identity. Its field probe can wait up to 100 ms before rendering. Unsupported sources stop without synthetic Ctrl+C. X11 has only guarded PRIMARY reads and native Wayland may lack the required evidence. A voice result crossing endpoints requires a new request because the original voice instruction can include additional text. Warm hotkey-to-visible p95 remains unmeasured.

### Phase 2 Smart Ring evidence

Henry reported a successful Phase 1.1 quick smoke check. Phase 2 is opt-in beside the menu style. The default menu is unchanged. The initial display no longer waits for UI Automation to return a range. Local rules use selected text, code, log prefixes, greetings and OCR. Existing profiles take priority. Ask and Write start blank, with optional explicit inclusion of a verified selection or OCR text.

The Windows x64 offline run passed 609 Rust tests (4 ignored, 2 desktop probes filtered) and 151 Node tests. The tests cover migration, hidden and custom actions, profile order, More / Back, stable IDs, delayed capture, keyboard and pointer handling, cancellation and denial. The loopback fixture inspected one request per approved typed action and found no unchecked reference text. The debug preparation benchmark measured p95 of 13.9 µs for Smart Ring and 14.6 µs with a preselected profile over 1,000 warm samples each. This excludes hotkey delivery, profile lookup, capture and painting. Native p95 remains unmeasured.

Henry reported a successful quick Windows smoke check of Phase 2. The full checklist below still needs a disposable desktop, synthetic text and a local mock endpoint.

1. Enable Smart Ring and try Ctrl+Alt+Space in Notepad, Word, a browser and VS Code. Check text, code, logs, a matched profile, no selection and a protected field.
2. Use pointer, wheel, digits, arrows, Enter and Ctrl+Enter across Ring, Stack, Arc and Dock. Browse More and Back. Check custom children and verify that delayed results do not reorder a menu in use.
3. Exercise Ask and Write with the reference unchecked, then explicitly include selected text or OCR. Check the received body. Deny review, cancel with Escape and reopen. Verify no late result, paste or second send.
4. Measure warm hotkey-to-visible latency separately. Check scaling and placement on multiple monitors. Virtual controls sharing one native window are distinguishable only from the first UIA observation onward.

### Phase 3 Result Card

Windows x64 offline checks passed 611 Rust tests and 154 Node tests. Four Rust tests were ignored and the screen capture and foreground app probes were filtered. This covers synthetic input, the embedded page and bridge, and loopback HTTP. Native focus, clipboard, replacement, scaling and latency remain unverified.

- [x] Show the route and action, stream into the existing card and keep Copy and Refine for completed results. Ctrl+Alt+F opens refinement. Ctrl+Enter previews a typed request.
- [x] Keep the original request and latest answer. Add no window context. Require one-time review for a different provider, model or endpoint, including another path at the same host.
- [x] Show Before and After on verified transforms. Use Ctrl+Alt+V only after checking the original window, process, field, range and clipboard. Ask, Write, OCR and uncertain sources stay copy-only.
- [ ] Defer Undo. The current capture API verifies a selection before paste but cannot prove which range was inserted or that its contents are unchanged. Never issue a blind Ctrl+Z.

Use synthetic text and local mocks on an isolated Windows desktop for the outstanding checks.

1. Select a typo and run Fix. Inspect Before, After and a long answer. Check Ctrl+Alt+C and explicit Ctrl+Alt+V separately. Verify clipboard restoration.
2. Switch to an identical field or move the selection before replacement. Check that nothing is pasted. Repeat with Ask, Write, OCR and a protected field.
3. Try the three presets and a typed refinement. Inspect the wire data after each. Change only the model, then the endpoint. Deny, then retry and approve. Verify the one-time review and omitted previous answer.
4. Cancel a slow stream with Esc and reopen. Delay the old response, then simulate an error. Check focus, keyboard access and that only the new result can be copied.

## Deferred proposals

### 20. Coordinated voice, desktop and tool workflows

**Deferred beyond the Ring baseline.** Start with a text-only task using a mock MCP server. Check that denying a tool blocks dependent steps before adding voice and desktop control.

**Scope.** Combine profiles, privacy previews, model selection, optional history, voice, desktop control and MCP in one reviewable task. Show the proposed steps, data destinations and required permissions. Track confirmed outcomes and let users stop or revise a task. Keep each capability independently optional.

**Acceptance**

- [ ] In a disposable workspace, ask by voice to inspect a sample project's changes, run its approved tests and summarize results. Repeat by text with voice disabled. Compare the reported files and test outcomes with the fixture, including a deliberately failing test.
- [ ] Deny screen access or a tool call midway. Verify the denied step and dependent steps do not run, no alternative route bypasses the denial and Companion reports partial progress accurately.
- [ ] Cancel during a pending tool request or spoken reply. Verify capture and playback stop, no new actions start and late events cannot affect the next task. Resuming rechecks destinations and permissions.
- [ ] Upgrade a 1.x fixture with saved profiles, disabled computer control and temporary chat. Verify settings survive, no new permissions are granted and temporary content remains absent from storage. Repeat the supported local workflow with external traffic blocked.

## Release checks and deferred work

- [ ] For each milestone, demonstrate its workflows on Windows, Linux X11 and GNOME Wayland with synthetic data. Record platform limitations and verify safe fallback when a required capability is unavailable.
- [ ] Check a fresh install and an upgrade from the preceding supported release, translated notices, keyboard access and RTL layout. Link test results in the parity ledger and run the [release rehearsal](DEVELOPMENT.md) from P1 #7 before publishing.

**Unscheduled candidates.** Revisit the Custom Action Library, screenshot annotation and a global local-only mode separately. Opt-in AI memory needs its own review. Saving a conversation grants no permission to reuse it in other chats.
