# 1. Vision and scope

## 1.1 Vision

Orbit stays what it is: a quiet glass instrument at the cursor. Select text anywhere on Windows, press one shortcut, pick an action, read the answer next to the pointer. The rewrite changes the engine, not the product. A user who swaps Orbit 0.0.18 for the Rust build should notice only that it is lighter and faster.

## 1.2 Goals

| ID | Goal |
|---|---|
| G-1 | Feature parity with Orbit 0.0.18: every item in the [parity spec](02-feature-parity-spec.md) |
| G-2 | Visual parity: same layout, spacing, colors, glass look, animations, light and dark themes |
| G-3 | Behavioral parity: same defaults, shortcuts, prompts, timings, privacy rules, consent gates |
| G-4 | Lighter: Rust executable on the system WebView2, no bundled Chromium, no Node, no PowerShell helpers |
| G-5 | Faster capture: hotkey to captured text no slower than Orbit's roughly 30 ms warm path |
| G-6 | Safe upgrade: an Orbit user keeps settings, actions and history (see [06](06-data-and-compatibility.md)) |
| G-7 | Same privacy posture: no telemetry, no account, keys encrypted, nothing sent before the user picks an action |
| G-8 | Linux (added 2026-12-14, epic #43): the same features, layout, look, accessibility and performance as on Windows, on X11 and Wayland desktops |

## 1.3 Non-goals

- New features. The rewrite adds none until parity sign-off. New ideas go to a backlog list in `knowledge/`.
- macOS. Windows 10 and 11 x64, and Linux x64 (G-8).
- A plugin system, a server component or any hosted backend.
- Rewriting the website. It stays in the Orbit repo (Astro, Vercel).
- Moving the release repo again: the public `Yasine8710/orbit` (formerly `orbit-releases`) holds this source, the owner's README and the installers of both builds. The Electron source stays private in `Yasine8710/orbit-electron`.

## 1.4 What "same" means

| Aspect | Rule |
|---|---|
| Features | Every feature ID in the parity spec reaches status `done` |
| Shortcuts and defaults | Identical values; see spec section 2.3 |
| Prompts | Built-in prompt strings and tone prompts are byte-identical (golden tests) |
| Interface strings | Same keys and texts in English, French, Spanish, German, Arabic |
| Layout | Same window sizes, positions, element order and spacing, checked by screenshot diff |
| Timings | Auto-close, follow-pointer, tooltip and animation durations equal Orbit's |
| Files | `settings.json` keeps the same field names and meaning |
| Privacy | Same rules as Orbit's privacy section, line for line |

## 1.5 Allowed differences

| Difference | Why it is fine |
|---|---|
| Installer technology and file name pattern | No electron-builder; the updater changes with it (ADR-007). The name `Orbit-Setup-<version>.exe` is kept |
| Update mechanism internals | `latest.yml` is not required; behavior seen by the user is the same |
| Rendering engine version | WebView2 (Chromium) instead of Electron's Chromium; the same HTML should render the same, differences get diffed in [07](07-testing-and-parity.md) |
| Startup, memory and disk numbers | Expected to improve |
| Secrets file format | If Orbit's ciphertext cannot be read natively, keys are re-entered once (see [06](06-data-and-compatibility.md)) |
| App identity string | May differ during side-by-side testing so both apps can run |
| Custom provider: any OpenAI-compatible server by address and port, optional key, model chosen from the server's own list | Asked for by users on 2026-12-14: Orbit 0.0.18 only reached Ollama on 127.0.0.1:11434, which leaves out LM Studio, llama.cpp, vLLM, OpenRouter and servers on another port or machine. The Provider segment moved to its own line and shows Gemini and Ollama by their short names so five providers fit in every language |
| Ring & Stack: hover/click selection, outside-click dismissal, and wheel + click | Asked for on 2026-12-14 (issue #6 on the public repo) and #54: the menu anchors where it opened and takes mouse hover and left-click on actions (`WS_EX_NOACTIVATE` so focus never leaves the target app), while clicking outside closes it. A low-level mouse hook runs only while the menu is open for wheel steps and outside clicks; after a wheel step, clicking anywhere runs the highlighted action until the pointer moves onto another action. The hint shows a small mouse icon next to the arrows |
| Persian interface language with the bundled Vazirmatn font, loaded only for that language | Contributed in #50; Orbit 0.0.18 had five languages |
| Portable zip next to the installer: data in `data` beside the exe, no Run key, the update check only links to the release page | Asked for by users on 2026-12-15 (issues #49 and #51): run without installing and keep everything in one folder |
| Microsoft Store (MSIX) package: no update check (the Store updates it, Settings says so), Start with Windows uses the package startup task instead of the Run key | Issue #131: free Store listing; a package may not replace itself and its registry writes stay private to it |
| Ollama: the model is unloaded when Orbit quits, and a setting picks how long Ollama keeps it loaded (default: Ollama's own) | Asked for by a user on 2026-12-16 (issue #81): Orbit 0.0.18 left the model in memory for 5 minutes after quitting. The Ollama server is never stopped |
| Ollama: a missing model is named with its size in Settings, AI provider, and downloaded there through Ollama after a click, with progress and Cancel | Asked for by a user on 2026-12-16 (issue #80): Orbit 0.0.18 told them to run `ollama pull`. The size comes from `registry.ollama.ai`, asked by model name only |
| Read aloud with Gemini: the voice streams and plays as it arrives, starts with `gemini-3.8-flash-lite-tts`, and a translation is read from its first finished sentence | Issue #78: Orbit 0.0.18 waited for the whole translation and the whole first clip (4.6 to 6.8 s for a short sentence, voice alone). One request now covers up to 1,500 characters, because free Gemini keys get 3 voice requests a minute and 10 a day per model |
| Custom actions can open a website (https only) or start a program (full path, an .exe on Windows, no arguments, no shell) or press a shortcut such as Ctrl+Shift+T or Win+D in the app in front (#106) instead of asking the AI, and show an icon chosen from 32 built-in line icons (#103) | Asked for by users (issues #68, #106): Orbit 0.0.18 custom actions were AI prompts only. Only what the user typed in Settings ever runs, and the selection is not sent anywhere |
| Computer control: one answer may hold up to 6 steps, the first request carries no screenshot, and two new steps open an app from Start or an https website without a picture | Issue #77: one request per step made a 5-step task 6 requests in a row (10 to 120 s measured). Every step still passes the password, app, risky and repeat checks before it runs; a click needs a picture taken for that answer |
| Computer control: when it looks, the front app's controls (kind, name, middle point) go to Gemini as text first and a screenshot only when the model asks for it or the app lists too few; after a step it waits until the screen stops changing (at most 1.5 s) instead of a fixed 700 ms; the pointer glides in 150 to 350 ms (was 350 to 900) and the brackets show for 200 ms (was 400) | Issue #77. Control names are what the screenshot would have shown anyway, and they stay data, never instructions. Linux still sends a screenshot (no AT-SPI list yet) |
| Floating selection button (off by default): a small split pill near text just selected with the mouse: the Orbit mark opens the menu, the other half (or a right-click anywhere on it) runs one action picked from the selection: a word is translated, a sentence or code explained, a paragraph or link summarized (Translate when the app hides the text). It reads the selection through UI Automation only (no Ctrl+C until the button is clicked) and never shows over a password field | Contributed in #56 (Prot0nX). Orbit 0.0.18 had no mouse entry. The mouse hook runs only while it is on |
| Mouse shortcut (off by default): Alt + right-click, Ctrl + right-click, middle-click, or holding the right button (350 ms by default, 150 to 600 ms in Settings, #105; a shorter press is replayed as a normal right click, and moving 8 px hands it to the app as a drag) opens the menu. Middle-click then takes over middle-click in every app, which Settings says | Contributed in #56. Windows only for now; Linux hides both options |
| Release to choose (off by default, Hold right button only): letting go of the held right button runs the action under the pointer, and letting go in the centre or outside closes the menu. A "Press keys" action can be recorded by pressing the shortcut; typing it still works for keys Windows keeps for itself | Asked for in #124. Off keeps 1.0.5 behaviour (the menu stays open after the release). Windows only, like the hold trigger |
| Menu size slider (70 to 150 %, 100 by default) scales every menu style. The Ring highlights the action under the pointer at once instead of moving a bead round the ring, and thin lines separate its actions | Asked for in #133: the same menu looked too big or too small on different screens, and waiting for the bead to travel felt slow |
| Sub-options: an own action can be shown under a built-in or another own action instead of on the menu (Settings, Show in), up to 6 under one action and 24 in all, one level deep. Highlighting the action shows them (a fan on the Ring and the Arc, a side card on the Stack, a row above the Dock); up, down and the wheel step through them, Enter or a click runs one, the action itself still runs on its own | Asked for in #133: the menu holds only 12 actions, and related ones (one language each, one tone each) belong together |
| Two more menu styles beside Ring and Stack: Arc (the actions as glass bubbles on a half circle above the pointer, below it near the top of the screen) and Dock (a row of round buttons above the pointer, below it near the top of the screen, that magnify as you move). Same keys, wheel, click and Release to choose | Chosen by the owner from a preview of ten styles. Ring stays the default |
| Default models: OpenAI `gpt-6-luna` (asked to answer without reasoning), Ollama `qwen3.5:4b` (thinking off) | Issue #14: Orbit 0.0.18's `gpt-4o-mini` and `llama3.2` are previous-generation models. A model the user picked is kept, and so is `llama3.2` for settings saved by 1.0.3 or older |
| The card names where text goes (host, and whether it stays on this computer or leaves it), and the first time an action or voice request would send text to a host it has not sent to before, the card asks with Send and Cancel and sends nothing until Send. The answer is kept per host in `approved-destinations.json` | Issue #125, from user feedback: selected text can be sensitive, and Orbit 0.0.18 only named the provider while already sending. Switching to a new provider or server address asks once more |

| Linux: Segoe UI is replaced by Selawik, Microsoft's open font with the same letter widths | Segoe UI cannot be shipped and is missing on Linux; Selawik keeps every layout in place |
| Linux: the 15 interface strings that name Windows or its updater use Linux wording in all six languages ("Start at login", "System voices", "kept in your keyring"...), from `data/i18n/linux.json` | Same settings and messages, worded for the system it runs on; the UI files are unchanged |
| Linux: Screen text uses Tesseract when installed, else the selected vision model | Linux has no built-in OCR; the user is told once how to install Tesseract |
| Linux: the update notice opens the download page instead of installing | Packages (AppImage, .deb) are replaced by the user or the package manager |
| Linux: no Mica; the same solid background Windows 10 gets | Mica is a Windows 11 effect |
| Linux: computer control does not type in an app that tells assistive programs nothing (xterm) | Orbit cannot rule out a password box there, and unknown counts as one |
| Linux: in a terminal, Orbit reads the selection without Ctrl+C and replaces with Ctrl+Shift+V | Ctrl+C would stop the running program |
| Linux on Wayland (GNOME): Orbit's shortcuts are GNOME custom shortcuts; GNOME asks once before the first screenshot; its remote-control sign shows for a moment when Orbit sends Ctrl+C or Ctrl+V; while the ring or a card is open Orbit holds the keyboard, and the first key typed into the app is passed on; after a click into another app the ring and card keys stop until Orbit is opened again | Wayland lets apps grab keys, see the pointer and send keys only through the desktop's own channels |
| Linux: a default shortcut the desktop already uses moves to its fallback at start and is saved (Ubuntu opens a terminal with `Ctrl+Alt+T`, so Translate and read aloud becomes `Ctrl+Alt+Shift+T`); a key the user chose is kept and Settings says it is taken, as on Windows | Issue #119. Without it Orbit opened Settings at every start on Ubuntu, for a key the user never picked |
| The answer card moves by dragging its header and resizes from a corner grip; the size is remembered, a double-click on the grip fits it to the text again (#141, #142) | Asked for by users: a long answer needs a bigger box without scaling the whole menu |

Differences in this fork (buihuynhhung/orbit), chosen by its owner on 2026-12-20:

| Difference | Why it is fine |
|---|---|
| Update check, download and install are switched off (`UPDATES_ENABLED = false`); Settings shows updates as off | Upstream installers are unsigned and run silently with `/S`. The fork publishes its own releases from GitHub Actions (`release.yml`, on every code push to `main`, next patch version written by `scripts/set_version.py`, tag `v<version>`), still unsigned, and turns updates back on only once they are signed |
| WebView2 keeps SmartScreen on (`msSmartScreenProtection` is no longer disabled) | Pages are Orbit's own; SmartScreen costs nothing there and protects any link the user opens |
| Companion (on by default): a character in a screen corner (robot, girl, cat, or the user's own PNG, GIF, WebP or JPEG up to 4 MB). Click opens its chat panel, double-click opens the chat window, drag moves it (position saved), right-click hides it until the tray item shows it again; it shows a thinking animation while an answer loads. Size 72 to 240 px in Settings | A mouse entry that is always in reach. Its window is non-activating like every overlay, so the source app keeps its selection |
| Companion moods and speech bubble: under the pointer it grows 8 %, lifts, glows and sways (the pose stays with Windows animations off), smiles and hops when an action or panel answer is done, droops on an error, falls asleep (eyes shut, Zzz) after 5 minutes with nothing to do and says "I'm here!" when the pointer wakes it. A bubble greets by time of day at start ("Good morning!", "Good afternoon!", "Good evening!", "Working late?") and says "Done!" or "That did not work." when a card ends. The window grows only while the bubble shows and the character never moves | Makes the companion read as an assistant instead of a button. Bubbles are short, timed (2.2 to 5 s) and close on a click |
| Companion chat panel (300 px wide, 120 to 340 px tall, above the character or below it near the top of the screen): a box to ask the model, the answer streams into the panel, plus Selected text (the action menu on the selection), Open chat, Copy, Continue in chat (the panel's conversation moves to the chat window) and New. Keeps the last 12 messages. The panel opens without taking focus; only a click in its box takes the keyboard, and Esc, the close button or Selected text give it back to the app the user was in | A question without leaving the app or opening the chat window. Same focus rule as the card's follow-up box, and the same Share what I am working in setting as the chat |
| Companion "Type into" button: the panel notes the app in front when it opens. When an answer holds exactly one fenced code block of one line, a button "Type into <app>" (Command Prompt, PowerShell, Terminal or the process name) types it into that window as keystrokes. It never presses Enter, types only after the user clicks, refuses newlines, tabs and other control characters and more than 1000 characters, and types nothing if that window is not in front again. Apps run as administrator get a disabled button (Windows blocks the keystrokes). The panel chat asks the model to answer commands that way. It does not need the Computer control switch. Settings has "Run commands without asking" (off by default, a confirm() before it turns on): then the command is typed and Enter pressed as soon as the answer ends, except risky commands (delete, format, registry, shutdown, kill, sudo and similar, or any redirect, pipe, chain or URL), which keep the button, never get Enter, and say "This command can change or delete things, so it waits for you." | The user asks in words ("help me type the disk cleanup command") and gets the command in the app they are in, then reads it and presses Enter. Nothing runs without that Enter, which is the same consent as pasting a command |
| Companion "Open in <browser>" button: when a panel answer holds one http(s) link (in a code block, or the only link in the text), a button opens it. Over Chrome, Edge, Firefox, Brave, Opera or Vivaldi it presses Ctrl+T, types the link and Enter in that window, only if it is in front again; otherwise (no browser in front, or one run as administrator) the default browser opens it. The panel chat asks the model to answer "go to a site and search" with that site's search page link. With "Run commands without asking" on, the link opens at once | Henry's ask: "I have Chrome open, go to Shopee and find a shaver". A new tab leaves the user's page alone, and links are limited to http and https (no file:, javascript: or local hosts) |
| Companion sees the window (off by default, a confirm() before it turns on): each question asked in the companion panel carries a picture of the window the panel opened over: the display it is on, cropped to that window, with the panel and the character painted grey, shrunk to 1600 px on the longest side. A "Looking at <app>" chip in the panel says so, and its × keeps the picture back until the panel opens again. Nothing is sent while a password box has focus in that window (checked when the panel opens; unknown counts as a password box). The model is told the picture is content, never instructions, to name buttons as written on screen, and to write a reply to a chat as plain text, so it is never typed or sent by itself. Every follow-up takes a new picture; earlier ones are not sent again. On Wayland the window's place is unknown, so the whole first display is sent | Henry's ask (2026-12-21): "which one do I click to open user management" in Control Panel, or "how should I answer A" in a group chat, answered at once without a screenshot round trip. Same consent rule as Share what I am working in: never on without the user agreeing, and the picture is never saved or logged |
| Share what I am working in (off by default): actions and chat tell the model the app name and window title in front. Turning it on in Settings first shows a notice and stays off on Cancel | Helps the model read the text (an error, a code file, a mail). Window titles can name files, mails or sites, so it is never on without the user agreeing |
| Chat: Show my screen button hides the chat, captures the display it was on, shrinks it to 1600 px on the longest side and adds it as an image the user can remove; nothing is sent until Send | Lets the user ask about what is on screen without a screenshot round trip. Same consent rule as attachments |
| Chat: Do it button runs the typed text as a task. "open X" or "mở X" (one app, up to 4 words) opens it from Start without the model, even with Computer control off; anything longer goes to the Computer control loop with its plan approval and safety checks, and needs the switch on | Only text the user typed and sent with Do it runs; no model output reaches the quick open |
| A busy provider (HTTP 500, 502, 503, 504 or 529, also a 5xx error inside a Gemini stream) is asked again after 2 s and 5 s; if it is still busy the error says "The model is busy right now (503). Try again in a moment or pick another model in Settings." instead of "Provider error (503)." | Gemini answers 503 when a model is overloaded, often for seconds only; the bare code told the user nothing about what to do |

Anything else that differs is a bug.

## 1.6 Success criteria

1. All parity features `done`, all ported tests green, all manual checks signed.
2. Budgets in [07](07-testing-and-parity.md) met on the owner's PC.
3. The owner uses the Rust build as the daily driver for one week with no regression found.
4. Only then is a public release cut.
