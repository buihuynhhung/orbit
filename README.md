<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="media/readme/banner-still.png">
    <img src="media/readme/banner.webp" width="100%" alt="Orbit: AI at your cursor. The headline is selected, Orbit's ring opens at the pointer, and the text is translated, then a typo is fixed.">
  </picture>
</p>

<h1 align="center">Orbit Companion</h1>

<p align="center">Developed from <a href="https://github.com/Yasine8710/orbit">Orbit by Yasine8710</a>. Website and user guide: <a href="https://orbitcompanion.vercel.app/en/">orbitcompanion.vercel.app</a>.</p>

<p align="center">
  <a href="https://github.com/buihuynhhung/orbit/releases/tag/v1.9.3">1.9.3 · MCP in Chat</a> · <a href="https://orbitcompanion.vercel.app/en/guide/#mcp-tools">Turn on MCP and select a server</a>
</p>

<p align="center">
  <a href="../../releases/latest/download/Orbit-Companion-Setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="media/readme/download-dark.png"><img src="media/readme/download-light.png" height="68" alt="Download Orbit Companion for Windows"></picture></a>
</p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/buihuynhhung/orbit?style=flat-square&label=release" alt="Latest release"></a>
  <a href="../../actions/workflows/windows.yml"><img src="https://img.shields.io/github/actions/workflow/status/buihuynhhung/orbit/windows.yml?branch=main&style=flat-square&label=windows" alt="Windows build"></a>
  <a href="../../actions/workflows/linux.yml"><img src="https://img.shields.io/github/actions/workflow/status/buihuynhhung/orbit/linux.yml?branch=main&style=flat-square&label=linux" alt="Linux build"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/buihuynhhung/orbit/total?style=flat-square&label=downloads" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2B%20%7C%20Linux-informational?style=flat-square" alt="Windows 10 or newer, Linux">
  <img src="https://img.shields.io/badge/built%20with-Rust-b7410e?style=flat-square" alt="Built with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/buihuynhhung/orbit?style=flat-square" alt="MIT license"></a>
</p>

<p align="center"><b>English</b> · <a href="README.vi.md">Tiếng Việt</a> · <a href="README.tr.md">Türkçe</a></p>

### AI at your cursor

**Ring-first 2.0 · local candidate.** Smart Ring is optional. Refine an answer in place and review changes of model or destination before sending. The mascot starts off on fresh installs. Chat and voice remain available. Computer Use is experimental. [Changes and Windows checks](docs/RING-RC.md).

Select it where it is, press <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> and pick what you want. The answer opens next to your pointer. Orbit Companion, Orbit for short, works in your browser, your email, your documents, almost anywhere you can select text. It is a small native app written in Rust, free, with no account, and it talks to the AI you choose: Gemini, OpenAI, Anthropic, Ollama on your own PC, or any OpenAI-compatible server.

<a href="https://orbitcompanion.vercel.app/en/#orbit"><img src="media/orbit-demo.gif" width="100%" alt="Orbit in use: text is selected, the ring opens and the answer appears beside it"></a>

