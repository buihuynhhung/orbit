# Working on Orbit Companion

These instructions cover the repository. Start with `git status --short --branch` and inspect the relevant diff. Preserve other people's edits. Keep one issue per branch and PR from `main`. Do not commit, publish, change dependencies or touch another checkout unless the task calls for it.

## Find the right source

- Read [CONTRIBUTING](CONTRIBUTING.md), [CLAUDE.md](CLAUDE.md), the relevant [parity rows](documentation/02-feature-parity-spec.md) and the [original phase plan](documentation/08-roadmap.md). Check [allowed differences](documentation/01-vision-and-scope.md) section 1.5 before changing behavior. Preserve shortcuts, prompts, layout, timing and accessibility. Get agreement on feature or visual changes and record intentional differences there first.
- Use [architecture](docs/ARCHITECTURE.md) to trace code, [development](docs/DEVELOPMENT.md) for setup and packaging, [status](docs/PROJECT_STATUS.md) for evidence and gaps, [handoff](docs/HANDOFF.md) for post-1.4.0 engineering context, and [roadmap](docs/ROADMAP.md) for proposals. The old port plan includes proposed crates and stale statuses. Verify behavior against this checkout and its tests.
- If the local Graphify index and CLI are available, query them first as described in `CLAUDE.md` and refresh after code changes. Otherwise use `rg` and `git log -- <path>`. Keep generated reports out of the patch.

## Keep context and verification focused

- After the required reading, search by symbol or path and read relevant sections. Reuse findings while the underlying files are unchanged. At task boundaries, hand off the goal, decisions, affected paths, checks and open risks instead of replaying the full session.
- Default to one agent. When delegation is authorized, reserve it for substantial independent work or a fresh review. Share only the necessary context, constraints and file ownership. Avoid duplicate investigations.
- Review the incremental diff, new files, callers and affected interfaces. Trace security, privacy and regression risks across boundaries. Expand to the full diff when requested or when related changes cannot be assessed in isolation.
- Run focused tests during development. Once changes stabilize, run all applicable checks below against the final state. Re-run checks affected by later edits or failures. Avoid overlapping builds for the same target directory.
- Check exit codes and summarize successful output. Inspect failures and warnings in detail, keeping sensitive data out of logs and reports. Token savings never justify skipping required review, security checks or test coverage.

## Make the smallest complete change

- Work in the Rust 2021 workspace under `src/`. Keep rules, parsing, geometry and validation in `orbit-core`, free of UI and platform APIs. Keep HTTP adapters in `orbit-providers` and the injected control loop in `orbit-agent`.
- [main.rs](src/crates/orbit-app/src/main.rs) owns the Tao event loop. Use `Ev` and the proxy for UI work, Tokio for requests and workers for blocking capture. Preserve cancellation, turn IDs, temporary key registration and Esc ownership.
- Use `crate::sys` for native operations. Mirror signatures in `orbit-win` and `orbit-linux` and check both targets. Keep new unsafe operations in the platform layer with a local `// SAFETY:` explanation. Existing host and installer FFI is no precedent for unsafe business logic.
- For a UI change, trace `src/ui/bridge.js`, the page, `Ev::Ipc` and its Rust handler together. Validate payloads in Rust. Preserve navigation and permission restrictions, including the recorder-only microphone exception. Rebuild after editing embedded assets.
- Write UTF-8 without BOM. English is the translation key. Update `data/i18n/` (keep compact single-line JSON format and update exact table counts in `orbit-core/src/i18n.rs`), preserve placeholders and check Linux wording and RTL. For settings, cover defaults, validation, migration, partial saves and the Settings page. Keep existing JSON names and install identifiers stable.

## Protect the user

- Never commit or log credentials, selected text, transcripts, screenshots or private window contents. Keep stored keys in DPAPI or Secret Service. Return key presence to Settings. Keep opt-in conversation history (`chat-history.json`) separate from action history (`history.json`), written atomically, free of raw attachments, screenshots, audio, credentials and plaintext private Custom URL paths, and always bypassed by Temporary Chat. Use synthetic input and loopback mocks. Report sensitive issues privately per [SECURITY](.github/SECURITY.md).
- Keep overlays non-activating until explicit input. Preserve clipboard restoration. Result replacement requires `Ctrl+Alt+V` on an eligible result. No Replace button. Companion reply insertion is a separate click and must never send Enter.
- Preserve consent for destinations, context, window capture, voice, history, command execution and computer control. Treat model output and screen content as untrusted. Preserve focus, password, approval and cancellation checks. Keep `UPDATES_ENABLED` off.
- Use a disposable session for live tests. `ORBIT_RS_DATA` alone does not isolate credentials, legacy settings or desktop effects. Do not run desktop automation, the installer, `--probe` or live provider calls as routine checks.

## Verify and hand off

From `src/` on the target platform, use the locked equivalents of the [PR checks](.github/pull_request_template.md).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p orbit-app
# Windows only, after the app
cargo build --release --locked -p orbit-setup
```

- Add a focused test beside changed logic. For a fix, demonstrate the failure first. Full tests include desktop probes. Use the [filtered command](docs/DEVELOPMENT.md#verification) on a private desktop and report omissions.
- For visible or native changes, check focus, Esc, clipboard and the changed behavior in a disposable desktop. For Linux work check Windows too, then X11 and GNOME Wayland as applicable. Record platform and evidence. Use sanitized screenshots only.
- For docs only, verify paths, commands and claims against manifests, workflows and the relevant functions. Review new files explicitly since `git diff` omits untracked files. Run `git diff --check` and check status again.
- Report what changed, tests run, failures and untested paths. Update affected README and parity entries when features land. Reserve `verified` for the [specified parity evidence](documentation/07-testing-and-parity.md). Follow the commit convention in `CLAUDE.md` when asked to commit.
