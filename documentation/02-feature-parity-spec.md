# 2. Feature parity spec

Baseline: Orbit 0.0.18. Status values: `todo`, `wip`, `done`, `verified` (done and passing its parity check). Every row starts at `todo`.

## 2.1 Features

### Core flow

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-01 | Tray app, single instance | Tray icon (planet with a ring, white or black glyph to match the taskbar). A second launch opens Settings in the running instance. Tray menu has Quit, Settings, tutorial, restart-to-update when ready | done |
| F-02 | Global ring shortcut | `Ctrl+Alt+Space` default. First tutorial step shows the configured shortcut. Rebindable. Registered on start, released on quit | done |
| F-03 | Selection capture | Ring queues observation before display and validates the result off the event loop. Windows uses a single UIA range bound to the original window, PID and field. X11 requires a matching PRIMARY owner and version. No simulated copy on an uncertain source. | fixture only |
| F-04 | Ring menu | Default menu with 8 actions then Screenshot and Screen text (10 entries). Opens at the pointer and follows it. Non-activating. Keys 1-9, arrows, Enter, Esc | done |
| F-05 | Stack menu | Vertical list beside the pointer, chosen in Settings, General | done |
| F-06 | Action ordering | Actions ordered by what was selected: word, sentence, paragraph, code, URL (selection-kind rules) | done |
| F-06a | Smart Ring (optional) | Four actions plus More / Back in all four layouts. Status distinguishes reading, selected text, empty, unavailable and OCR. Local priorities respect profiles and freeze on interaction. | Rust fixtures and JS synthetic events, native pending |
| F-06b | Ask and Write | Manual entry with explicit selection or OCR opt-in. No automatic replacement. Destination reviews and cancellation apply. | JS manual pane, Rust mock review and loopback HTTP, native pending |
| F-07 | Result card | Streams for every provider. Fixed size, Show full answer and Show less, Follow up and Copy buttons with shortcuts printed on them | done |
| F-08 | Popup follow and auto-close | Follows the pointer until text exceeds the box. Auto-close after N seconds (default 10, 0 = never, max 120) | done |
| F-09 | Follow-up | Ctrl+Alt+F. A different endpoint requires one-time review of prior input, question and optional previous output. A model change alone keeps the same destination. | loopback only |
| F-10 | Copy | `Ctrl+Alt+C` copies and closes | done |
| F-11 | Replace in place | Ctrl+Alt+V only on Windows for verified editable selections after Translate, Rewrite, Fix or Simplify. Other results are copy-only. | fixture only |
| F-12 | Close | `Ctrl+Alt+D` or Esc. Shared Esc stack across windows | done |
| F-13 | Paste box | Fallback text input when no selection can be read | done |
| F-14 | Pointer highlight | Four corner brackets flash around the pointer when a shortcut fires; optional | done |

