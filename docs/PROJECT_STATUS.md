# Orbit Companion project status

## 1.9.3 MCP in Chat

[v1.9.3](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.3) shipped on 2026-12-28 at 04:14 UTC. [PR #57](https://github.com/buihuynhhung/orbit/pull/57) merged at `2ad485e`. The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/52221188940) tagged `6a3e35b` and published the Windows installer and portable ZIP, Linux packages for x86_64 and aarch64, and [SHA256SUMS](https://github.com/buihuynhhung/orbit/releases/download/v1.9.3/SHA256SUMS). Both [Windows](https://github.com/buihuynhhung/orbit/actions/runs/52221188857) and [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52221188924) CI passed on the merge commit.

**Current behavior.** Configure servers and grant permissions in Settings → MCP. Chat starts with MCP off. Turning it on lets the model select permitted tools automatically. A leading @ selects a server for one message. The model receives permitted definitions and results. Review prompts still show the server, tool and arguments. See the [English guide](../src/site/en/guide/index.html#mcp-tools) and [Vietnamese guide](../src/site/huong-dan/index.html#mcp-tools).

**Evidence.** Before merge, 569 Rust tests passed on Windows, with two ignored and two desktop probes excluded. All 131 embedded JavaScript tests and 15 release tests passed. The Windows installer and portable ZIP passed payload checks. Isolated Edge checks covered server selection, Esc denial, return to Auto and plain text when off at 520 × 420 RTL and 940 × 700 LTR. A post-merge user test also passed. The reported test did not specify a platform or server. Keep the [native and live server checks](ROADMAP.md#19-model-context-protocol-client-and-tool-permissions) open.

### Earlier 1.9 releases

- [1.9.2](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.2) introduced Auto and tool or app mentions in [PR #56](https://github.com/buihuynhhung/orbit/pull/56). Version 1.9.3 replaced the mode selector and individual tool shortcuts with a toggle and server mentions.
- [1.9.1](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.1) introduced model-directed tool calls for one server and one turn in [PR #55](https://github.com/buihuynhhung/orbit/pull/55). The [loopback tests](../src/crates/orbit-app/src/chat_tools/tests.rs) cover Composio discovery, search, approval and execution with synthetic data.

## 1.9.0 MCP Integration

[v1.9.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.9.0) shipped on 2026-12-27 at 23:22 UTC (2026-12-28 in Vietnam). [PR #53](https://github.com/buihuynhhung/orbit/pull/53) merged at `2653fd3`. The release workflow tagged `5e63c9a` and pushed it to `main`.

PR checks passed on [Windows](https://github.com/buihuynhhung/orbit/actions/runs/52185044001) and [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52185044009). Both passed again on the merge commit ([Windows](https://github.com/buihuynhhung/orbit/actions/runs/52186377752), [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52186377680)).

The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/52186377703) verified 12 downloads against the builder checksums before publishing two Windows x64 files and five files each for Linux x86_64 and aarch64. The published [SHA256SUMS](https://github.com/buihuynhhung/orbit/releases/download/v1.9.0/SHA256SUMS) matched the workflow digest `9084dfbc5a881bca0bdc10fdb4229037248fe24a78ed03be77c8f9f283792a9e`.

- **Pure rules & settings:** Added [mcp.rs](../src/crates/orbit-core/src/mcp.rs) (URL validation, endpoint fingerprinting, per-server/per-tool `deny`/`ask`/`allow` policy, mandatory preview for mutating or destructive tools, deterministic canonical JSON hashing, `ToolApprovalScope` token binding, secret redaction and untrusted output framing) and `mcp` settings in [settings.rs](../src/crates/orbit-core/src/settings.rs) with migration, partial saves and unknown-field preservation.
- **Transport & runtime:** Added Streamable HTTP client [orbit-providers/src/mcp.rs](../src/crates/orbit-providers/src/mcp.rs) (JSON and SSE discovery, redirect rejection via a dedicated HTTP client, zero automatic retries on `tools/call`, timeout and cancellation guards, token sanitization) and host manager [mcp_host.rs](../src/crates/orbit-app/src/mcp_host.rs) (session/permission epochs, single-use approvals, uncertain-outcome timeout reporting, disconnect/revocation dropping late results, credential isolation under `mcp:<id>`).
- **UI & localization:** Added Settings → **MCP** tab and `mcpSettingsController` in [settings.html](../src/ui/settings/settings.html), Chat **Tools** drawer with inline preview/approval and uncertain/untrusted result badges in [chat.html](../src/ui/chat/chat.html), IPC channels in [bridge.js](../src/ui/bridge.js), [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs) and [main.rs](../src/crates/orbit-app/src/main.rs). Removed servers clear their `mcp:<id>` credential on save. Added 42 platform-neutral MCP keys across all seven translation tables (`ar/de/es/fr=668`, `fa/zh=687`, `tr=688`; `patterns=39`).
- **Release floor:** Raised the automatic release floor in [set_version.py](../scripts/set_version.py) to `1.9.0` after confirming 10 expected TDD red subtest failures in [test_release_workflow.py](../tests/test_release_workflow.py). `UPDATES_ENABLED` remains `false`.

### Local checks on Windows x64, 2026-12-28

- `cargo fmt --all -- --check`: **PASS**.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: **PASS** (only the pre-existing Windows `orbit-linux` unused `orbit-core` warning).
- Filtered workspace tests (`cargo test --workspace --locked --no-fail-fast -- --skip the_real_screen_can_be_captured --skip the_foreground_app_can_be_read`): **561 passed, 0 failed, 2 ignored, 2 filtered** (`orbit-agent` 39, `orbit-app` 150 + 1 ignored, `orbit-core` 289, `orbit-providers` 63, `orbit-win` 20 + 1 ignored + 2 filtered).
- Embedded JS tests (`node --test tests/*.cjs`): **122/122 PASS** (17 files, including `mcp-settings.cjs` and `mcp-chat.cjs`).
- Release Python tests (`results/tmp/ov01/venv/Scripts/python.exe -B -m unittest discover -s tests -p "test_release*.py" -v`): **15/15 PASS**.
- Locked Windows release builds (VS Build Tools 18, Ninja, `LIBCLANG_PATH=results/tmp/ov01/venv/Lib/site-packages/clang/native`, pre-release `1.8.0` manifests): `orbit.exe` = `7,481,344` bytes (`7.13 MiB`); `Orbit-Companion-Setup.exe` = `7,772,160` bytes (`7.41 MiB`). Neither binary was launched.
- `src/Cargo.lock`: **unchanged** (no Cargo dependencies added or upgraded).
- Regression coverage includes endpoint changes, credential echoes in discovery metadata, SSE replies on open streams, duplicate clicks, cancellation and late results.

### Open items

- Live desktop checks of Settings → MCP, Chat Tools drawer, RTL/narrow layouts and real MCP servers on Windows, Linux X11 and GNOME Wayland remain open.

## 1.8.0 Multi-model Agent

[v1.8.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.8.0) shipped on 2026-12-27 at 18:33 UTC (2026-12-28 in Vietnam). [PR #51](https://github.com/buihuynhhung/orbit/pull/51) merged at `490f54a`. The release commit `2df5acc` was tagged and pushed to `main`.

[Windows PR checks](https://github.com/buihuynhhung/orbit/actions/runs/52149826622) passed 546 Rust tests and [Linux PR checks](https://github.com/buihuynhhung/orbit/actions/runs/52149826643) passed 566. Both [Windows](https://github.com/buihuynhhung/orbit/actions/runs/52151424236) and [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52151424266) passed again on the merge commit. The [dry run](https://github.com/buihuynhhung/orbit/actions/runs/52149909133) verified all packages and skipped publication.

The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/52151424219) published two Windows x64 files and five files each for Linux x86_64 and aarch64. All 12 downloads passed `scripts/verify_release.py check` against the published `SHA256SUMS`. The manifest matched the workflow digest `a8edb6ba03549a14c574a822c359b3f5395ae2dc070ba5e4bfb77e20646de980`.

Computer control now selects its provider and model independently under Settings → Voice behind the shared `ControlModel` adapter contract ([control.rs](../src/crates/orbit-agent/src/control.rs)), keeping Gemini (`gemini-flash-lite-latest`) as the default.

- **Adapters & route binding:** Added [control_model.rs](../src/crates/orbit-core/src/control_model.rs) and `agentProvider` / `agentModel` settings in [settings.rs](../src/crates/orbit-core/src/settings.rs). Implemented Gemini ([vision.rs](../src/crates/orbit-agent/src/vision.rs)), OpenAI/Custom ([openai.rs](../src/crates/orbit-agent/src/openai.rs)), Anthropic ([anthropic.rs](../src/crates/orbit-agent/src/anthropic.rs)) and Ollama ([ollama.rs](../src/crates/orbit-agent/src/ollama.rs)) adapters, plus `ollama::capabilities` (`/api/show` vision probe) in [orbit-providers](../src/crates/orbit-providers/src/ollama.rs). `BoundControl` pins the route. The host checks the route and key before each request and action. Saving a different route or updating the active key cancels pending work. Provider failures never redirect.
- **UI & localization:** Added the destination/scope row to [agent.html](../src/ui/agent/agent.html) and the `Control model` editor to [settings.html](../src/ui/settings/settings.html). Added 14 keys and updated the `agentctl` description across all seven translation tables (`ar/de/es/fr=626`, `fa/zh=645`, `tr=646`; `patterns=39`).
- **Release floor:** Bumped the automatic release floor in [set_version.py](../scripts/set_version.py) to `1.8.0` with tests added first in [test_release_workflow.py](../tests/test_release_workflow.py).

### Local checks on Windows x64, 2026-12-28

- `cargo fmt --all -- --check`: **PASS**.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: **PASS** (only the pre-existing `orbit-linux` unused `orbit-core` warning on Windows).
- The [filtered workspace suite](DEVELOPMENT.md#verification) passed 544 tests with 2 ignored and 2 desktop probes excluded. The local Whisper fixture passed separately. The interactive covered-window test remains ignored. The excluded-app privacy test timed out once on IPv4, passed in isolation and passed in the workspace after adopting the existing IPv6-first loopback fixture with IPv4 fallback.
- Embedded JS tests (`node --test tests/*.cjs`): **116/116 PASS** (15 files, including `agent-hud.cjs` and `control-model-settings.cjs`).
- Release Python tests (`python -B -m unittest discover -s tests -p "test_release*.py" -v`): **15/15 PASS**.
- `git diff --check`: **PASS**. `src/Cargo.lock`: **unchanged**.
- Windows checks used VS Build Tools 18, Ninja and the existing `libclang.dll` in `results/tmp/ov01/venv/Lib/site-packages/clang/native`.
- Locked release builds succeeded for `orbit-app` followed by `orbit-setup`. These pre-release builds used the 1.7.0 manifests. The release workflow built and checked the 1.8.0 packages.
- Offline headless Edge measured the Settings editor at 780 px in both text directions and the approval card at 460 × 340 with destination labels in all eight languages. The default Gemini host fit without clipping.
- Linux builds ran on GitHub Actions. The local machine had only the Windows target installed.

### Conformance summary (loopback mocks)

These measurements cover scripted replies and coordinate mapping. They do not measure live model accuracy, latency or cost.

- `adapter=gemini success=true click_err_px=0 mock_ms=48 request_bytes=12744`
- `adapter=openai success=true click_err_px=0 mock_ms=36 request_bytes=12615`
- `adapter=anthropic success=true click_err_px=0 mock_ms=35 request_bytes=12504`
- `adapter=ollama success=true click_err_px=0 mock_ms=35 request_bytes=12456`
- `adapter=custom success=true click_err_px=0 mock_ms=36 request_bytes=12333`

### Open items

- Live provider benchmarks (real targeting accuracy, latency and cost) and live desktop checks on Windows, X11 and GNOME Wayland remain open.
- Check fresh installation, upgrade from 1.7.0, portable mode and uninstall on disposable systems.

## 1.7.0 Smarter Computer Use

[v1.7.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.7.0) shipped on 2026-12-27 at `03933ce` from [PR #49](https://github.com/buihuynhhung/orbit/pull/49), merged at `e4996a6`. The [Windows](https://github.com/buihuynhhung/orbit/actions/runs/52118485313) and [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52118485329) checks passed on the merge commit.

The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/52118485255) built, verified and published Windows x64 and Linux x64/ARM64 packages. All 12 entries in the published `SHA256SUMS` matched the digests in GitHub’s release metadata. This comparison did not require downloading the binaries.

The [control loop](../src/crates/orbit-agent/src/run.rs) checks the active app, exclusions, password status and target position before input. A pause and resume between two checks still triggers plan review if the foreground app changed. The [desktop adapter](../src/crates/orbit-app/src/agent_run.rs) checks for cancellation during pointer movement, clicks and typing. The [progress card](../src/ui/agent/agent.html) distinguishes confirmed steps from attempts. Seven translation tables gained 13 interface strings each.

### Local checks on Windows x64, 2026-12-27

- Formatting and locked workspace Clippy passed. Cargo warned about the unused `orbit-core` dependency in the Windows build of `orbit-linux`.
- The [filtered Rust workspace suite](DEVELOPMENT.md#verification) passed 527 tests with loopback enabled. The sandboxed attempt stalled on mock servers. The suite skipped two desktop probes and left the local Whisper fixture and covered-window test ignored.
- All 112 embedded page tests passed, including four [HUD checks](../tests/agent-hud.cjs). The [workflow](../tests/test_release_workflow.py) and [artifact](../tests/test_release_artifacts.py) suites passed all 14 tests.
- Sequential locked release builds produced `orbit.exe` (7,254,528 bytes) and `Orbit-Companion-Setup.exe` (7,545,344 bytes). The installer contains one byte-identical copy of the application. Neither executable was launched.
- Two isolated AT-SPI helper tests passed on Windows using the numeric [roles](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/enum.Role.html) and [states](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/enum.StateType.html) specified by GNOME.

The [live desktop checks](ROADMAP.md#17-desktop-control-and-multi-step-recovery) on Windows, X11 and GNOME Wayland remain open. Only Windows currently reports a hung foreground window directly. Linux recovery relies on observations and bounded retries.

## 1.6.0 Voice Companion

[v1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0) shipped on 2026-12-27 at `7320442` from [PR #47](https://github.com/buihuynhhung/orbit/pull/47), merged at `1059639`. The [session adapter](../src/crates/orbit-app/src/companion_voice.rs) connects the panel to the existing recorder, recognition, chat review and playback services. Single-turn and continuous sessions require a fresh choice. A destination change ends the session. No new settings or stored conversation files are involved.

On Windows x64, 513 filtered workspace tests and the separate Whisper fixture passed. Formatting, Clippy, 108 JavaScript tests, 14 Python release tests and both locked release builds passed. The Windows run retains the existing orbit-linux unused dependency warning. The [Windows](https://github.com/buihuynhhung/orbit/actions/runs/52106279967) and [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52106279853) checks passed on the merge commit.

The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/52106279963) built Windows x64 and Linux x64/ARM64, verified packages and published 12 assets plus `SHA256SUMS`. All 12 entries match the SHA-256 digests reported by GitHub. This comparison used release metadata and the published checksum file.

Windows checks cover synthetic capture, interruption, muting, cancellation, stale callbacks, private endpoint changes and a loopback chat request. Headless Edge checked the panel in all eight interface languages and exercised recorder start and stop with a fake audio device. Each of two synthetic Web Audio utterances produced exactly one WAV. These tests do not establish speaker echo suppression, OS permission revocation, native focus, shortcut or clipboard behavior, Linux playback, or the absence of external traffic on a fully local desktop. See the [live acceptance checklist](ROADMAP.md#16-two-way-voice-conversations).

## 1.5.0 Offline Voice and follow-up checks

[v1.5.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.5.0) shipped at `b6ebbc8` after PR #45. The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/52084234164) built `a346a0f`. The follow-up fixes shipped in [v1.5.1](https://github.com/buihuynhhung/orbit/releases/tag/v1.5.1) at `179032b`. `UPDATES_ENABLED` remains `false`.

### Windows x64 local verification (2026-12-27)

- **Environment:** Windows x64 (`x86_64-pc-windows-msvc`), VS BuildTools 18 (`vcvars64.bat`), Ninja generator, `libclang==18.1.1` in `results/tmp/ov01/venv`.
- **Rust gates:** `cargo fmt --all -- --check` passed; `cargo clippy --workspace --all-targets --locked -- -D warnings` passed (existing unused `orbit-core` dependency warning in `src/crates/orbit-linux/Cargo.toml` on Windows only).
- **Rust tests:** The original 478 passes included a silent early return because the OV-01 fixture path resolved under `src/`. The corrected [explicit test](DEVELOPMENT.md#verification) passed with the real model and synthetic English WAV on Windows x64. The filtered suite excludes the two private desktop probes.
- **JavaScript tests:** All 95 tests passed across 12 files.
- **Python release tests (`unittest discover -s tests -p "test_release*.py" -v`):** **14/14 passed** after TDD update to [test_release_workflow.py](../tests/test_release_workflow.py) and [scripts/set_version.py](../scripts/set_version.py) (demonstrated 4 subtest failures before raising the `auto` floor from `1.4.0` to `1.5.0`).
- **Locked Windows release builds:** `orbit.exe` = `7,119,872` bytes (`6.79 MiB`); `Orbit-Companion-Setup.exe` = `7,410,688` bytes (`7.07 MiB`). No portable ZIP was staged, and no installer or release workflow was executed.

### OV-01 mixed-language summary (`small-cpp-q5_1`)

Measured on Windows x64 (Ryzen 5 5500GT, 4 CPU threads, 38 frozen synthetic clips, offline). See [OV-01.md](OV-01.md) and [paired-windows-x64.json](../documentation/ov01/paired-windows-x64.json).

- **Model:** `whisper-small-q5-1` (`ggml-small-q5_1.bin`, `190,085,487` bytes / `181.3 MiB`, SHA-256 `ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb`, MIT).
- **Accuracy:** VI controls `9.7%` WER / `4.8%` CER; EN controls `0.0%` WER / `0.0%` CER; Mixed 24 clips `36.7%` WER / `28.5%` CER (Original 8: `35.5%`, Added 16: `37.3%`), Mixed VI CER `19.0%`, English span hits `19/42`.
- **Gate & performance:** Speech gate accepted `36/36` speech clips and produced `0` false outputs on silence/noise controls. Load `2233 ms`, peak RAM `424.9 MiB`, mixed median/p95 `6467 / 6738 ms` (gated p95 `6739 ms`, accepted CPU latency trade-off vs provisional 3 s target).

### Playback verification matrix

| Engine | Preview | Spoken reply | Stop / Cancel | Failure recovery | Evidence type |
| --- | --- | --- | --- | --- | --- |
| System (offline, `localService === true`) | Voices marked as local; no cloud consent prompt | Bound to playback job. Linux trusts Speech Dispatcher configuration | Cancels independently of recording | Missing/unconfirmed voices report setup guidance; no cloud fallback | JS/unit mocks (`playback-voices.cjs`, `speech.rs`); live OS audio untested |
| Gemini | Fixed sample with provider consent prompt | Warm-up gated on route/consent; redirects rejected | Cancels stream/job cleanly | Plain error; no silent switch or auto-replay | Loopback mock (`tts.rs`, `pipeline.rs`) & JS mocks; live API untested |
| OpenAI | Fixed sample with provider consent prompt | Bound to playback job; redirects rejected | Cancels stream/job cleanly | Plain error; HTTP error mapping verified | Loopback mock (`tts.rs`) & JS mocks; live API untested |
| ElevenLabs | Fixed sample with provider consent prompt; explicit voice refresh | Per-provider voice ID & key; redirects rejected | Cancels stream/job cleanly | Missing key/voice/quota/timeout surface error; no auto-replay | Loopback mock (`tts.rs`) & JS mocks; live API untested |
| Fish Audio | Fixed sample with provider consent prompt; explicit voice refresh | Per-provider `reference_id` & key; redirects rejected | Cancels stream/job cleanly | Missing key/voice/quota/timeout surface error; no auto-replay | Loopback mock (`tts.rs`) & JS mocks; live API untested |
| VieNeu | Fixed sample with provider consent prompt; explicit voice refresh | Per-provider `voice` & key; redirects rejected | Cancels stream/job cleanly | Missing key/voice/quota/timeout surface error; no auto-replay | Loopback mock (`tts.rs`) & JS mocks; live API untested |

### OV-07 follow-up

On `52be35a`, [Windows](https://github.com/buihuynhhung/orbit/actions/runs/52083112448) and [Linux](https://github.com/buihuynhhung/orbit/actions/runs/52083112439) CI passed. The [release rehearsal](https://github.com/buihuynhhung/orbit/actions/runs/52083111047) selected 1.5.0, verified all 12 downloads from Windows x64 and Linux x64/ARM64, and skipped publication.

The subsequent offline voice fix requires `localService === true` in both Settings and playback. Two synthetic checks reproduced selection of voices with missing metadata before the fix. All 95 JS tests passed locally afterward. The Linux bridge labels Speech Dispatcher voices as local. Confirm the configured backend works without external traffic during desktop testing.

### Remaining desktop checks

- Verify clean-machine native library loading (Windows without BuildTools/LLVM and Linux x64/ARM64 AppImage/DEB/RPM).
- Execute disposable interactive desktop checks on Windows 10/11, Linux X11 and GNOME Wayland: fresh install, upgrade from `1.4.4` and `1.5.0`, restart, uninstall, live microphone/speaker audio, focus/Esc/clipboard preservation, light/dark/RTL/narrow UI and parity rows F-41/42, F-50–56, F-70–75, F-87. Parity rows remain `done` pending dated live desktop evidence.

## 1.4.1 Chat privacy and history patch (released 2026-12-26)

[PR #37](https://github.com/buihuynhhung/orbit/pull/37) merged into `main` at `10029c9`. The [release workflow](https://github.com/buihuynhhung/orbit/actions/runs/51932198201) built that revision and published [v1.4.1](https://github.com/buihuynhhung/orbit/releases/tag/v1.4.1) at `d120708` on 2026-12-26 at 10:14:21 UTC. The tag, local `main` and `origin/main` matched at the post-release check. Both application and installer manifests and their lockfile entries report `1.4.1`.

The patch isolates destination changes, preserves Companion origin and keeps interrupted or ineligible turns out of saved chats. When all 100 slots are pinned, Chat reports the failed save and preserves the existing conversations.

### Hosted checks and published downloads

- [Windows PR](https://github.com/buihuynhhung/orbit/actions/runs/51931449120) and [Linux PR](https://github.com/buihuynhhung/orbit/actions/runs/51931449100) passed on `e1bdfaa`. [Windows main](https://github.com/buihuynhhung/orbit/actions/runs/51932198283) and [Linux main](https://github.com/buihuynhhung/orbit/actions/runs/51932198242) passed on `10029c9`.
- All six release jobs passed, including Windows, Linux x86_64 and ARM64 builds, verification and publication.
- Downloaded the Windows installer and portable ZIP, plus AppImage, zsync, DEB, RPM and tar.gz for each Linux architecture. All 12 matched [SHA256SUMS](https://github.com/buihuynhhung/orbit/releases/download/v1.4.1/SHA256SUMS). All 13 files including the manifest matched GitHub sizes and SHA-256 digests. `python -B scripts/verify_release.py check 1.4.1 <download-directory>` passed.
- The installer reports product version `1.4.1`. The portable ZIP contains `Orbit Companion/orbit.exe` and `Orbit Companion/portable.txt`. The audit did not run the downloads or test upgrades.

### Windows x64 checks on 2026-12-26

- Formatting and locked workspace Clippy passed. The Windows build still reports the existing unused dependency warning in the Linux manifest.
- 415 Rust tests passed, including synthetic loopback requests and local store tests. Two desktop probes were filtered and one interactive test was ignored. All 74 JavaScript and 14 Python release tests passed.
- Both locked Windows release builds passed. The maintainer reported a successful manual Windows test. The Windows version and individual scenarios were not recorded.
- Linux X11 and GNOME Wayland desktop checks, file permissions and the full focus, clipboard, theme and RTL matrix remain open. Keep parity status unchanged pending that evidence.
- After tagging, `scripts/set_version.py --next auto` with the current tags selected `1.4.2`. [OV-01](OV-01.md) selected `whisper.cpp` with `ggml-small-q5_1.bin` (`181.3 MiB`, MIT) based on Windows x64 synthetic evidence, with Linux x64/ARM64 and native packaging checks tracked for OV-04 and OV-07.

## 1.4.0 Conversation History · released `v1.4.0`, 2026-12-26

**Shipped on `main` (`5f8066e`, tag `v1.4.0`, built from PR #34 merge `1ebecba` / commit `c8dbec3`).** CH-01 through CH-06 are merged and published with Windows and Linux installers. Follow-up documentation and website updates merged in PR #35 (`8bd565e`, commit `faf3267`). See [HANDOFF.md](HANDOFF.md) for the complete engineering handoff into 1.5.0.

- **Hosted CI & Release:** `windows` PR #34 (`51888791830`, success), `linux` PR #34 (`51888791837`, success), `main` push `windows` (`51889653868`, success), `main` push `linux` (`51889653851`, success), and `release` (`51889653778`, success, tagged `v1.4.0`).
- **Local Windows x64 (`x86_64-pc-windows-msvc`):** `cargo fmt --all -- --check`, locked `cargo clippy --workspace --all-targets --locked -- -D warnings` (existing Windows `orbit-linux` unused `orbit-core` manifest warning only), filtered `cargo test --workspace --locked` (`orbit-app` 78/78, `orbit-core` incl. `chat_history` & `i18n`, `orbit-providers` 55/55, `orbit-agent` 22/22, `orbit-win` 20/20; 1 `#[ignore]`, 2 desktop probes skipped), all 55 JavaScript tests (`node --test tests/*.cjs`), all 14 Python release tests (`--next auto` selects `1.4.0` from `1.3.x`, then `1.4.1`, `1.4.2`, …), and locked Windows release builds of `orbit-app` and `orbit-setup` passed.
- **Unverified / open checks:** Disposable native desktop validation on Windows 10/11, Linux X11 and GNOME Wayland (light/dark/RTL/narrow Chat windows, Saved chats drawer, search, inline rename, pin, delete, clear, Temporary Chat, zero-request resume, destination-change transfer review, and `0o600` file permissions on Linux). Parity rows remain `done` rather than `verified` until dated live desktop evidence is recorded.

## 1.3.0 Model Freedom · released `v1.3.0`, 2026-12-25

**Shipped on `main` (`8842a03`, tag `v1.3.0`, built from PR #32 merge `4e15c0b` / commit `8856b39`).** Documentation and website updates merged in PR #33 (`b7046dd`, commit `caa613e`).

- Local Windows x64 verification passed formatting, locked Clippy (`-D warnings`, with the existing Windows `orbit-linux` manifest warning), filtered Rust workspace tests, all 50 JavaScript bridge/UI tests (at 1.3.0), all 14 Python release workflow/artifact tests, and locked Windows release builds of `orbit-app` and `orbit-setup`.
- **Unverified / open checks:** Disposable native desktop validation on Windows 10/11, Linux X11 and GNOME Wayland (including light/dark/RTL/narrow Chat windows, streaming, Stop, New, reopen, transfer and recovery).

## 1.2.0 Privacy & Control · working tree, 2026-12-24

**Hold release.** PC-01 through PC-05 are present locally. The [PC-06 audit](../documentation/02-feature-parity-spec.md#pc-06-release-readiness) covers the working tree based on `428f011`. No release commit, tag or deployment was made during this check.

- Windows 11 x64, Rust 1.100.1 and Node 25.2.1. Formatting and locked offline Clippy passed with an existing Cargo manifest warning about `orbit-linux` depending on `orbit-core`. Filtered Rust workspace tests passed 378, ignored one and excluded two desktop probes. All 45 JavaScript and 14 release tests passed.
- Local locked release builds of the Windows app and setup passed using the current 1.1.0 manifests. [Automatic selection](../scripts/set_version.py) returned 1.2.0 with local tags. An isolated portable ZIP passed CRC, file-list and executable byte comparison checks. These builds do not validate stamped packages. All four local website pages passed width and privacy-link checks in headless Edge at 375 and 1280 px after correcting an overflowing guide image.
- Remaining gates include disposable native sessions on Windows 10/11, X11 and GNOME Wayland, a runtime privacy inspection and the [PC-06 release rehearsal](ROADMAP.md#pc-06--privacy-audit-regression-and-release-validation) on the exact PR commit. Resolve any remaining P0/P1 findings before release.

## Historical baseline

**Snapshot · 2026-12-22 · `main` · `6c8fc9e` · local tag `v1.0.22`**

The Windows release binaries and portable archive built locally. At the audited commit the filtered Windows workspace run passed 286 tests and failed two in `orbit-providers`. See the [local P0 #4 results](#provider-fixture-verification) for the working tree. Two desktop probes were deliberately excluded. Linux, live services and interactive behavior were outside this run.

This report distinguishes current source, local checks and historical evidence. [Architecture](ARCHITECTURE.md) explains the code paths. [Development](DEVELOPMENT.md) contains reproduction steps. [Roadmap](ROADMAP.md) contains proposals only.

## Baseline and history

`git describe --tags --exact-match` returned `v1.0.22`. The checkout had 157 commits reachable from HEAD and a clean working tree before documentation work. [App](../src/crates/orbit-app/Cargo.toml) and [setup](../src/crates/orbit-setup/Cargo.toml) both declare `1.0.22`. The version commit changes only those manifests, [Cargo.lock](../src/Cargo.lock) and [CLAUDE.md](../CLAUDE.md). Its parent is `10d698a`, a funding metadata change. This matches the [release path filters](../.github/workflows/release.yml). Remote Actions status and published asset contents were not queried.

| Local Git evidence | What changed |
|---|---|
| `5718bba`, `672517a` | Rust source imported, then the OpenAI-compatible Custom provider added. |
| `90a09e5`, `9f704f8`, `cfff057` | Linux X11, GNOME Wayland and later GNOME Wayland control. |
| `8f01bb2`, `181d457`, `900b3ff` | Fork disables upstream updates, adds the companion and makes foreground context opt-in. |
| `b2873fe`, `23a7842` through `36d512e` | Automatic releases, then window images, UI Automation text, highlighting, reply insertion and a panel shortcut. |
| `e345994`, `c9d9ec2`, `6f3fc25` | Companion branding retained legacy install identities. Site-only changes excluded from releases. Web analytics added to site pages. |

## Implemented in this tree

Implementation means there is a source path. For prior manual coverage see the [parity ledger](../documentation/02-feature-parity-spec.md), especially sections 2.7–2.9. Its `done` and `wip` labels have different evidence levels from a signed `verified` result.

| Area | Current implementation and limits | Evidence |
|---|---|---|
| Desktop | Tray, single instance, shortcuts, Ring, Stack, Arc and Dock, follow-up, copy, explicit replacement, tutorial and settings. Eight built-ins share 12 top-level slots with custom actions. Hiding built-ins frees slots. Screen tools are additional. | [main.rs](../src/crates/orbit-app/src/main.rs), [actions.rs](../src/crates/orbit-core/src/actions.rs), [settings.rs](../src/crates/orbit-core/src/settings.rs) |
| Providers | Gemini by default, OpenAI, Anthropic, local Ollama and Custom. Per-action routing, streaming, cancellation, busy retries on the shared completion path and Ollama lifecycle/model downloads. | [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs), [providers](../src/crates/orbit-providers/src/), [Ollama](../src/crates/orbit-providers/src/ollama.rs) |
| Chat and companion | Session chat, attachments, screen button, Do it, companion skins, moods and panel. App/title sharing, window context and auto-run default off. The companion itself defaults on. The ledger marks FK-01–06 done on both targets, FK-07–09 in progress on both, FK-10 done on Windows and in progress on Linux. | [chat.rs](../src/crates/orbit-core/src/chat.rs), [companion_win.rs](../src/crates/orbit-app/src/companion_win.rs), [fork ledger](../documentation/02-feature-parity-spec.md#29-fork-features) |
| Screen, audio and control | Region capture, local OCR, read aloud, Gemini transcription, chat dictation and experimental Gemini computer control. The control shortcut needs both voice and control enabled. A recognized single-app Do it request uses a separate local path. | [screen_tool.rs](../src/crates/orbit-app/src/screen_tool.rs), [speech.rs](../src/crates/orbit-app/src/speech.rs), [voice.rs](../src/crates/orbit-app/src/voice.rs), [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs), [agent_run.rs](../src/crates/orbit-app/src/agent_run.rs) |
| Localization and storage | Eight UI languages with Arabic and Persian RTL. The two language lists matched byte-for-byte and contain 111 translation targets. Local action history defaults off. Platform key storage is separate. | [i18n.rs](../src/crates/orbit-core/src/i18n.rs), [embedded list](../src/ui/languages.json), [data copy](../data/languages.json), [store.rs](../src/crates/orbit-app/src/store.rs) |
| Distribution | Windows per-user setup and portable ZIP, Linux packages for x86_64 and aarch64, separate bilingual static site. In-app checks are disabled even though `Settings::default` retains `check_updates: true`. | [release.yml](../.github/workflows/release.yml), [updater.rs](../src/crates/orbit-app/src/updater.rs), [site](../src/site/) |

## Local verification

Windows `x86_64-pc-windows-msvc`, Rust and Cargo `1.100.1`, Python `3.12.14` and Node `25.2.1`. Cargo used the existing lockfile. Dependencies were fetched with registry access, then tests and release builds used `--offline`. No provider accounts or production data were supplied.

| Check | Observed result |
|---|---|
| Workspace and format | `cargo metadata --locked --no-deps --format-version 1` returned seven members. `cargo fmt --all -- --check` passed. |
| Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` exited 0. Cargo separately warned that `orbit-core` is unused in [orbit-linux/Cargo.toml](../src/crates/orbit-linux/Cargo.toml) on Windows. Its [library](../src/crates/orbit-linux/src/lib.rs) is Linux-only. |
| Original serial workspace run | Core 193/193, agent 22/22, app 5/5, providers 50/52, Windows 16/16 executed. Linux and setup ran zero tests on this target. Two Windows tests filtered. Exit 1. |
| Windows release | Both sequential `cargo build --release --locked --offline` commands succeeded. `orbit.exe` was 5,397,504 bytes. `Orbit-Companion-Setup.exe` was 5,688,320 bytes and contained the exact app bytes. |
| Portable | [portable_zip.py](../scripts/portable_zip.py) produced a 2,561,143-byte ZIP. CRC check passed. The executable matched the release binary and `portable.txt` was present and nonempty. Neither executable was launched. |
| Other checks | [Mock server](../scripts/mock_openai_server.py) returned two model IDs and `Mock server says OK.` for streaming and non-streaming HTTP requests from a local Python client. The version preview returned `1.0.23` for patch with local tags. Tracked JSON and TOML including the lockfile parsed. Node parsed 24 standalone and inline scripts under `src/ui` and `src/site`. These checks do not exercise the webviews. |

### Reproducing the failures

From `src/` with dependencies cached and loopback permitted, the original check used the following options.

```sh
cargo test --workspace --no-fail-fast --locked --offline -- --test-threads=1 --skip the_real_screen_can_be_captured --skip the_foreground_app_can_be_read
cargo test --locked --offline -p orbit-providers --lib -- --test-threads=1 --exact openai::tests::errors_map_like_orbit tts::tests::openai_returns_audio_bytes_and_maps_errors
```

The sandbox initially blocked local sockets and 29 provider tests failed. With loopback permitted, a parallel run had 12 provider failures. Two serial runs had three and two respectively. In the original workspace run [openai.rs](../src/crates/orbit-providers/src/openai.rs) returned `Network` for a simulated 418 instead of `Provider`. [tts.rs](../src/crates/orbit-providers/src/tts.rs) returned `Network` for a simulated 401 instead of `Auth`. Both failed again in isolation, this time on a simulated 403 and an empty audio response.

### Provider fixture verification

Before the fix, 11 of 52 tests failed in a default-parallel Windows run, including the OpenAI and TTS tests above. Both passed in isolation on that run. Three new regression cases reproduced early replies, logging incomplete bodies and a connection reset (Windows error 10054).

[The test server](../src/crates/orbit-providers/src/testutil.rs) now reads the headers and the declared body before logging or replying, then shuts down its write side and briefly waits for peer closure. The old single read in `serve` could return after only part of the body. `serve_capture` treated early EOF as success. The adapters and their retry rules are unchanged.

Framing alone did not resolve the Windows failures. IPv4 loopback still showed resets and a truncated request received an unexpected HTTP 400 absent from the fixture log. The source of that response is unknown. The fixture prefers IPv6 loopback and falls back to IPv4 if binding fails. Two in-memory stream tests isolate framing from host networking. A third test sends 32 concurrent requests over real loopback TCP, covering empty chunked and fixed-length 401 responses. These checks use no live service.

**Working tree on Windows** (`x86_64-pc-windows-msvc`, rustc and Cargo `1.100.1`, locked and offline, loopback enabled)

| Check | Result |
|---|---|
| Named OpenAI and TTS tests, separate processes | 1/1 each |
| `cargo test --locked --offline -p orbit-providers --lib` | 5 consecutive default-parallel runs, 55/55 each |
| Same command with `-- --test-threads=1` | 5 consecutive serial runs, 55/55 each |
| Default-parallel workspace with the two desktop exclusions above | 304 passed, 0 failed, 1 ignored, 2 filtered |
| P0 companion and dictation Node tests | 21/21 |

No test retries were added. Format and workspace Clippy checks passed with the existing Linux manifest warning. Linux runs, an IPv4-only runner and an unfiltered workspace run on a disposable desktop remain unverified. This host had no installed WSL distribution or container runtime.

The skipped [screen test](../src/crates/orbit-win/src/shots.rs) reads the real desktop and the [foreground test](../src/crates/orbit-win/src/input.rs) inspects the active process. Both need a controlled session.

## Risks and technical debt

The following findings come from code review unless a test is named. Possible user impact has not been reproduced on a live desktop.

| Finding | Evidence and consequence |
|---|---|
| Window sharing can include more than the intended window | [companion_panel_open_then and companion_ask](../src/crates/orbit-app/src/companion_win.rs) cache a password check at open. Later captures use display pixels. [window_shot](../src/crates/orbit-core/src/shot.rs) explicitly tests whole-first-display fallback when bounds are unknown. [Windows bounds](../src/crates/orbit-win/src/keys.rs) can disappear on minimize. [Scope section 1.5](../documentation/01-vision-and-scope.md) describes this fallback on Wayland. Overlap or focus changes could expose unrelated content. |
| Late panel actions may use a changed target | Capture starts before `run_chat` installs its token. `companion_chat_event` interprets completed text against mutable panel state. Target checks compare handles, and [Linux](../src/crates/orbit-linux/src/keys.rs) can return zero for unknown foreground. A late result after Stop, close or reopen deserves a regression test. See [companion_win.rs](../src/crates/orbit-app/src/companion_win.rs) and [pipeline.rs](../src/crates/orbit-app/src/pipeline.rs). |
| Chat visibility and dictation can diverge | [main.rs](../src/crates/orbit-app/src/main.rs) cancels dictation for `chat-close`, while `toggle_chat` and `chat-act` hide directly. [screen_share.rs](../src/crates/orbit-app/src/screen_share.rs) also hides chat. [chat.html](../src/ui/chat/chat.html) resets the visible state on hide. [voice.rs](../src/crates/orbit-app/src/voice.rs) can stop and request transcription at the recording deadline. |
| Chat privacy needs desktop checks | [First-run tests](../src/crates/orbit-core/src/first_run.rs) cover history and update wording across languages. [Chat tests](../tests/chat-privacy.cjs) exercise the embedded page and bridge. [Rust tests](../src/crates/orbit-app/src/pipeline.rs) check two loopback receivers and context suppression. Check the combined native UI on Windows and Linux, including RTL and long host names. |
| Clipboard restoration needs desktop verification | [Windows](../src/crates/orbit-win/src/clipboard.rs) and [X11](../src/crates/orbit-linux/src/xsel.rs) skip temporary writes on incomplete snapshots and check for newer copies before restoring. Unsupported handles, X11 size limits and timeouts can prevent capture or paste. [Screenshot feedback](../src/crates/orbit-app/src/screen_tool.rs) distinguishes copy and save outcomes. Verify plain and rich text restoration in disposable Windows and Linux sessions, including a second copy during paste. |
| Settings saves need native desktop checks | [Settings IPC](../src/crates/orbit-app/src/settings_ipc.rs) tests simulate late collisions and write errors. [Store](../src/crates/orbit-app/src/store.rs) tests cover interrupted writes, migration and Windows replacement denial. Verify global shortcuts, theme and installed-build autostart on both desktops. OS autostart requests are best effort. See [compatibility and recovery](ARCHITECTURE.md#settings-compatibility-and-recovery). |
| Hosted release and desktop evidence pending | [Release jobs](../.github/workflows/release.yml) now run checks on each versioned build and verify downloads before tagging. Local tests simulate failures. A hosted dry run, native Linux artifacts and isolated installation and upgrade checks remain outstanding. See [release evidence](../documentation/02-feature-parity-spec.md#release-evidence) and [tag recovery](DEVELOPMENT.md#recovery-if-the-tag-exists-without-a-release). |

## Historical evidence and open checks

- [Phase 0](../results/phase0.md) and [benchmarks](../results/benchmarks.md) concern earlier builds. The GNOME Wayland report measured shortcut-to-ring at 60.2 and 90.4 ms versus 1.4 ms on its Windows baseline. Current performance is unknown.
- The [original test design](../documentation/07-testing-and-parity.md) mentions golden files, recorded fixtures and signed screenshot comparisons. This tree has no `data/golden/` or `data/fixtures/`. Provider tests use inline responses. [Prior screenshots and numbers](../results/linux-parity/) do not establish signed parity for this revision.
- The old Wayland F-70–75 rows predate `cfff057`. [input.rs](../src/crates/orbit-linux/src/input.rs) and [remote.rs](../src/crates/orbit-linux/src/remote.rs) contain GNOME support. [Linux UIA](../src/crates/orbit-linux/src/uia.rs) returns no companion window text. [Linux OCR](../src/crates/orbit-linux/src/ocr.rs) needs Tesseract and has no vision fallback. Avoid assuming full parity on KDE or other compositors.
- No fresh Linux build, remote CI check, live UI, real provider, microphone, system speech, OCR, multi-monitor, clipboard, computer-control, install, upgrade or uninstall exercise was performed. No release was published. Keep these open until a dated run identifies the commit, platform, test data and outcome.