> [!NOTE]
> Orbit Companion is developed from [Orbit by Yasine8710](https://github.com/Yasine8710/orbit), as a fork of that repository. It keeps every upstream feature and adds a desktop companion that can see the window you ask about, screen sharing in the chat and a few safety changes, listed under [What this fork adds](#what-this-fork-adds). Installers here are built by GitHub Actions from this code.

**Contents:** [Features](#one-sentence-five-results) · [What this fork adds](#what-this-fork-adds) · [Install](#install) · [Shortcuts](#shortcuts) · [Privacy](#what-leaves-your-pc) · [Releases](#releases-and-versions) · [Build](#build-from-source) · [Questions](#questions)

## One sentence, five results

Say you select this, typos included:

> The first models will be avialable in stores befor the end of the year.

| | Pick | And you get something like |
|:-:|---|---|
| <img src="media/readme/icon-fix.svg" width="22" alt=""> | **Fix** | The first models will be available in stores before the end of the year. |
| <img src="media/readme/icon-translate.svg" width="22" alt=""> | **Translate** | Les premiers modèles seront disponibles en magasin avant la fin de l'année. |
| <img src="media/readme/icon-rewrite.svg" width="22" alt=""> | **Rewrite** | The first models will reach stores before year-end. |
| <img src="media/readme/icon-simplify.svg" width="22" alt=""> | **Simplify** | You can buy the first models this year. |
| <img src="media/readme/icon-explain.svg" width="22" alt=""> | **Explain** | It gives a launch date: shops will start selling the first ones before January. |

Use **Refine** (**Ctrl+Alt+F**) to shorten, simplify, change tone or type a request. Orbit uses the original input and latest answer without adding window context. **Ctrl+Enter** previews the request. Changing model, provider or endpoint requires a new review. Expand **Before** to compare a verified transformation with **After**.

On Windows, **Ctrl+Alt+V** replaces the original selection only when Orbit can still verify the editable field and range. Look for the shortcut on the result card. For other results, use **Ctrl+Alt+C** to copy.

There are also <img src="media/readme/icon-summarize.svg" width="18" alt=""> **Summarize**, <img src="media/readme/icon-synonyms.svg" width="18" alt=""> **Synonyms** and <img src="media/readme/icon-examples.svg" width="18" alt=""> **Examples**, and you can add four actions of your own.

## When there is nothing to select

**Text inside a picture or a video.** Choose <img src="media/readme/icon-ocr.svg" width="18" alt=""> **Screen text** in the ring and drag a box around the words. Orbit reads them for you. <img src="media/readme/icon-screenshot.svg" width="18" alt=""> **Screenshot** copies the area as a picture instead.

<img src="media/screenshots/ocr-drag.webp" width="100%" alt="Dragging a box around a headline on the screen">

**Just a question.** Press <kbd>Alt</kbd> <kbd>Q</kbd> to open a chat.

<picture><source media="(prefers-color-scheme: dark)" srcset="media/readme/chat-dark.png"><img src="media/readme/chat-light.png" width="100%" alt="Orbit's chat window answering a question"></picture>

## What this fork adds

### Smart Context Profiles · [1.1.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.1.0)

Put **Explain** first in your code editor and **Translate** first in chat. The same **Ctrl+Alt+Space** shortcut opens the menu you chose for each app.

1. Open **Settings → Profiles** and enable **Smart Context Profiles**. Profiles are off by default.
2. Choose **New profile**, **Coding**, **Writing** or **Messaging**. Pick a running app or enter its program name. Templates start without app assignments.
3. Choose up to 12 actions. Drag to reorder or focus an action and press **Alt+↑** or **Alt+↓**. **Save** applies changes the next time you open the menu. **Cancel** discards pending edits.

Orbit matches apps locally and falls back to the global menu when no profile applies. [Try the step-by-step guide](https://orbitcompanion.vercel.app/en/guide/#profiles).

Matching a profile does not share the program name or window title with a provider. Context sharing is a separate setting. A profile changes which actions appear. Selecting a website, program or shortcut still performs that action immediately. See the [1.1.0 validation record](documentation/02-feature-parity-spec.md#scp-06-release-readiness) for platform coverage.

**Smart Ring** is optional. Enable it beside the menu style in Settings and press **Ctrl+Alt+Space**. The first page shows up to four actions. Choose **More** or **Back** to browse. Use **Ask** or **Write** for a blank composer. Only the text you type is used unless you explicitly include a selection or OCR text. Press **Ctrl+Enter** to submit or **Esc** to cancel.

### A companion on your desktop

On a fresh install, select text and press **Ctrl+Alt+Space** to open the Ring at the pointer. The character starts hidden. Enable it in Settings or from the tray. Orbit keeps your saved choice when you update.

A small character (robot, cat, girl or a picture of your own) sits in a corner of the screen. Click it and a chat panel opens right above it, without taking focus from the app you are in. It smiles when an answer is done, droops on an error, falls asleep after 5 minutes and greets you by the time of day. Double-click opens the full chat, drag moves it, right-click hides it.

<img src="media/readme/companion-moods.png" width="100%" alt="The companion greeting with Good morning, as a robot and as a girl, and its happy, sad and asleep moods">

### Ask or act from the character

Type in the character’s panel and press **Enter**. Orbit recognizes common Vietnamese and English requests locally. For other wording, the configured chat model can answer, ask a question, highlight a visible control, or suggest an action in the same request. **Ctrl+Enter** previews a chat request without AI routing.

Orbit asks before acting on an AI suggestion. An app name must appear in your latest message and match a single installed app. For computer control, the confirmation shows the destination and the exact request to send for planning. You still review the plan before execution. The model cannot supply a replacement task or invoke MCP tools from this panel.

| Example | What happens |
|---|---|
| “What does this error mean?” | Orbit answers in chat. |
| “Nút Lưu ở đâu?” | Orbit explains where to look and can highlight the control when the window is shared. |
| “Mở Chrome” or “Open Visual Studio Code” | Orbit looks up the installed application locally. If there is no unique match, use the full installed name. |
| Mở Notepad rồi nhập "hello" | On Windows, Orbit plans this quoted line locally. Enable **Computer control** in **Settings > Voice** and approve the plan. Orbit checks for a blank Notepad editor before typing. Press **Esc** to stop. |

### Ask about the window you are in

Turn on *Let the companion see the window* in **Settings > General**, under Companion (off by default, and Orbit asks before it turns on). Unless you exclude the app or remove the capture in preview, your panel question can include a picture of the window the panel opened over and, on Windows, the names of the buttons, links and text Orbit reads in it with UI Automation. The companion answers about what is on your screen, using the words written there.

| You ask | The companion |
|---|---|
| "Which one do I click to manage user accounts?" in Control Panel | Names the button and draws an orange frame around it for a few seconds. **Show me where** draws it again. It never clicks for you. |
| "How should I answer A?" in a Zalo group chat | Writes a reply and shows **Insert into Zalo**, which pastes it into the message box. Orbit never presses Enter, so you read it and send it yourself. |
| "What does this error mean?" over any app | Reads the message in the window and explains it, without a screenshot from you. |

Press <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> to open the panel over the app in front with the cursor already in its box, and again to close it. You can pick another key in **Settings > General**.

A *Looking at Zalo* chip in the panel names the window it sees; its × keeps the picture and text back until the panel opens again. Nothing is sent while a password box has focus, Orbit never reads a password box or what you typed in a box, and the picture is never saved. On Linux the companion gets the picture alone, so the frame comes from where the model reads the button in the picture.

### Type and open for you

Ask the panel for a command while a terminal is open and it shows a **Type into Command Prompt** button. Orbit types the command into that window and never presses Enter unless you turn on *Run commands without asking*; risky commands (delete, format, registry, shutdown, pipes and the like) always wait for your click. A link in an answer gets **Open in your browser**.

<img src="media/readme/companion-type-into.png" width="100%" alt="The companion panel answering with the cleanmgr command and a Type into Command Prompt button, in light and dark themes">

### Also new

| Feature | What it does |
|---|---|
| **Show my screen** | A button in the chat attaches a picture of your screen to the next message, and you can remove it before sending. |
| **Share what I am working in** | Off by default. When on, the name of the app and the title of the window in front can accompany requests unless you exclude the app or remove those details in preview. |
| **Do it** | Open one app even with computer control off. For longer tasks, enable **Computer control** in **Settings → Voice**, choose a **Control model** and review the plan before Orbit acts. |
| **Busy model retry** | When the provider is overloaded (503 and similar), Orbit asks again after 2 s and 5 s and then tells you plainly that the model is busy. |
| **MCP in Chat** | Connect servers and allow tools in **Settings → MCP**. **MCP OFF** sends ordinary messages. Click **MCP** to let the model choose among allowed tools. Type @ at the start to select one server for this message. If you named it Composio, try `@composio list unread emails`. The model receives tool definitions and results. Review the destination and arguments before approving. |
| **No silent updates** | The upstream installers are unsigned and installed silently, so the update check is off here. You install each release yourself. |

The full list, with the reasons, is in [documentation/01-vision-and-scope.md](documentation/01-vision-and-scope.md) (section 1.5) and [the parity spec](documentation/02-feature-parity-spec.md) (FK-01 to FK-10).

## Install

### Windows 10 or 11

If Orbit reports a missing MSVCP140.dll, VCRUNTIME140.dll or VCRUNTIME140_1.dll, install the latest [Microsoft Visual C++ Redistributable (x64)](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170) and reopen Orbit. This applies to both the installed and portable versions.

1. **[Download Orbit Companion](../../releases/latest/download/Orbit-Companion-Setup.exe)** and open the file. It is under 8 MB.
2. If Windows says it "protected your PC", click **More info**, then **Run anyway**. The installer is not signed yet.
3. Double-click the Orbit icon next to the clock, open **AI provider**, and connect an AI:

| | What you need | Cost |
|---|---|---|
| **Gemini**, **OpenAI** or **Anthropic** | An API key from their website | They may charge for use |
| **Ollama** | Ollama installed on your PC, no key | Free, works offline |
| **Custom** | The address of any OpenAI-compatible server, such as LM Studio or OpenRouter | Depends on the server |

Prefer not to install? Download `Orbit-Companion-Portable-<version>.zip` from the [latest release](../../releases/latest), unzip it anywhere and run `orbit.exe`. Settings, history and keys stay in the `data` folder next to it.

### Linux

Ubuntu 22.04 or newer, Debian 12, Linux Mint 21 and Fedora 40, and other distros through the AppImage. Download the `.deb`, `.rpm`, AppImage or `.tar.gz` from the [latest release](../../releases/latest), for x86_64 or aarch64. Computer control works on X11 and GNOME Wayland.

## Shortcuts

| Keys | What they do |
|---|---|
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd> | Open the ring on the selected text |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>V</kbd> | Replace a verified editable selection when offered (Windows) |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>C</kbd> | Copy the answer |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>F</kbd> | Ask a follow-up |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>T</kbd> | Translate and read aloud |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>R</kbd> | Read the selection aloud |
| <kbd>Alt</kbd> <kbd>Q</kbd> | Open the chat |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>Space</kbd> | Open or close the companion's panel (while the companion is on) |
| <kbd>Esc</kbd> | Close |

You can change them in Settings.

## What leaves your PC

**Privacy & Control · [1.2.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.2.0).** Use the final server URL. Completion requests do not follow redirects. Voice and computer control have separate permissions. Open **Settings → Privacy → Advanced settings** to manage the same sharing switches as General. Under **Approved destinations**, revoke one host and port or confirm **Revoke all**. Orbit asks again the next time an action needs that approval. This leaves keys and history intact.

**Voice Companion · [1.6.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.6.0)** — Open the Companion panel and choose **Voice**. Check where audio, conversation text and replies go, then choose **Single turn** or **Continuous**. Pause for half a second to finish a question. **Interrupt** stops the reply before listening again. **Mute** keeps the mic off until you unmute. **End**, Esc or closing the panel ends the session. Voice turns share no windows and stay out of saved chats. For offline use, select local recognition, a local chat server and an offline system voice.

**Smarter Computer Use · [1.7.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.7.0)** — Computer control prefers Windows UI Automation and Linux AT-SPI controls over screenshots, checks moved targets and post-action effects (without exposing password or field contents), respects Privacy exclusions and capture boundaries, avoids silently repeating confirmed side effects, and adds Pause/Resume (`Ctrl+Alt+P`), focus-change revalidation and Cancel on the non-activating progress card.

**Offline Voice · 1.5.0 (Local dictation & playback voices).** Choose microphone recognition separately from answer processing and playback in **Settings → Voice**. On-device recognition uses `whisper.cpp` with the compiled `whisper-small-q5-1` bundle (`ggml-small-q5_1.bin`, `181.3 MiB`, MIT), verified with SHA-256 across two-slot storage with explicit **Download**, **Cancel**, **Retry**, **Select** and **Remove** actions. Opening Settings starts no download and there is no automatic cloud fallback when Local is selected or missing. Playback lists only system voices marked as local (`localService === true`) alongside Gemini, OpenAI, ElevenLabs, Fish Audio and VieNeu, each with its own saved voice ID and DPAPI/Secret Service API key. Cloud voice lists load only on explicit refresh, **Translate and read** authorizes the translation route separately, and cloud voice preview or spoken replies show a consent prompt naming the provider, text scope and possible charges before sending. On Linux, Orbit treats Speech Dispatcher voices as local. Check that your configured speech engine works offline before reading sensitive text.

**Conversation History · [1.4.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.4.0) (Conversation History & Temporary Chat).** Opt-in local storage for full Chat text, kept off by default for fresh installs and upgrades and stored separately from action history (`chat-history.json`, written atomically with `0o600` permissions on Linux). Enable **Save chat conversations** in **Settings → History** to search, resume, rename, pin and delete chats right from the Chat **History** drawer, with configurable retention (7, 30, 90 days or until deleted; pinned chats stay until deleted). Enabling history never saves earlier open chats retroactively, and **Temporary** chat always bypasses storage even when history is on. Raw attachments, screenshots, microphone recordings, API credentials and private Custom URL paths are never persisted. Opening a saved chat sends nothing; continuing it on a different destination follows the 1.3.0 local-to-remote warning, empty-context default and one-time transfer review rules.

**Saving chats in 1.4.1.** After clearing saved chats, deleting the open chat or turning off conversation history, start a new chat to save future turns with history enabled. If all 100 saved chats are pinned, unpin or delete one to make room before the next save.

**Model Freedom · [1.3.0](https://github.com/buihuynhhung/orbit/releases/tag/v1.3.0) (AI Model Switcher).** Choose any configured provider and model directly from the Chat header without changing global Settings or per-action routes. Opening the picker uses local configuration only; an explicit **Refresh models** queries Ollama or your Custom server without sending chat content or starting downloads. Switching destinations warns on local-to-remote changes, defaults to empty context (holding prior turns, attachments and cached app/title metadata back), keeps per-destination history separate, and requires a one-time Privacy Center transfer review before sending prior messages or files across destinations. Model overrides stay in memory for the current chat session only.

**Settings → Privacy** controls text actions, follow-ups, Chat and Companion. **Ask when needed** (default) asks once per new remote host and port, including LAN servers. Local requests go straight through. **Always ask** previews every request. **Always accept** sends even to new destinations without saving approvals. Previous **Remote requests only** settings upgrade to **Always ask**. Transferring earlier messages to a different destination still requires review. For a one-off preview, press **Ctrl+Enter** on a highlighted text action or in a message or follow-up field. You can also Ctrl-click a text action, click **Preview** in a follow-up or use the eye button in Chat or Companion.

Check the provider, model, address and port. Expand the sections to inspect the content. For keyboard access, press **Ctrl+Alt+F**, then use **Tab** and **Enter**. **Send** authorizes one request unless the card says it will remember the destination. **Cancel** or **Esc** discards the request and restores the Chat draft and attachments.

Under **Optional**, uncheck the app name, window title, previous result, messages or individual attachments to leave them out of this send. Use **Space** to toggle a focused checkbox. Removing a message also excludes its files. A file-only question needs at least one attachment. These choices apply to automatic retries of this request. They leave the visible conversation and global settings unchanged. Review later requests separately.

If permissions or the model change before sending, check the updated preview and confirm again. If Chat or Companion changes provider or endpoint, start a new conversation or return to the original destination to continue.

Under **Excluded applications**, choose **Running apps** or enter a program name without a path. A **Blocked** entry suppresses automatic app names, window titles, Companion screenshots and accessibility text, even with Smart Context Profiles off. Select **Remove** to lift the rule. You can still send typed questions and selected text. **Show my screen** can include excluded windows, so Orbit asks for confirmation when the list has entries. Hide sensitive windows before confirming.

| What | Where it goes |
|---|---|
| **Your text** | Goes to the AI you chose, and only when you pick an action. With Ollama it stays on your PC. |
| **Your API key** | Stays on your PC, encrypted. It is sent only to the AI it belongs to. |
| **Screen text and screenshots** | The picture is never sent. Orbit reads the words on your PC. |
| **Your voice** | Voice commands are off by default. Recognition and playback are configured separately in **Settings → Voice**. Gemini stays the default recognizer; selecting **Local (`whisper.cpp`)** uses the verified `ggml-small-q5_1.bin` (`181.3 MiB`, MIT) bundle on your PC with explicit Download, Cancel, Retry, Select and Remove controls, zero automatic downloads and no cloud fallback. Playback supports system voices marked as local (`localService === true`) and cloud voices (Gemini, OpenAI, ElevenLabs, Fish Audio, VieNeu) with per-provider voice IDs, encrypted keys, explicit voice refresh and consent prompts before cloud preview or spoken replies. |
| **Computer control** | Experimental and off by default. In 1.8.0, choose the control model independently in **Settings → Voice**. Gemini is the default. The chosen provider receives the task and, when needed, control names or a screenshot. Custom never receives screenshots. Ollama receives them only if the model reports image support. |
| **What you are working in** | Off by default. If you turn on Share what I am working in, the name of the app and the title of the window in front go to your AI unless excluded or removed in preview. |
| **The window you ask the companion about** | Off by default. If you turn on Let the companion see the window, a picture of that window, and on Windows the button names and text read in it, go to your AI when included in the question and allowed by the exclusion rules. Never while a password box has focus, never saved. |
| **Your screen in the chat** | Only when you press Show my screen and then Send. The picture goes to the AI you chose. |
| **Tracking** | None. This fork never checks for updates. |

<details>
<summary>Smaller details</summary>
<br>

- Orbit briefly copies your selection to read it, then restores your clipboard. A clipboard manager may record that copy.
- Voice Companion sends audio to the recognizer, conversation text to the chat model and replies to the playback engine you review before starting. Cloud services may charge for use. Changing a destination ends the session.
- Action history is off by default. If you turn it on, results stay on your PC for 7 days.
- Typed Companion conversations stay in memory. Chat can also save conversations locally if you enable history. If you change the provider or server address, start a new conversation or switch back to continue. Changing only the model keeps the conversation.
- Computer control refuses to type in password fields.

</details>

## Releases and versions

GitHub Actions tests and packages eligible code changes on `main` for Windows and Linux. After 1.9.0, automatic releases increment the patch number. Each release includes `SHA256SUMS` and a list of merged pull requests. Changes limited to documentation or `src/site/` do not trigger an app release. To preview the next automatic version, select **auto** and keep **dry_run** checked in the [release workflow](../../actions/workflows/release.yml). You can also choose a minor or major bump manually.

Orbit Companion does not update itself. To update, install the newer release over the old one, or replace `orbit.exe` in the portable folder.

Releases up to v1.0.19 carry the old name, Orbit, and the file `Orbit-RS-Setup.exe`. Installing Orbit Companion over one of them replaces it in place: settings, keys and history stay, and the Start menu shortcut is renamed.

## Build from source

You need Rust (stable). On Windows use the MSVC toolchain; on Ubuntu or Debian install the libraries listed in [CONTRIBUTING](CONTRIBUTING.md#set-up).

```
cd src
cargo test --workspace
cargo build --release -p orbit-app
cargo build --release -p orbit-setup   # Windows installer
```

The installer lands in `src/target/release/Orbit-Companion-Setup.exe`. For the portable zip, run `python scripts/portable_zip.py` from the repository root after building `orbit-app`. The [documentation](documentation/) explains how Orbit works inside, starting with the [architecture](documentation/03-architecture.md).

## Questions

<details>
<summary><b>Nothing happens when I press the shortcut.</b></summary>
<br>

Select some text first. Orbit can't read text in apps that run as administrator.

</details>

<details>
<summary><b>Insert into does nothing.</b></summary>
<br>

Click back into the window you asked about first: Orbit only pastes into it while it is in front again, and Windows keeps it from pasting into apps run as administrator.

</details>

<details>
<summary><b>Which languages does it speak?</b></summary>
<br>

It translates into 111 languages. Its own menus are in English, French, Spanish, German, Arabic, Persian, Turkish and Simplified Chinese.

</details>

<details>
<summary><b>Gemini says "The model is busy right now".</b></summary>
<br>

The model is overloaded on Google's side. Wait a moment, or pick another model in **AI provider**.

</details>

<details>
<summary><b>I have the original Orbit installed. Can I switch?</b></summary>
<br>

Yes. Quit it, then run this fork's installer. Both use the same settings folder, so your keys and settings stay.

</details>

## Contributing

Something broken, or an idea? [Open an issue](../../issues). Want to help? Read [CONTRIBUTING](CONTRIBUTING.md). Pull requests are checked on Windows and Linux by GitHub Actions. Found a security problem? Report it privately as described in [SECURITY](.github/SECURITY.md). Everyone here follows the [code of conduct](.github/CODE_OF_CONDUCT.md).

## Credits and license

Orbit Companion is developed from Orbit, created by [Yasine8710](https://github.com/Yasine8710/orbit), and is maintained by [buihuynhhung](https://github.com/buihuynhhung). Open source under the [MIT license](LICENSE).