### Actions

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-20 | Built-in actions | Translate, Explain, Examples, Synonyms, Rewrite, Summarize, Fix, Simplify with the exact prompts in section 2.5 | done |
| F-21 | Edit built-ins | Rename, edit prompt, hide (delete) and restore, reset. Only differences from default are stored | done |
| F-22 | Custom actions | Up to 4, name plus prompt. `{language}` placeholder. Also open a website or start a program (#68), or press a shortcut in the app in front (#106). Each shows an icon picked in Settings, or the icon of its type (#103) | done |
| F-23 | Per-action provider and model | Empty falls back to the global choice | done |
| F-24 | Rewrite tone | Default, Formal, Casual, Short. A user-edited Rewrite prompt always wins | done |
| F-25 | Translate target | 111 languages, searchable list, right to left included | done |

### Providers

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-30 | Anthropic | Streaming, default model `claude-haiku-5-5`. Text and attachments | done |
| F-31 | Google Gemini | Streaming, default model `gemini-flash-lite-latest` | done |
| F-32 | OpenAI | Streaming, default model `gpt-6-luna` (reasoning off) | done |
| F-33 | Ollama | Loopback `127.0.0.1:11434`, default `qwen3.5:4b` (thinking off), no key | done |
| F-34 | Test connection | Settings, AI provider button | done |
| F-35 | Key storage | Encrypted with Windows DPAPI, separate from settings, never logged, never sent to the UI | done |
| F-36 | Dev key fallback | `ORBIT_API_KEY`, `GEMINI_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, never persisted | done |

### Chat

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-40 | Chat window | `Alt+Q` default (a single F-key allowed, never a bare letter). Opens centered on the active screen | done |
| F-41 | Chat behavior | Streams conversation turns to the displayed provider and host. After a destination change, start a new chat or switch back. Enter sends, Shift+Enter inserts a newline. Stop, New chat, Copy under each answer, file attachments. See [destination tests](../tests/chat-privacy.cjs). | done |
| F-42 | Chat persistence | Kept only until New chat or quit by default (never written to disk). Opt-in local Conversation History (1.4.0) is recorded as an allowed difference in [01](01-vision-and-scope.md) §1.5; Temporary Chat always bypasses storage. | done |

### Voice and audio

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-50 | Read aloud | `Ctrl+Alt+R`; again or Esc to stop. Speech chip follows the pointer | done |
| F-51 | Translate and read | `Ctrl+Alt+T` | done |
| F-52 | TTS engines | System voices marked as local (`localService === true`) plus Gemini, OpenAI, ElevenLabs, Fish Audio and VieNeu. Per-provider voice IDs, DPAPI/Secret Service keys, speed 0.5-2, explicit voice refresh, redirect rejection and cloud consent prompt before preview or spoken reply | done |
| F-53 | Voice commands | Off by default. Hold `Ctrl+Alt+M`, speak, release. Gemini recognition by default; optional local `whisper.cpp` (`whisper-small-q5-1` / `ggml-small-q5_1.bin`, `181.3 MiB`, MIT) with SHA-256 two-slot storage, explicit Download/Cancel/Retry/Select/Remove and no cloud fallback. Selection read only if the request refers to it (English, French, Spanish, German, Arabic phrasing) | done |
| F-54 | Mic chip and recorder | Level meter chip. For shortcuts the mic opens only while held. Chat uses explicit click dictation. Audio is transient and never saved | done |
| F-55 | Read voice answers aloud | Off by default. All of a short answer, else first paragraphs up to about 800 characters | done |
| F-56 | Voice-first Esc | Esc stops voice first, a second Esc closes the card | done |

### Screen tools

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-60 | Screenshot | Drag a rectangle on any monitor, Esc or right click cancels. Copies to clipboard. Optional save to Pictures\Orbit (off by default) | done |
| F-61 | Screen text | Drag a rectangle, Windows OCR (installed OCR languages), then the ring opens on the text. No cloud call for the picture | done |

### Computer control (experimental)

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-70 | Trigger | Hold `Ctrl+Alt+A`, or a voice command that opens with computer, agent, orbit do, take control | done |
| F-71 | Plan and approval | Plan shown, approved once with Enter. Max 12 plan steps | done |
| F-72 | Execution loop | Real mouse and keyboard through SendInput. Max 25 steps, stops on 3 identical repeats, type text max 500 chars, model coordinates on a 0-1000 grid | done |
| F-73 | Safety | Risky steps ask again. Esc stops at any time. Password fields refused. Only Win and Win+D allowed as Windows-key combos | done |
| F-74 | Control model vision | When the model needs to look, the front app's control names go to the selected control model, or a screenshot when they are not enough and the model supports images (not for opening an app or a website, #77); disclosed in Settings | done |
| F-76 | Control model | Provider and model chosen independently under Settings → Voice (Gemini default, OpenAI, Anthropic, Ollama, Custom). Custom is accessibility-only; Ollama checks `/api/show` for `vision`; mid-task route/key changes stop without sending to the new endpoint; plan card displays destination and scope | done |
| F-75 | Visuals | Brackets glide to each target, working chip | done |

### Setup and upkeep

| ID | Feature | Behavior to match | Status |
|---|---|---|---|
| F-80 | Settings window | Tabs General, AI provider, Voice, History, Actions, Profiles, Privacy and About. The only window that edits configuration | done |
| F-81 | History | Off by default. Entries deleted after 7 days. Search, copy, delete | done |
| F-82 | First-run tutorial | Pointer tutorial, 27 steps, replay from Settings, About or tray | done |
| F-83 | Interface languages | English, French, Spanish, German, Arabic, Persian, Turkish, Simplified Chinese (#104). `system` follows Windows. RTL layout for Arabic and Persian | done |
| F-84 | Themes | System, Light (pearl glass, blue accent), Dark (strict black and white) | done |
| F-85 | Start with Windows | Opt-in | done |
| F-86 | Update check | Startup and daily, background download, restart now or later dialog at most once a day, tray tooltip, restart from tray and About. Off means no request | done |
| F-87 | Navigation and permission lock | No window can navigate away or ask for permissions (hardening) | done |
| F-88 | Logs | Never contain user text or keys | done |

## 2.2 Windows

| Window | Focusable | Purpose |
|---|---|---|
| Ring / Stack menu | No | Action picker; takes no mouse input |
| Result card | Only while the follow-up input is open | Loading, streamed answer, error, notice |
| Paste box | Yes | Manual input |
| Settings | Yes | Six tabs |
| Chat | Yes | Conversation |
| Speech chip | No | Follows the pointer, plays audio |
| Recorder | No, hidden | Microphone only |
| Tutorial overlay | No (clicks work) | First-run tour |
| Pointer brackets | No | Flash on shortcut |
| Region picker | No (gets the mouse) | One per display |
| Agent chip | No | Plan, confirm, working |
| Update dialog owner | Hidden 1x1 | Keeps the restart dialog in front |

## 2.3 Shortcuts and defaults

| Shortcut | Setting | Default |
|---|---|---|
| Open ring | `shortcut` | `Control+Alt+Space` |
| Read aloud | `speakShortcut` | `Control+Alt+R` |
| Translate and read | `translateShortcut` | `Control+Alt+T` |
| Chat | `chatShortcut` | `Alt+Q` |
| Voice commands (hold) | `voiceShortcut` | `Control+Alt+M` |
| Computer control (hold) | `agentShortcut` | `Control+Alt+A` |
| Follow up / Copy / Replace / Close | fixed, popup-owned | `Ctrl+Alt+F` / `C` / `V` / `D` |

Clash rules: popup chords `Ctrl+Alt+C/D/F/S/V` are reserved. Settings migration swaps in fallbacks (`Control+Alt+Shift+R/T/M/A`, `Alt+Shift+Q`) rather than resetting the file. The accelerator grammar (key set, one strong modifier required, no duplicates) is ported exactly.

Other defaults: target language English, UI language system, provider gemini, model empty (provider default), TTS gemini, speed 1, history off, theme system, popup follows pointer on, auto-close 10 s, menu ring, highlight on, save screenshots off, rewrite tone default, check updates on, voice commands off, read voice answers off, computer control off, start with Windows off.

## 2.4 Settings fields

The Rust `Settings` struct serializes to the same JSON field names as Orbit: `language`, `uiLanguage`, `shortcut`, `provider`, `model`, `autoStart`, `speakShortcut`, `translateShortcut`, `ttsProvider`, `voice`, `rate`, `history`, `customActions`, `builtinOverrides`, `theme`, `popupFollowPointer`, `popupAutoCloseSeconds`, `menuStyle`, `checkUpdates`, `rewriteTone`, `highlightPointer`, `saveScreenshots`, `voiceCommands`, `voiceShortcut`, `chatShortcut`, `voiceReadAnswer`, `agentShortcut`, `agentControl`, `agentProvider`, `agentModel`. Older files default to Gemini with an empty model ID, which selects the provider default. Unknown fields are preserved on write. A BOM at the start of the file is tolerated on read.

SCP-01 adds `contextProfiles` with `enabled` (default `false`) and `profiles` (default `[]`). Each profile stores `id`, `name`, `applications` and ordered `actionIds`. The [core resolver](../src/crates/orbit-core/src/profiles.rs) compares trimmed identifiers using ASCII case-insensitive equality. It returns no override for an unmatched app or when none of the referenced actions are visible.

SCP-02 adds [local foreground detection](../src/crates/orbit-app/src/profile_lookup.rs) on menu open. Windows accepts names with or without the final `.exe`. Linux preserves dotted executable names. Missing, blocked, changing, ambiguous or late samples give no match. Check native Windows, X11 and GNOME Wayland behavior in disposable sessions.

SCP-03 applies profile order to Ring, Stack, Arc and Dock. [Menu state tests](../src/crates/orbit-app/src/menu_tests.rs) cover fallback, OCR and late captures. [Page tests](../tests/profile-menu.cjs) exercise the embedded scripts with synthetic pointer events. Native focus, shortcut, wheel, Esc and release behavior still need desktop checks.

SCP-04 adds Settings → Profiles with explicit Save and Cancel. [Draft tests](../tests/profile-settings.cjs) cover reassignment, duplication, ordering, limits, failed saves and changes from the Actions tab. In a disposable session, check running-app discovery, manual entry, drag and keyboard reordering, RTL and persistence. Remove an assignment and confirm the next menu falls back to global actions.

SCP-05 adds editable Coding, Writing and Messaging templates. [Settings IPC tests](../src/crates/orbit-app/src/settings_ipc.rs) check their initial action order and preservation of existing settings. Check that each localized draft starts with no app assignments, supports custom actions and can be cancelled without changing the next draft.

PC-02 groups sharing, exclusions and revocation under Advanced settings. For text actions, follow-ups, Chat and Companion, Ask when needed skips loopback and remembers remote destinations on confirmation. Always ask reviews every send. Always accept skips ordinary prompts without saving approvals. Manual previews and history transfers remain single-use. Legacy remote mode upgrades to Always ask. Native desktop verification remains open. Check [host revocation and restart](../src/crates/orbit-app/src/store.rs), [stale confirmation IDs](../src/crates/orbit-app/src/pipeline.rs) and the [Settings bridge](../tests/privacy-settings.cjs). The saved preview mode determines automatic review eligibility in the core. PC-04 owns the review screen. On a disposable desktop, confirm that switching between General and Privacy retains consent choices, a revoked destination prompts again and an old card cannot approve a newer request.

PC-03 adds [application exclusions](../tests/privacy-exclusions.cjs) independently of profile matching. Check [restart with profiles on and off](../src/crates/orbit-app/src/store.rs), [capture and accessibility counters](../src/crates/orbit-app/src/companion_win.rs), [loopback payloads](../src/crates/orbit-app/src/pipeline.rs) and [display confirmation](../src/crates/orbit-app/src/screen_share.rs). Windows automated tests use synthetic windows and the Edge Settings check uses mock IPC. Native desktop checks remain open. On Windows and X11, switch between allowed and excluded programs during capture and check that no stale image, text or title reaches the provider. On GNOME Wayland, Companion window capture stays disabled. An unverifiable window must supply no automatic context. On all three, check that cancelling explicit display sharing adds no attachment.

PC-04 adds a shared [review card](../src/ui/result-popup/result.html). Check the [one-shot review and loopback tests](../src/crates/orbit-app/src/pipeline.rs), [decision IPC](../tests/privacy-preview.cjs), [four menu styles](../tests/profile-menu.cjs), [Chat draft and image](../tests/chat-privacy.cjs) and [Companion draft](../tests/companion-turns.cjs). Headless Edge with synthetic IPC covered all eight languages, collapsed content, image rendering, keyboard controls, light and dark themes and RTL. Native focus and clipboard checks remain open. On disposable Windows, X11 and Wayland sessions, check Ctrl+Enter, Ctrl+Alt+F, Esc ownership, source focus and clipboard restoration. Confirm that closing a review leaves a new destination unapproved.

PC-05 adds [per-request exclusions](../src/crates/orbit-core/src/privacy.rs). The [pipeline tests](../src/crates/orbit-app/src/pipeline.rs) exercise two loopback HTTP receivers, unchanged filtered content on retry after a 503 response (streaming may fall back to a regular response), changed Custom paths, stale decisions and Chat and Companion destination boundaries. The [bridge test](../tests/privacy-preview.cjs) checks omission IDs. Headless Edge with mock IPC covered keyboard selection, file-only messages, double Send, Cancel and linked history files in all eight languages. Native desktop testing remains open. Check that revoking window access during review cannot send a pending capture or reactivate the sharing chip.

MS-01 adds a pure in-memory [conversation routing model](../src/crates/orbit-core/src/chat_route.rs) for full Chat (F-41/F-42). It separates endpoint identity (provider, scheme, host, port and Custom path) from model ID, distinguishes following Settings from an explicit choice, and models New chat, hide/reopen, Settings saves and Companion handoff without changing persisted settings, approvals, UI or non-Chat routes.

MS-02 adds a Rust-owned [Chat provider and model catalog](../src/crates/orbit-app/src/chat_models.rs) exposed through `chat-models` and `chat-models-refresh` in [bridge.js](../src/ui/bridge.js). Opening the catalog uses local settings and key presence only; only an explicit refresh queries configured Ollama or Custom model endpoints without starting downloads or sending conversation data. Out-of-order or stale refreshes for previous providers or URLs are discarded, and forged IDs, arbitrary URLs, secrets and private URL paths are excluded from IPC.

MS-03 adds the Chat header provider and model picker in [chat.html](../src/ui/chat/chat.html) connected through `chat-select`, `chat-select-default`, `chat-new` and `chat-review` in [bridge.js](../src/ui/bridge.js) and [main.rs](../src/crates/orbit-app/src/main.rs). The picker shows provider, host, port, local/remote status and effective model, distinguishes conversation overrides from global defaults, closes on Esc before the Chat window while preserving draft/attachments/scroll/selection, and disables switching during dictation, pending review and streaming. See [chat-privacy.cjs](../tests/chat-privacy.cjs).

CH-01 adds the pure [conversation history core](../src/crates/orbit-core/src/chat_history.rs) and `chatHistory` (default `false`) / `chatHistoryRetentionDays` (default `30`, valid `0|7|30|90`) fields in [settings.rs](../src/crates/orbit-core/src/settings.rs). It defines sanitized text-only persistence (stripping raw attachments, screenshots, audio and credentials), SHA-256 destination fingerprints via [chat_route.rs](../src/crates/orbit-core/src/chat_route.rs) so private Custom URL paths are never persisted, pin-aware sorting and retention pruning, search, rename, delete and fail-closed document parsing. UI and disk persistence remain unchanged until CH-02–CH-04.

CH-02 adds atomic `chat-history.json` persistence in [store.rs](../src/crates/orbit-app/src/store.rs) (separate from `history.json`, private `0o600` mode on Unix, fail-closed on corrupt files, staged writes preserving prior records on I/O failure), `settings-chat-history-clear` in [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs) and [bridge.js](../src/ui/bridge.js), and the separate Conversation history controls in Settings → History ([settings.html](../src/ui/settings/settings.html)) across all eight languages.

CH-03 wires the Conversation History and Temporary Chat lifecycle into [main.rs](../src/crates/orbit-app/src/main.rs), [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs), [companion_win.rs](../src/crates/orbit-app/src/companion_win.rs) and [bridge.js](../src/ui/bridge.js): `chat-temp` and `chat-history-{list,open,rename,pin,delete,clear}`, non-retroactive session persistence, Temporary Chat bypass, atomic save on native `Ev::ChatCompleted` before the page receives `chat-done` with recoverable error reporting, and origin-fingerprint restoration on resume so destination changes enforce 1.3.0 transfer boundaries.

The 1.4.1 regression suite covers interrupted turns, clear and opt-out in [chat_saves.rs](../src/crates/orbit-app/src/chat_saves.rs), reviewed transfers and resumed requests on loopback in [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs), and recovery at 100 pinned conversations in [store.rs](../src/crates/orbit-app/src/store.rs). [Chat privacy](../tests/chat-privacy.cjs) and [history](../tests/chat-history.cjs) tests exercise the embedded page with synthetic IPC events. See [project status](../docs/PROJECT_STATUS.md) for remaining desktop checks.

CH-04 adds the Conversation History drawer (search, resume without sending, inline rename, pin/unpin, delete, clear all) and Temporary Chat controls/banner to [chat.html](../src/ui/chat/chat.html) with Esc-first dismissal, RTL-safe logical CSS, busy-state gating and translations across all eight languages.

CH-05 adds end-to-end UI tests in [chat-history.cjs](../tests/chat-history.cjs) and upgrade/leak-audit tests in [store.rs](../src/crates/orbit-app/src/store.rs) covering Temporary Chat, drawer search/rename/pin/delete/clear, Esc-first dismissal, zero-request resume, destination-change transfer review enforcement, 1.3.0 upgrade defaults, and absence of raw attachments or private Custom URL paths on disk.

MS-04 binds each Chat turn's ID, explicit or default route, approved content and cancellation token across [main.rs](../src/crates/orbit-app/src/main.rs), [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs) and [privacy.rs](../src/crates/orbit-core/src/privacy.rs). Loopback tests verify header, preview and outbound payloads across two servers, same-destination model switches, New chat default reset, stale key/endpoint/approval invalidation without fallback, cancellation isolation and failure recovery. Cross-destination history stays blocked until MS-05.

MS-05 adds destination-boundary controls and one-time transfer reviews across [privacy.rs](../src/crates/orbit-core/src/privacy.rs), [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs), [chat.html](../src/ui/chat/chat.html) and [result.html](../src/ui/result-popup/result.html). Switching destinations defaults to empty context (holding prior turns, attachments and cached app/title metadata back), warns before local-to-remote switches, keeps per-destination history separate across A → B → A switches, blocks unsupported content (such as PDFs on Ollama) and enforces mandatory one-time transfer preview in Rust even in Standard mode or for approved hosts.

### MS-06 release readiness

**Partial · 2026-12-25 · Windows x64 working tree.** See [build results](../docs/PROJECT_STATUS.md) and [remaining acceptance criteria](../docs/ROADMAP.md#ms-06--privacy-audit-regression-and-release-validation). Native desktop parity and hosted CI dry-run remain open.

| Check | Evidence and limits |
|---|---|
| Routing & catalog | [chat_route.rs](../src/crates/orbit-core/src/chat_route.rs) covers endpoint identity (scheme, host, port, Custom base path), lifecycle transitions, Settings saves and Companion handoff. [chat_models.rs](../src/crates/orbit-app/src/chat_models.rs) tests all five providers, key presence, local-only open, explicit Ollama/Custom refresh, timeouts, malformed/empty responses, out-of-order/stale discards, forged ID rejection and absence of secrets or private URL paths. |
| Dispatch, cancellation & transfer | [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs) and [privacy.rs](../src/crates/orbit-core/src/privacy.rs) test two loopback servers for streamed and non-streamed fallback requests, same-destination model switching, New chat default reset, revoked approvals/removed keys/missing endpoints without fallback, empty-context stripping (no prior turns, attachments or cached app/title metadata), mandatory one-time transfer preview, unsupported PDF blocking on Ollama and replay rejection. |
| Upgrade & retention | [store.rs](../src/crates/orbit-app/src/store.rs) tests 1.2.x upgrade preservation (providers, per-action routes, profiles, exclusions, approvals, preview mode) and confirms chat overrides and transfers never persist to disk across restart. |
| UI & i18n | [tests/chat-privacy.cjs](../tests/chat-privacy.cjs) and the full 50-test JS suite cover picker selection, override vs default badges, Esc-first dismissal with draft/attachment/scroll/selection/focus preservation, busy/dictation/review locks, local-to-remote warning, empty-context default, Cancel switch and reviewed transfer. All 7 locale tables in `data/i18n/` pass [i18n.rs](../src/crates/orbit-core/src/i18n.rs) checks. Native WebView2/WebKitGTK visual inspection (light, dark, RTL, narrow windows) remains open. |
| Release | [tests/test_release_workflow.py](../tests/test_release_workflow.py) failed against the 1.2.0 floor and passed (14/14) after updating [set_version.py](../scripts/set_version.py) to 1.3.0. Local Windows release builds of `orbit-app` and `orbit-setup` succeeded. Hosted CI rehearsal (`dry_run=true`, `bump=auto`) on the exact release PR commit remains open. |

### PC-06 release readiness

**Partial · 2026-12-24 · Windows 11 x64 working tree.** See [build results](../docs/PROJECT_STATUS.md) and [remaining acceptance criteria](../docs/ROADMAP.md#pc-06--privacy-audit-regression-and-release-validation). Native parity is still open.

| Check | Evidence and limits |
|---|---|
| HTTP payloads | [Pipeline tests](../src/crates/orbit-app/src/pipeline.rs) compare preview fields and received Custom requests across two loopback ports, four flows, three modes and manual review on/off (48 cases). The harness injects review decisions. PC-01–05 tests cover cancellation, stale confirmation, exclusions, removed attachments, changed destinations, duplicate decisions and retry. |
| Destination boundary | A synthetic 307 replay reached a second receiver before the fix. [Provider clients](../src/crates/orbit-providers/src/lib.rs) now decline HTTP redirects. The regression requires a failed request and no second delivery. After one intermittent Windows matrix failure, the fixture prefers IPv6 with IPv4 fallback and waits for peer shutdown. Four focused runs and the filtered workspace rerun passed. |
| Retention and recovery | The test store contained only settings without synthetic markers, no history or approvals. No marker appeared in focused test output with capture disabled. [Store tests](../src/crates/orbit-app/src/store.rs) reopen synthetic 1.1.x settings, preserve profiles and approvals, check opt-in defaults, persist new choices and prevent overwriting malformed data. This covers fixture storage and recovery, not an installed upgrade or system-wide file inspection. |
| UI | Headless Edge with mock IPC exercised keyboard input, linked files, file-only drafts, Cancel and double Send across eight languages including RTL, with light and dark samples. Native WebView focus and shortcuts remain untested. |
| Release | [Version tests](../tests/test_release_workflow.py) failed against the old floor and passed after the change. The local selector alone cannot verify CI packaging. |

Before sign-off, use synthetic data in disposable Windows 10/11, X11 and GNOME Wayland sessions. Upgrade from 1.1.x, restart, simulate a failed save, revoke access during review and inspect logs, history and temporary files for omitted or cancelled markers. Recheck all four menus, custom actions, overrides, clipboard restoration, focus, Esc, screen tools, Chat, Companion, voice and computer control. Record unsupported paths separately. Run [release](../.github/workflows/release.yml) on the exact PR SHA with `dry_run=true` and `bump=auto`. Require 1.2.0, Windows and Linux x64/ARM64 builds, 12 checksum-verified downloads, skipped publication and no new tag or release.

## 2.5 Prompts

Ported verbatim into golden files under `data/golden/prompts/`. They come from `src/actions.ts` (`DEFAULT_PROMPTS`, `TONE_PROMPTS`). Any edit needs the owner's approval, because it changes answers.

## 2.6 Privacy rules (must hold in Rust)

1. Nothing is sent until the user picks an action.
2. Selected text goes only to the chosen provider; never off the PC with Ollama.
3. Keys encrypted, never in plain files or logs. Logs never hold user text.
4. Clipboard used briefly to read the selection, then restored.
5. No account, no telemetry. History off unless turned on.
6. Screenshot and Screen text look at the screen only after the user drags an area. The picture is never sent anywhere.
7. Chat sends only on Send and keeps nothing on disk.
8. Microphone open only while the voice keys are held. Audio never recorded, stored or logged.
9. Computer control off by default; never types into password fields.

## 2.7 Status notes (after Phase 6)

`done` means implemented and exercised on the owner's PC or by tests; it does not mean `verified`. Nothing is `verified` yet:
that needs the screenshot diffs and the manual checklist of [07](07-testing-and-parity.md) against the running Orbit 0.0.18.

Exercised by driving the real app (keyboard and mouse sent to a test window): ring, capture, streamed answer, replace in place,
clipboard restore, paste box, chat with streaming, Screenshot (clipboard and save), Settings in English and Arabic, the tutorial,
second launch opening Settings, and the installer, uninstaller and memory figures in `results/benchmarks.md`.

Built and covered by tests but **not exercised live** (they need a microphone, a speaker, real keys or an action on the PC that
should not be automated): hold-to-talk voice commands and chat dictation (F-53 to F-56), the three voice engines (F-50 to F-52),
Screen text on a real display (F-61: the OCR call was proven in Phase 0 and the picker with Screenshot), computer control
(F-70 to F-75: loop, guards and parsing are covered by 26 tests; the real mouse and keyboard were not let loose), and the
updater against a real release (F-86).

- F-05: live-checked in Stack with the mouse wheel change (#8) and at 150 and 200% Windows text size (#9).
- F-87: navigation and new windows are refused. Every permission request is denied, except the microphone on the hidden recorder
  page, which is granted without a prompt (live-checked: recording works in the app; with the same handler a test page gets the microphone and is refused the camera).
- F-83: six languages with Arabic and Persian right to left. Tables come from Orbit's `i18n.ts`, except `fa.json`, which was added by hand (#50).
- Differences from Orbit that remain: the privacy notice and the update question are plain Windows message boxes (Yes means restart
  now, No means later) instead of Orbit's styled dialogs; the installer is Orbit-RS's own (`Orbit-RS-Setup-<version>.exe`).

## 2.8 Linux status

Linux target (G-8): every row the same as on Windows, on X11 and on Wayland. The Windows status above is not changed by Linux work.
Status values as above. A Wayland cell that cannot reach `done` because the desktop gives no channel says `limited` and is listed in the README.

| ID | Feature | X11 | Wayland | Issues |
|---|---|---|---|---|
| F-01 | Tray app, single instance | done | done | #27 |
| F-02 | Global ring shortcut | done | done | #30, #35 |
| F-03 | Selection capture | done | done | #31, #37 |
| F-04 | Ring menu | done | done | #30, #36 |
| F-05 | Stack menu | done | done | #30, #36 |
| F-06 | Action ordering | done | done | #30 |
| F-07 | Result card | done | done | #34 |
| F-08 | Popup follow and auto-close | done | done | #34 |
| F-09 | Follow-up | done | done | #34 |
| F-10 | Copy | done | done | #31, #37 |
| F-11 | Replace in place | done | done | #31, #37 |
| F-12 | Close | done | done | #34 |
| F-13 | Paste box | done | done | #31 |
| F-14 | Pointer highlight | done | done | #30 |
| F-20 | Built-in actions | done | done | #34 |
| F-21 | Edit built-ins | done | done | #34 |
| F-22 | Custom actions | done | done | #34 |
| F-23 | Per-action provider and model | done | done | #34 |
| F-24 | Rewrite tone | done | done | #34 |
| F-25 | Translate target | done | done | #34 |
| F-30 | Anthropic | done | done | #34 |
| F-31 | Google Gemini | done | done | #34 |
| F-32 | OpenAI | done | done | #34 |
| F-33 | Ollama | done | done | #34 |
| F-34 | Test connection | done | done | #34 |
| F-35 | Key storage | done | done | #29 |
| F-36 | Dev key fallback | done | done | #34 |
| F-40 | Chat window | done | done | #34 |
| F-41 | Chat behavior | done | done | #34 |
| F-42 | Chat persistence | done | done | #34 |
| F-50 | Read aloud | done | done | #33 |
| F-51 | Translate and read | done | done | #33 |
| F-52 | TTS engines | done | done | #33 |
| F-53 | Voice commands | done | done | #33 |
| F-54 | Mic chip and recorder | done | done | #33 |
| F-55 | Read voice answers aloud | done | done | #33 |
| F-56 | Voice-first Esc | done | done | #33 |
| F-60 | Screenshot | done | done | #32, #37 |
| F-61 | Screen text | done | done | #32, #37 |
| F-70 | Trigger | done | todo | #38 |
| F-71 | Plan and approval | done | todo | #38 |
| F-72 | Execution loop | done | todo | #38 |
| F-73 | Safety | done | todo | #38 |
| F-74 | Gemini vision | done | todo | #38 |
| F-75 | Visuals | done | todo | #38 |
| F-80 | Settings window | done | done | #34 |
| F-81 | History | done | done | #34 |
| F-82 | First-run tutorial | done | done | #34 |
| F-83 | Interface languages | done | done | #34 |
| F-84 | Themes | done | done | #28 |
| F-85 | Start with Windows | done | done | #29 |
| F-86 | Update check | done | done | #29 |
| F-87 | Navigation and permission lock | done | done | #33 |
| F-88 | Logs | done | done | #29 |

Notes on the X11 column (Ubuntu 24.04, GNOME 46 on X11, live runs on 2026-12-15):

- Driven with real keys and clicks: ring, capture and focus in GNOME Text Editor, gedit, LibreOffice Writer, Firefox, Chrome, GNOME Terminal and xterm;
  replace in place in the first five; everything in F-01 to F-14, F-20 to F-24, F-36, F-40, F-41, F-60, F-61, F-80 to F-86.
- Voice, dictation, read aloud (F-50 to F-54) and computer control (F-70 to F-75) ran end to end with a virtual microphone, recorded
  sound output and a local stand-in for Gemini. Not run against the real Gemini, Anthropic or OpenAI services: that code is the same on both systems.
- Covered by tests only: F-25 beyond French, F-30 to F-32, the Gemini and OpenAI voices of F-52, F-55, the 7-day cleanup of F-81.
- Not checked: more than one monitor, KDE on X11, a real graphics card (the test desktop draws in software).
- F-03: a selected password is not read in Firefox or Chrome. Chrome and Electron apps publish it to every X11 program, so Orbit
  reads those only with Ctrl+C, which they refuse in a password box.
- F-73: Orbit refuses to type where it cannot tell what has the focus. xterm describes nothing to assistive programs, so computer
  control does not type there. In Firefox a page that had the focus before the run counts as protected if it holds a password box.
- F-35 without a keyring service: keys are not saved and Settings says so; a key from the environment (F-36) still works.

Notes on the Wayland column (Ubuntu 24.04, GNOME 46 on Wayland, live runs on 2026-12-16):

- Orbit's own windows run on XWayland, so they are placed, sized and drawn as on X11; the rest of each row is the X11 code.
- What Wayland changes, and how Orbit gets it: the global shortcuts become GNOME custom shortcuts that run `orbit --key <id>`
  (Settings, Keyboard lists them as "Orbit"); a see-through window gives the pointer's position and the ring's wheel and
  clicks; a 1-pixel window holds the keyboard while the ring, a card or Esc is active; Ctrl+C and Ctrl+V reach Wayland apps
  through GNOME's remote input; screenshots come from the Screenshot portal.
- Driven with real keys and clicks in gedit, GNOME Terminal and Chrome (native Wayland): ring at the pointer, wheel, keys, Esc,
  click away, capture, answer card, replace in place, typing while a card is open, paste box, chat, read aloud with the
  system voice, push to talk, Screenshot (F-60). A password box in Chrome gives the paste box, as on Windows.
- F-70 to F-75 remained `todo` in that run. The current [input layer](../src/crates/orbit-linux/src/input.rs) tries GNOME remote input and falls back to XTest. See [release evidence](#release-evidence).
- Not checked: KDE and other Wayland desktops, Screen text (F-61) OCR on Wayland, fractional scaling, more than one monitor.

## 2.9 Fork features

Features of this fork only (buihuynhhung/orbit), not in Orbit 0.0.18; the differences are listed in
[01](01-vision-and-scope.md) section 1.5. Status values as above. Live checks on Linux are not done yet.

| ID | Feature | Behavior | Windows | Linux |
|---|---|---|---|---|
| FK-01 | Updates off | No scheduled check, download or silent install while `UPDATES_ENABLED` is false. F-86 stays `done` upstream and is inactive here | done | done |
| FK-02 | Companion | Optional corner character (off on fresh installs, saved choices retained, native 2.0 checks pending), four skins, click for its chat panel (FK-07), double-click for the chat, drag to move, right-click to hide, tray item to show or hide, thinking state while an answer loads | done | done |
| FK-03 | Share what I am working in | App name and window title in front added to actions and chat. Off by default, notice before turning on | done | done |
| FK-04 | Chat screen button | Display under the chat captured, shrunk to 1600 px, attached as a removable image | done | done |
| FK-05 | Chat Do it and Companion Enter | Full Chat retains Do it. Companion Enter uses local rules and one approved AI response for answers, clarification, screen guidance and tool proposals. AI app and control proposals require native confirmation. Only a single matching app can launch. Windows plans opening Notepad and typing one quoted line locally, targeting a blank editor. Control requires opt-in and plan approval. Manual preview, voice and MCP stay separate. Native panel checks pending. | done | done |
| FK-06 | Busy provider retry | 500, 502, 503, 504, 529 (and a 5xx in a Gemini stream) asked again after 2 s and 5 s, then "The model is busy right now" message | done | done |
| FK-07 | Companion moods, bubble and chat panel | Hover, happy, sad and asleep moods; time-of-day greeting, Done and error bubbles; click opens a non-activating chat panel (box takes the keyboard on a click, Esc gives it back), streamed answers, Selected text, Open chat, Copy, Continue in chat, New | wip | wip |
| FK-08 | Companion Type into | One-line command from a panel answer typed into the app the panel opened over, on a click, never with Enter, only if that window is in front; disabled for apps run as administrator. Optional "Run commands without asking" types and presses Enter, risky commands still wait | wip | wip |
| FK-09 | Companion Open in browser | One http(s) link from a panel answer opened in a new tab of the browser the panel opened over (Ctrl+T, link, Enter), or the default browser for a verified non-browser target. Recheck focus before each step. Stop, New, close and target changes invalidate all pending panel actions. Auto-open requires "Run commands without asking" | wip | wip |
| VC-01 | Voice Companion | In the panel choose Voice, review the three destinations and explicitly select a single turn or continuous listening. Mute, interrupt, end, hide and destination changes invalidate pending work as applicable. Spoken exchanges remain separate from saved chat and window actions. [Evidence and pending checks](../docs/PROJECT_STATUS.md#160-voice-companion) | done | wip |
| SC-01 | Smarter Computer Use | Prefer Windows UIA and Linux AT-SPI controls over screenshots, reconcile moved targets, verify post-action effects (checking password status before any value read), report the last confirmed step without silently repeating verified side effects, enforce Privacy exclusions and capture-permission boundaries, and support Pause/Resume (`Ctrl+Alt+P`), focus-change revalidation and Cancel from a non-activating HUD. Automated coverage only pending live desktop checks on Windows, X11 and GNOME Wayland. | done | done |
| MCP-01 | MCP Integration | Streamable HTTP MCP client in Settings → MCP and Chat Tools drawer with per-server, per-tool permissions (`deny`/`ask`/`allow`), discovery without execution, mandatory destination and canonical-argument preview for mutating tools, single-use epoch-bound approvals, no retry on timeout (reporting uncertain outcomes), disconnect/revocation dropping late results, redirect rejection, credential isolation (`mcp:<id>`), and untrusted output framing. Automated coverage on Windows; live desktop checks on Windows, X11 and GNOME Wayland remain open. | done | done |
| MCP-04 | MCP toggle and server mentions (1.9.3) | Chat defaults to Off. On enables Auto. A leading @ selects one permitted server for one message. Settings handles configuration. Approval previews stay in Chat. Embedded JS and isolated Edge checks cover routing, cancellation and reset. Live account and native checks remain open. | done | done |
| MCP-03 | Chat routing (1.9.2) | Mention only by default, Auto for a conversation, Off for plain messages. Leading @ selects one permitted tool or a Composio app. Check server epochs, reject ambiguous names and mixed-app dispatches, retain approvals. Embedded Chat and loopback coverage. Native desktop and live account checks remain open. | done | done |
| MCP-02 | AI tool calling (1.9.1) | Opt in to one server for one Chat turn. The model chooses allowed tools and JSON arguments. Keep Ask, mutation, Composio dispatch and follow-up approvals, a six-call limit, duplicate rejection and cancellation. Synthetic loopback and embedded page tests cover Composio search, execution and final answers. Native desktop and live account checks remain open. | done | done |
| FK-10 | Companion sees the window | Off by default ("Let the companion see the window", notice before on). Skip image and text when the target is obscured, focus or visibility is uncertain, or the session is Wayland. Recheck before and after capture. Eligible panel questions carry a direct capture of the original window (companion masked, at most 1600 px) and, on Windows, the buttons and text UI Automation reads there (window.txt, at most 6000 characters, never a password box or a typed value), never while a password box has focus there; a "Looking at <app>" chip with × keeps it back for that panel. Replies to chats come as plain text, never typed or sent. An answer about what to click ends with a hidden `Point:` line; Orbit draws an orange frame for 4.4 s around the item of that name (UI Automation), else around the percent point read from the picture, never clicks, and "Show me where" draws it again. A suggested chat reply (after a `Reply:` line) gets "Insert into <app>": pasted on a click into the box with the keyboard in that window, clipboard put back, never Enter. Shortcut "Open the companion panel" (default Alt+Shift+Space, fallback Ctrl+Alt+Shift+Space, set in Settings, bound only while the companion is on) opens the panel over the app in front with the keyboard in its box, after the password check; pressed again it closes the panel | done | wip |

### Release evidence

#### Voice Companion 1.6.0

[PR #47](https://github.com/buihuynhhung/orbit/pull/47) shipped in [v1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0). [CI and packaging](../docs/PROJECT_STATUS.md#160-voice-companion) passed. The [live checklist](../docs/ROADMAP.md#16-two-way-voice-conversations) remains open for native microphone, playback, focus and offline traffic checks.

#### OV-07 release readiness

**Hold publication.** Local review on 2026-12-27, Windows x86_64, branch `codex/ov-07-release-evidence` based on synced `main` (`8d2b1ad`, `v1.4.4`). No release commit, tag or workflow dispatch was made during this check. `UPDATES_ENABLED` remains `false`.

| Gate | Evidence | Remaining check |
| --- | --- | --- |
| Offline STT & model store | OV-01 selected `whisper.cpp` + `ggml-small-q5_1.bin` (`181.3 MiB`, MIT, `9.7%` VI WER, `0.0%` EN WER, `36.7%` mixed WER, `424.9 MiB` peak RAM, `6.74 s` gated p95). The [explicit OV-01 check](../docs/DEVELOPMENT.md#verification) passed offline on Windows with the corrected fixture path. Automated tests cover SHA-256 two-slot storage and no-fallback routing. | Verify live microphone capture, Cancel/Retry/Remove UX and clean-machine native library load on Windows 10/11, X11 and GNOME Wayland. |
| Playback matrix & cloud adapters | [playback-voices.cjs](../tests/playback-voices.cjs) and [tts.rs](../src/crates/orbit-providers/src/tts.rs) verify system voices marked as local (`localService === true`) and loopback mocks for Gemini, OpenAI, ElevenLabs, Fish Audio and VieNeu (per-provider voice IDs, explicit refresh, auth, error recovery, cancellation, zero auto-replay). | Authorized live checks with synthetic text and actual OS audio output across Windows and Linux. |
| Consent & history isolation | [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs), [speech.rs](../src/crates/orbit-app/src/speech.rs), [store.rs](../src/crates/orbit-app/src/store.rs) and [tts.rs](../src/crates/orbit-providers/src/tts.rs) cover separate Translate-and-read consent, warm-up gating, HTTP 307 redirect rejection, per-provider key account isolation, DPAPI round-trip (`#[cfg(windows)]`) and zero persisted audio/unsent drafts. | Visual, keyboard, RTL and narrow-window inspection of Settings → Voice consent dialogs in native WebView2 and WebKitGTK. |
| Release floor & packaging | [test_release_workflow.py](../tests/test_release_workflow.py) and [scripts/set_version.py](../scripts/set_version.py) raise the `auto` floor from `1.4.0` to `1.5.0` (14/14 Python tests pass after TDD red phase). Local `fmt`, locked `clippy` (existing Windows `orbit-linux` manifest warning only), 475 filtered-suite Rust tests plus one explicit Whisper test, 95 JS tests (12 files) and locked release builds (`orbit.exe` `6.79 MiB`, `Orbit-Companion-Setup.exe` `7.07 MiB`) passed. | Run hosted `.github/workflows/release.yml` with `dry_run=true` and `bump=auto` on the follow-up commit and verify `1.5.1`, 12 checksum-verified assets and skipped publish job. |

#### CH-06 release readiness

**Hold publication.** Local review on 2026-12-25, Windows x86_64, branch `codex/conversation-history-1.4.0` based on `origin/main` (`b7046dd`, after `v1.3.0`). No release commit, tag or publication was made during this check.

| Gate | Evidence | Remaining check |
| --- | --- | --- |
| Opt-in & isolation | [chat_history.rs](../src/crates/orbit-core/src/chat_history.rs), [settings.rs](../src/crates/orbit-core/src/settings.rs) and [store.rs](../src/crates/orbit-app/src/store.rs) verify `chatHistory` defaults to `false` on fresh and 1.3.x upgrades (even when action `history` is `true`), `chat-history.json` stays separate from `history.json`, enabling history is non-retroactive, and Temporary Chat always bypasses storage. | Exercise live toggle on/off, non-retroactive session behavior and Temporary Chat across restart in disposable Windows, X11 and GNOME Wayland sessions. |
| Privacy & sanitization | [store.rs](../src/crates/orbit-app/src/store.rs) audits on-disk `chat-history.json` for absence of PNG/PDF/text attachment bodies and private Custom URL paths while preserving SHA-256 `origin.fingerprint` destination checks across restarts. Staged writes (`replace_json_with_mode`) preserve prior records on Windows lock failures and apply `0o600` on Unix. | Verify live file permissions on Linux (`0o600`) and inspect disposable profile directories after real sessions with screen sharing and dictation. |
| UI, resume & transfer | [chat-history.cjs](../tests/chat-history.cjs) and [chat-privacy.cjs](../tests/chat-privacy.cjs) (55/55 JS tests) verify Saved chats drawer search, inline rename, pin, delete, clear, Esc-first dismissal, zero-request resume, local-to-remote transfer warnings, empty-context default and reviewed transfer on destination change. All 8 languages pass exact table checks in [i18n.rs](../src/crates/orbit-core/src/i18n.rs). | Check light, dark, RTL (Arabic/Persian) and narrow Chat windows plus Settings → History in native WebView2 and WebKitGTK. |
| Release & packaging | [test_release_workflow.py](../tests/test_release_workflow.py) and [set_version.py](../scripts/set_version.py) select `1.4.0` from `1.3.x` and patch thereafter (14/14 Python tests pass). Local locked Windows release builds of `orbit-app` and `orbit-setup` succeeded. | Run hosted `.github/workflows/release.yml` with `dry_run=true` and `bump=auto` on the exact release PR commit; verify `1.4.0`, 12 checksum-verified Windows + Linux x64/ARM64 assets and skipped publish job. |

#### SCP-06 release readiness

**Hold publication.** Local review on 2026-12-23, Windows x86_64, based on `5ca141a` plus uncommitted SCP changes. An isolated copy used `set_version.py 1.1.0`. The working tree kept its 1.0.23 manifests. No parity status was promoted.

Both the working tree and the versioned copy passed formatting, locked workspace Clippy, 349 Rust tests, 38 JavaScript tests and 11 Python release tests. Clippy reported the existing unused `orbit-core` dependency warning in the Windows build of `orbit-linux`. The [filtered run](../docs/DEVELOPMENT.md#verification) excluded two live desktop probes and one test was ignored. Native Linux builds and live desktop sessions remain outstanding.

| Gate | Evidence | Remaining check |
| --- | --- | --- |
| Privacy and consent | [Loopback tests](../src/crates/orbit-app/src/pipeline.rs) observed no connection to the mock during matching. The prepared action request contained synthetic selected text and no profile or app markers. The chat tests checked app and title suppression and endpoint changes. [Store tests](../src/crates/orbit-app/src/store.rs) preserved the approval file byte for byte across profile saves, restart and app switches. | On a disposable desktop, select a text action with sharing off and change the destination. Confirm the new host prompts before sending, Cancel sends nothing and Send reaches only that host. The local adapter test builds a request directly and bypasses the native confirmation card. |
| Menu and editor | [Embedded page tests](../tests/profile-menu.cjs) cover navigation without an implicit pick. Offline Edge with simulated IPC exercised Ring, Stack, Arc and Dock, including 20 pointer selections, reordered profiles and a single OCR action. The [Settings page](../src/ui/settings/settings.html) passed template creation, edits, cancellation and saves in eight languages including both RTL locales. | Repeat with profiles off and on in the native app. Verify the source retains focus, Esc dismisses, screen tools work, plain and rich clipboard data survive and a newer copy wins. Use harmless test targets to confirm website, program and shortcut actions run only after selection. |
| Upgrade and fallback | Synthetic legacy settings loaded with profiles disabled. A new store instance restored assignments. Editor, chat, unknown identity and disabled profiles produced the expected menus. [Lookup tests](../src/crates/orbit-app/src/profile_lookup.rs) cover blocked, changing and late results. | Install fresh and upgrade from a released 1.0.x build in isolated Windows, X11 and GNOME Wayland sessions. Check app discovery, actual switching, persistence after restarting the process and fallback on missing identity. |
| Windows packages | Both PE files reported product and file version 1.1.0. [Artifact verification](../scripts/verify_release.py) checked the executable embedded in setup and the portable ZIP, the portable marker and both SHA-256 entries. The local Windows-only manifest digest was `1b9497ea0ed853671c09d9751f2b0409d4dcfc6af0b52d0f57ee7b534babc178`. | These are local unsigned test builds. No installer was run. Verify the final hosted assets again for the exact candidate commit. |
| Publication | The [minor rehearsal on cf1dd0b](https://github.com/buihuynhhung/orbit/actions/runs/51344694919) selected 1.1.0, passed Windows and both Linux builds, verified 12 downloads and skipped publication. | Rehearse the reviewed ref with `dry_run=true` and `bump=auto` to exercise the [automatic version policy](../scripts/set_version.py). Check the version, checksums and skipped publish job. |

#### Earlier P1 review

Local review on 2026-12-23, Windows x86_64, working tree based on `8053ac5` with uncommitted P1 changes. No parity status was promoted. The [release tests](../tests/test_release_workflow.py) simulate the workflow graph. [Artifact tests](../tests/test_release_artifacts.py) use synthetic files and simulated native Linux tools. The [Windows app tests](../src/crates/orbit-app/src/companion_win.rs), [agent tests](../src/crates/orbit-agent/src/run.rs) and [panel tests](../tests/companion-turns.cjs) use synthetic input.

| Area | Evidence and remaining check |
|---|---|
| Windows packages | Local 1.0.22 setup and portable ZIP passed SHA-256 verification. Both executables reported 1.0.22. Setup and ZIP contained the release app and the ZIP had its portable marker. No scheduled release ran. |
| Linux packages | The two five-file inventories passed fixture tests. Native x86_64 and aarch64 packages still require a hosted dry run. |
| Fresh install and upgrade | Not run. No disposable desktop was available. On each OS test a clean install and an upgrade from the prior release with synthetic settings. Check the running version, retained settings and uninstall behavior. Check portable isolation separately on Windows. |
| FK-07 | Panel tests cover close, reopen, late replies and history limits. Check hover, moods, greeting, focus and Esc on both desktops. |
| FK-08 | Synthetic tests cover changed focus, cancellation and risky commands. Verify one explicit insertion and no unintended Enter in a disposable editor. |
| FK-09 | Panel tests bind link clicks to the originating turn. Verify browser focus, tab selection and default-browser fallback with a benign test page. |
| FK-10 | Synthetic capture tests cover masking, changed focus, password checks and revoked sharing. Verify overlays, occlusion, consent and reply insertion on Windows, X11 and Wayland. |
| Wayland F-70 | No native trigger evidence. Check shortcut press and release and the voice trigger with a virtual microphone. |
| Wayland F-71 | Mock plans cover refusal. Check the visible plan, Enter approval and Esc cancellation. |
| Wayland F-72 | Mock steps cover execution and cancellation. Verify GNOME remote input against a native Wayland test window and record the XTest fallback separately. |
| Wayland F-73 | Mock guards refuse unknown foreground and password input. Verify those refusals and risky-step rejection in disposable apps. |
| Wayland F-74 | Mock tests exercise control-list and picture ordering. Inspect synthetic requests to a local fixture and record actual Linux vision inputs. |
| Wayland F-75 | No live visual evidence. Check brackets, pointer movement and the working indicator with sanitized captures. |

For each live run add the date, revision, workflow run, OS, desktop session, expected and observed results, and links to sanitized evidence per [testing and parity](07-testing-and-parity.md).
