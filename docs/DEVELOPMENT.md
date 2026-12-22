# Develop and release Orbit Companion

Start at the repository root. The Cargo workspace is [src/](../src/Cargo.toml). Keep [data/](../data/) alongside it because Rust embeds assets from outside the workspace. The [contribution guide](../CONTRIBUTING.md) covers issue and PR policy. The [status report](PROJECT_STATUS.md) records what actually ran.

## Set up

Use stable Rust with Cargo, rustfmt and Clippy. There is no pinned toolchain file. Use Python 3.9+ for the version and packaging scripts. The bundled desktop pages need no Node build. The first Cargo build needs registry access or a populated local cache.

```sh
rustup toolchain install stable --component rustfmt --component clippy
rustc -Vv
cargo --version
cargo metadata --manifest-path src/Cargo.toml --locked --no-deps --format-version 1
```

**Windows 10/11 x64.** Use Rust's MSVC toolchain, Visual Studio C++ Build Tools with a Windows SDK and resource compiler, and the WebView2 runtime. Check that `rustc -Vv` reports `x86_64-pc-windows-msvc`. Both [app](../src/crates/orbit-app/build.rs) and [installer](../src/crates/orbit-setup/build.rs) compile icon resources. Source and portable runs need WebView2 available before launch.

**Linux.** The [Linux workflow](../.github/workflows/linux.yml) uses Ubuntu 22.04. For Ubuntu or Debian, install the [build prerequisites](../CONTRIBUTING.md#set-up).

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev
```

For interactive runs use a graphical session with X11 or GNOME Wayland and XWayland. Check the tray's AppIndicator support, a running Secret Service for saved keys, Tesseract with language data for OCR and Speech Dispatcher for system voices. See [native services](ARCHITECTURE.md#native-services-and-storage) and [package metadata](../scripts/linux-package.sh).

## Launch without mixing profiles

Quit Orbit from the tray first. A second instance can open Settings in the existing instance. Use a disposable OS account or VM for testing with credentials, clipboard contents, screen sharing, microphone, automation or changed desktop settings.

**`ORBIT_RS_DATA` redirects the store only.** [Store::new](../src/crates/orbit-app/src/store.rs) still permits legacy reads in non-portable mode. [main.rs](../src/crates/orbit-app/src/main.rs) chooses the web profile independently. Linux Secret Service, GNOME shortcuts and the single-instance lock are outside that directory. In a fresh shell ensure `ORBIT_AGENT_TASK` and any inherited API keys are absent. Debug builds can start that task automatically. `ORBIT_API_KEY` takes precedence even for Custom, followed by the provider-specific variable such as `CUSTOM_API_KEY`, then stored credentials.

Run **one** of these from the root. The temporary directory persists for inspection. Use only synthetic data and close the test shell afterwards.

Windows PowerShell

```powershell
$profileDir = Join-Path ([IO.Path]::GetTempPath()) ("orbit-dev-" + [guid]::NewGuid())
$env:ORBIT_RS_DATA = (New-Item -ItemType Directory -Path $profileDir).FullName
cargo run --manifest-path src/Cargo.toml --locked -p orbit-app -- --settings
```

Linux shell

```sh
export ORBIT_RS_DATA="$(mktemp -d)"
cargo run --manifest-path src/Cargo.toml --locked -p orbit-app -- --settings
```

Omit `-- --settings` for normal startup or use `-- --tutorial` for the tour. Avoid `--probe` for an offline test. [probe](../src/crates/orbit-app/src/main.rs) calls Gemini directly.

### Smoke test with no provider account

1. In another terminal at the root run `python scripts/mock_openai_server.py 18080` (use `python3` on Linux). The [mock](../scripts/mock_openai_server.py) listens on loopback. Leave it running.
2. In **Settings → AI provider**, choose **Custom**, enter `http://127.0.0.1:18080/v1`, leave the key blank, load models, choose `mock/fast-model` and save. Ensure there is no saved Custom key or inherited override.
3. Select disposable text in an ordinary editor. Press `Ctrl+Alt+Space`, choose a prompt action and dismiss the first-host card. Expect no completion POST. Repeat and approve only the loopback host. Expect `Mock server says OK.` and the editor to retain focus. Check clipboard restoration before using Copy.
4. Try `Alt+Q` and a new chat turn. With the companion enabled, try `Alt+Shift+Space` and a separate panel turn. Keep window sharing and auto-run off. Quit Orbit and stop the server with `Ctrl+C`.

This exercises the Custom route. The mock has no speech, vision or computer-control service. The [pipeline](../src/crates/orbit-app/src/pipeline.rs) asks for first-host approval on the action path. A chat send does not run that check.

### Debugging

| Symptom | Inspect first |
|---|---|
| No window or shortcut | Check the tray and second-instance behavior. Follow `main.rs::take_fallback`, [keymap.rs](../src/crates/orbit-app/src/keymap.rs) and [settings_ipc.rs](../src/crates/orbit-app/src/settings_ipc.rs). Test against an ordinary editor. On GNOME check custom shortcuts and `--key` forwarding. |
| Page visible but unresponsive | Use debug webview DevTools where available. Trace [bridge.js](../src/ui/bridge.js) channel and ID through `Ev::Ipc`, the window handler and the return event. Rebuild after UI edits. |
| Empty or late result | Follow `run_pick`, `destination_ok`, `ChatTo` and cancellation in `pipeline.rs`. Check the mock's method, model and streaming flag. Inspect [stream.rs](../src/crates/orbit-providers/src/stream.rs) for split byte sequences. |
| Crash or startup failure | Use the debug console, breakpoints and the active store's `crash.log`. The [panic formatter](../src/crates/orbit-core/src/crash.rs) shortens messages. Inspect and redact diagnostics before sharing. Release builds abort on panic and Windows release has no console. |

## Verification

Run from `src/`. These mirror the [Windows checks](../.github/workflows/windows.yml) and [Linux check script](../scripts/linux-check.sh) with `--locked` added to prevent lockfile changes.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Full tests include real screen capture and a Windows foreground-app probe. For a private desktop substitute this filtered run and record both exclusions.

```sh
cargo test --workspace --locked --no-fail-fast -- --skip the_real_screen_can_be_captured --skip the_foreground_app_can_be_read
```

- Check chat dictation with `cargo test --locked -p orbit-app dictation_tests` and `node --test ../tests/chat-dictation.cjs` from `src/`. The page tests use a synthetic microphone and a transcription stub. They simulate native hide notifications without opening a desktop window.
- Run the companion turn checks with `cargo test --locked -p orbit-app turn_tests` and `node --test ../tests/companion-turns.cjs` from `src/`. The bridge tests use the Node.js test runner and a simulated panel. Native actions use fake input sinks.
- Narrow a run with `cargo test --locked -p orbit-core companion` or `cargo test --locked -p orbit-agent`. Provider fixtures bind ephemeral loopback ports (IPv6 preferred, IPv4 fallback) in [testutil.rs](../src/crates/orbit-providers/src/testutil.rs). `--offline` only affects Cargo dependency resolution. A sandbox can still block the test sockets.
- To investigate intermittent failures, compare `cargo test --locked -p orbit-providers --lib` with `cargo test --locked -p orbit-providers --lib -- --test-threads=1`. For [P0 #4](ROADMAP.md), run each named test in [the failure report](PROJECT_STATUS.md#reproducing-the-failures) individually with `-- --exact <name>`, then run each mode five consecutive times on Windows and Linux. Record toolchains, counts and failures without retrying failed tests. A filtered or serial result does not replace the full gate.
- Windows skips Linux implementation via `cfg` and vice versa. Check both runners. [linux-check.sh](../scripts/linux-check.sh) replaces subtrees under `$HOME/orbit-check`. Prefer direct Cargo commands locally. Linux tests without a display cannot establish desktop behavior.
- For UI changes also test cancellation, Esc, focus, clipboard, theme, RTL and scaling on affected desktops. [Parity scripts](../scripts/parity/) send real input and capture screens. [agent_bench.py](../scripts/agent_bench.py) automatically approves prompts. Reserve these and VM provisioning scripts for supervised, disposable environments.
- For the separate website use `python -m http.server 8000 --bind 127.0.0.1 --directory src/site` from the root. Check `/`, `/en/`, `/huong-dan/` and `/en/guide/`. [site.js](../src/site/site.js) contacts GitHub for downloads and keeps fallback links on failure.

## Build and package

The [release profile](../src/Cargo.toml) uses size optimization, fat LTO, one codegen unit, stripping and abort-on-panic. Commands below assume the default target directory and start at the repository root.

### Windows

```powershell
cargo build --manifest-path src/Cargo.toml --release --locked -p orbit-app
cargo build --manifest-path src/Cargo.toml --release --locked -p orbit-setup
python scripts/portable_zip.py
Get-FileHash -Algorithm SHA256 -Path src/target/release/orbit.exe, src/target/release/Orbit-Companion-Setup.exe
```

Build the app **first** and stop on failure. [setup/build.rs](../src/crates/orbit-setup/build.rs) embeds the existing release binary and permits an empty debug payload. A shared `CARGO_TARGET_DIR` must point both builds to the same output. [portable_zip.py](../scripts/portable_zip.py) always reads `src/target/release/orbit.exe`. Avoid accidentally packaging a stale default build.

- `src/target/release/Orbit-Companion-Setup.exe` installs per user into `%LOCALAPPDATA%\Programs\Orbit RS`. It can download WebView2 and starts Orbit unless `--norun` is supplied. Uninstall retains user data. See [setup.rs](../src/crates/orbit-setup/src/setup.rs).
- `Orbit-Companion-Portable-<version>.zip` in the same directory must contain `Orbit Companion/orbit.exe` and `Orbit Companion/portable.txt`. Keep the marker. DPAPI keys remain tied to the Windows account. [msix.py](../scripts/msix.py) is a separate Store helper outside the release workflow.

### Linux

Build natively on Ubuntu 22.04 for the workflow's glibc baseline, once per architecture (`x86_64` and `aarch64`). Use a fresh output directory.

```sh
sudo apt-get install dpkg-dev rpm imagemagick curl
cargo build --manifest-path src/Cargo.toml --release --locked -p orbit-app
out="$(mktemp -d)"
GITHUB_REPOSITORY=buihuynhhung/orbit bash scripts/linux-package.sh src/target/release/orbit "$out"
(cd "$out" && sha256sum -c SHA256SUMS)
```

[linux-package.sh](../scripts/linux-package.sh) uses the host architecture, downloads and checks a pinned appimagetool, then emits `.deb`, `.rpm`, AppImage, `.zsync` and `.tar.gz`. The repository variable controls package links and update metadata. Locally it otherwise defaults to upstream. Installed Linux packages use `/usr/bin/orbit-rs`. Even the AppImage needs system GTK and WebKitGTK.

## Release process

Follow [release.yml](../.github/workflows/release.yml) and [set_version.py](../scripts/set_version.py). Publishing changes repository state. Use these steps only for an authorized release.

1. Review the exact SHA, both check workflows and manual test evidence. Windows checks pushes and PRs. Linux checks pushes to `main` and PRs. Both support manual runs. The release workflow runs separately and does not wait for those checks.
2. Preview the next patch from a checkout with current tags. Use `python scripts/set_version.py --next patch (git tag)` in PowerShell or `python3 scripts/set_version.py --next patch $(git tag)` in Bash. It bumps the highest matching version across the app manifest and tags. The positional version form writes files.
3. A qualifying push to `main` defaults to patch. Markdown-only, `documentation/`, `knowledge/`, `media/`, `src/site/`, `METADATA/`, `results/` and issue-template-only changes are ignored. Other files such as `.github/FUNDING.yml` can trigger publication. For an explicit bump choose **Actions → release → Run workflow**, select `main` and patch, minor or major. Avoid duplicating a push release.
4. The workflow sets versions in both binary manifests, `src/Cargo.lock` and `CLAUDE.md`. Windows runs workspace tests and builds setup and portable. Linux builds and packages on two architectures. The Linux release job has no test step.
5. The publish job commits the version on the built revision, pushes `vX.Y.Z`, then updates `main`. If `main` advanced, it reapplies the version there. It combines checksums and creates the GitHub release last. If publication fails, inspect the existing tag, commit and assets before retrying. Another bump may skip the intended version.
6. Check the release notes' source SHA, tagged versions, two Windows downloads, five files per Linux architecture and `SHA256SUMS`. Verify downloads with `Get-FileHash` or `sha256sum -c SHA256SUMS` for the full set. Smoke-test install, upgrade, portable and uninstall in disposable systems. Windows installers are unsigned and in-app updates are [disabled](../src/crates/orbit-app/src/updater.rs).
