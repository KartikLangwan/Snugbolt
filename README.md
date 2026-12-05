<p align="center">
  <img src="assets/brand/snugbolt-banner.png" alt="Snugbolt: fast AI that stays home" width="860">
</p>

<p align="center">
  <b>A private AI chat and coding app for your own PC.</b><br>
  Runs open models (GGUF, llama.cpp) locally. No account, no telemetry, nothing leaves your computer unless you ask.
</p>

<p align="center">
  <a href="https://github.com/KartikLangwan/snugbolt/releases/latest"><b>Download for Windows</b></a> ·
  <a href="https://kartiklangwan.github.io/snugbolt/">Website</a> ·
  <a href="#features">Features</a> ·
  <a href="#develop">Develop</a>
</p>

<p align="center">
  <img alt="version" src="https://img.shields.io/badge/version-1.4.4-3d68f2">
  <img alt="platform" src="https://img.shields.io/badge/Windows-10%20%7C%2011-1c2130">
  <img alt="local first" src="https://img.shields.io/badge/local--first-no%20telemetry-1a7a4c">
</p>

<p align="center">
  <img src="docs/screens/chat.png" alt="Chat" width="860">
</p>

## Download

Get the latest build from **[Releases](https://github.com/KartikLangwan/snugbolt/releases/latest)**:

| File | What it is |
|---|---|
| `Snugbolt_1.4.4_x64-setup.exe` | Installer (adds a Start menu entry) |
| `Snugbolt-portable.zip` | No install: unzip and run; all data stays next to the app |

**First start:** open **Models**, install the engine (one click, matched to your graphics card), then download one of
the recommended models, or import a `.gguf` you already have. The builds are not code-signed yet, so Windows SmartScreen
may ask you to confirm the first time.

## Features

**Chat**
- Streaming answers with tables, code colouring and copy buttons; a **Local** / **Local network** / **Cloud** badge on every answer
- Stop works instantly (or Esc); answers keep running while you open Settings or switch modes; edit, retry and "continue"
- Automatic compacting near the end of the context window (and /compact), so long chats and tasks keep their goal; failed steps are retried instead of ending the answer
- A message queue like Claude Code: keep typing while the AI answers, the next messages go out one by one
- Pictures for vision models, documents (PDF, Word, Excel, PowerPoint, text, code), web search with source chips
- A JavaScript sandbox for maths and data, thinking mode for reasoning models, personas and memory notes
- An accurate context meter, read from the engine itself

**Code** (in the spirit of Claude Code)
- **Projects** like Claude Code: each session works in one project folder; the sidebar lists projects with their sessions, a chip next to the message box switches projects, deleting a project deletes its history (never its files)
- Answer styles (Fast, Balanced, Deep) and per-model settings: the chat shows thinking and reasoning-effort choices only for models that have them (read from the model file); every model has its own presets, sampling values and note.
- The close button (X) closes the app, keeps it in the tray, or minimises: your choice.
- Sessions keep running in the background while you open another one (approvals wait for you there); five permission modes: Plan, Ask, Accept edits, Full access and Fully restricted (the AI works only inside the project folder)
- Read, search, edit, write and run commands; every edit is a diff you approve; undo one edit or the whole session
- Files, Changes (with git; open any changed file or show it in Explorer), a real-feeling Terminal and a Browser side panel; slash commands, `@file` mentions, a live task list
- Safe by design: paths cannot leave the project, dangerous commands never run, edits refuse to overwrite newer work

**Tool calling that small models can do**
- Forgiving tool and argument names, and tool calls written as plain text are understood and run
- A quick 6-question check when a model is first loaded or imported, with a **good / weak / no tools** badge
- A full 30-question self-test in Models

**Models**
- The top three models for *your* PC first (best for this PC, a light one, an uncensored one); **More options** opens every category (Fast MoE, Everyday, Best quality, Vision, Coding, Uncensored). Each is checked for tool calling
- Hugging Face search and resumable downloads, import any `.gguf`, per-model context and temperature, speed test

**Connections**
- **Ollama, LM Studio or llama-server** on this PC or another PC at home: enter its address, no key needed
- Optional cloud providers with your own key, stored in the Windows Credential Manager; one warning before the first cloud message, never a silent switch
- **Browser access** like Ollama's local server (off by default, protected by a token)
- MCP tool servers, off until you enable them
- **AI browser** (off by default): when you ask for it ("open the browser", a screenshot, clicking, logging in), the AI opens pages in the background with your Edge or Chrome and an empty profile; it reads, clicks, types, scrolls and takes screenshots that show right in the chat (click for full size); other questions use web search; pages on this PC or your network are never opened by it
- An app menu (File, Edit, View, Go, Help) with full screen, zoom and keyboard shortcuts; / commands such as /goal, /compact, /think, /copy
- **Helper model** (off by default): a small second model that does lookups for the main one
- A context slider (4k to 128k) with the memory each size needs; 10k to 20k by default, chosen for your PC

**Everything else**
- Chats in local SQLite, settings in the app's data folder (portable mode keeps them), storage and cache cleaning, chat backup
- Starts hidden with Windows (on by default); the close button minimises to the taskbar (or to the tray, in Settings); Ctrl+Q quits and stops every engine
- Calm light and dark themes, accent colours, text size, reduced motion; English and Hindi

<table>
  <tr>
    <td><img src="docs/screens/code.png" alt="Code mode"></td>
    <td><img src="docs/screens/chat-dark.png" alt="Dark theme"></td>
  </tr>
  <tr>
    <td><img src="docs/screens/models.png" alt="Models"></td>
    <td><img src="docs/screens/settings.png" alt="Settings"></td>
  </tr>
</table>

## Privacy

No telemetry, no analytics, no crash reports. The network is used only for what you ask for: web search, model and
engine downloads, an opt-in update check, and cloud providers you add yourself. **Settings > Diagnostics** lists every
connection the app made.

## Develop

```bash
npm install
npm run dev              # UI in the browser with a mock backend
npm run tauri dev        # the full desktop app
cargo test -p snugbolt-core -p snugbolt-runtime
npm test
npm run build && npx vite preview --port 4173 &  npm run e2e
```

Live tests with a real engine: set `SNUGBOLT_LLAMA_SERVER` and `SNUGBOLT_TEST_MODEL`, then
`cargo test -p snugbolt-runtime --test live_engine -- --nocapture`. Architecture notes: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Made by

**Kartik Langwan**, an independent developer in Delhi. Websites, tools, apps and Discord bots that feel good to use.
Portfolio: **[kartiklangwan.runs-on.dev](https://kartiklangwan.runs-on.dev)** · GitHub: [@KartikLangwan](https://github.com/KartikLangwan)

Design ideas from open-source projects are credited in [NOTICE](NOTICE). llama.cpp is MIT licensed.
