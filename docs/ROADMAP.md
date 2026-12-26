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

## Proposed release sequence · 1.1.0 to 2.0.0

Each release targets one complete user workflow. The versions below are planning targets. Use the acceptance checks and linked evidence to track readiness. Reserve patch releases for fixes to shipped features.

| Version | Milestone | User outcome |
| --- | --- | --- |
| 1.1.0 | Smart Context | Configure a different action menu for each app. |
| 1.2.0 | Privacy & Control | Inspect and limit what leaves the device. |
| 1.3.0 | Model Freedom | Choose a model for the current chat. |
| 1.4.0 | Conversation History | Resume saved chats or keep a session temporary. |
| 1.5.0 | Offline Voice | Dictate and hear text without a cloud speech service. |
| 1.6.0 | Voice Companion | Speak with Companion and interrupt its replies. |
| 1.7.0 | Smarter Computer Use | Review, pause and recover multi-step desktop tasks. |
| 1.8.0 | Multi-model Agent | Choose a compatible control model independently of chat. |
| 1.9.0 | MCP Integration | Connect tools and control their permissions. |
| 2.0.0 | Intelligent Companion | Coordinate voice, context and approved tools in one task. |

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

## 1.5.0 · Offline Voice

### 15. Local speech recognition and playback

**Scope.** Add a local speech-to-text option alongside [Gemini transcription](../src/crates/orbit-providers/src/stt.rs). Evaluate `whisper.cpp` and `sherpa-onnx` with Vietnamese and English samples before choosing an engine. Support CPU inference first and evaluate optional GPU acceleration. Let users download, select and remove speech models. Expose offline playback through the existing [speech coordinator](../src/crates/orbit-app/src/speech.rs) and [Linux system speech](../src/crates/orbit-app/src/tts.rs). Show speech and chat destinations separately.

**Acceptance**

- [ ] With models installed, disconnect the network and transcribe and play back synthetic Vietnamese and English samples on CPU on Windows and Linux. Record transcript errors, latency, memory and model size against the same fixture set for each candidate.
- [ ] Interrupt a download, retry, select a model and restart. Verify the selection persists, incomplete files cannot load and deleting the active model prompts for a replacement.
- [ ] With a missing or corrupt model, show a recoverable error. Verify no audio or text reaches a cloud fallback. Sending a transcript to a remote chat model still follows the 1.2.0 destination rules.
- [ ] Cancel recording and playback independently. Verify [dictation](../src/crates/orbit-app/src/voice.rs) ignores late results and releases the microphone.

## 1.6.0 · Voice Companion

### 16. Two-way voice conversations

**Scope.** Connect [Companion](../src/crates/orbit-app/src/companion_win.rs) to speech recognition, voice activity detection and spoken replies. Show listening, thinking and speaking states. Offer explicit start, interrupt, mute and end controls. Continuous conversation requires an explicit choice each session.

**Acceptance**

- [ ] Use two scripted utterances separated by silence. Each produces one turn, the displayed state tracks recording and playback, and the microphone indicator remains visible while recording.
- [ ] Interrupt an answer and ask a second question. Playback stops, the old reply cannot resume and speaker output does not become another user turn.
- [ ] Mute, end the session, hide Companion or revoke microphone permission while listening. Verify capture stops, late audio is discarded and reopening does not resume listening automatically.
- [ ] With local recognition, a local chat model and offline speech selected, complete a conversation without external traffic. Switching to a remote destination requires consent before any transfer.

## 1.7.0 · Smarter Computer Use

### 17. Desktop control and multi-step recovery

**Scope.** Improve the existing [control loop](../src/crates/orbit-agent/src/run.rs) and [desktop adapter](../src/crates/orbit-app/src/agent_run.rs). Prefer Windows UI Automation and Linux AT-SPI controls when available. Check the result of each action before continuing. Allow users to inspect progress, pause, resume or cancel. Preserve [action limits and safety checks](../src/crates/orbit-core/src/agent.rs).

**Acceptance**

- [ ] In a disposable test app, find a control, enter synthetic text and verify the result. With sufficient accessibility data, complete the task without screenshots. Unavailable controls never broaden capture permissions.
- [ ] Simulate a moved target, a stalled window and repeated failed steps. Recheck state before retrying, stop within existing limits and report the last confirmed step without repeating a completed side effect.
- [ ] Pause before a step, change the foreground app and resume. Revalidate focus and the plan before continuing. Password fields remain blocked, risky steps require approval and Esc prevents further input.

## 1.8.0 · Multi-model Agent

### 18. Independent control model selection

**Scope.** Separate control model selection from chat and per-action settings. Extend the [current Gemini integration](../src/crates/orbit-agent/src/vision.rs) behind a common adapter contract. Evaluate Gemini, OpenAI, Claude and local vision models against the same tasks. Publish supported capabilities and measured trade-offs for the adapters that qualify.

**Acceptance**

- [ ] Complete the same synthetic task with at least two supported adapters. Record task success, targeting accuracy, latency and cost where measurable. Changing the control model leaves chat and action settings unchanged.
- [ ] Reject unsupported inputs, malformed steps and unavailable models before execution. Every adapter passes the same approval, password, cancellation and action-limit tests.
- [ ] Switch endpoints during an active task using two loopback receivers. Verify the new endpoint receives no prior screenshots, control data or task history without preview and fresh consent. A provider failure never silently redirects a task.

## 1.9.0 · MCP Integration

### 19. Model Context Protocol client and tool permissions

**Scope.** Add an MCP client with server configuration, connection status, tool discovery and per-server, per-tool permissions in [Settings](../src/ui/settings/settings.html). Preview the destination and arguments before external changes. Support timeouts, cancellation, disconnect and revocation. Treat server descriptions and tool results as untrusted input.

**Acceptance**

- [ ] Connect two mock servers exposing identically named tools. Discovery executes nothing. Granting access on one server leaves the other blocked, including after restart.
- [ ] Preview a write to a synthetic resource. Denial sends no call. Approval applies only to the reviewed server, tool and arguments. Changing any of them invalidates approval.
- [ ] Simulate a timeout after a write, disconnect and revoke permission. Report an uncertain outcome without replaying the write. Ignore late results and block subsequent calls until reauthorized.
- [ ] A tool result requesting additional access cannot grant it or trigger another action. Verify credentials stay out of model input, logs and conversation history.

## 2.0.0 · Intelligent Companion

### 20. Coordinated voice, desktop and tool workflows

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
