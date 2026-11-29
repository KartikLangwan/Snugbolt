# Snugbolt

**Fast AI that stays home.** A lightweight, local-first AI chat and coding app for your PC.

Run open models (GGUF, via llama.cpp) on your own machine. Chat like ChatGPT/Claude, or switch to **Code** mode
and let a local model read, edit and test a project, with every change shown as a diff and approved by you.

## What it does

**Chat**
- Streaming answers with Markdown (tables, nested lists, code blocks with colouring and copy buttons), a Local or Cloud badge on every answer,
  honest speed readout, regenerate, stop (instant, even while the model reads a long prompt), "Continue" when an answer hit the length limit
- Answers keep running when you open Settings or switch modes; the sidebar marks the chat that is writing
- A memory meter shows how full the model's context window is; jump-to-latest button; short automatic chat titles
- Edit and resend a message, pinned chats, search inside chat text, personas, memory notes, a Ctrl+K command palette
- Pictures: attach, paste or drop images for vision models (shrunk on your PC first)
- Attach documents: PDF, Word, Excel, PowerPoint, text, code, CSV, JSON (text is read locally)
- Web search (Exa keyless, DuckDuckGo fallback) with source chips
- Code interpreter: JavaScript in an isolated sandbox (no files, no network) for maths and data
- Thinking mode for reasoning models, shown as a collapsible "thought process"
- Custom instructions, chat export to Markdown, backup of all chats to one JSON file (and import)

**Code** (Claude Code / Codex style)
- Add project folders; four permission modes: Plan (read-only), Ask, Accept edits, Full access
- Agent tools: read, list, glob, grep, edit, write, run command, plus a live task list. Every edit shows a diff; undo one edit or the whole session
- Works with Windows (CRLF) files; an edit is refused if the file changed while the approval was waiting; earlier steps are remembered as short notes
- Right panel: Files, Changes (session edits + `git status` with diffs) and a Terminal (streaming output, stop, history)
- Slash commands (`/plan`, `/ask`, `/accept`, `/full`, `/terminal`, `/clear`) and `@file` mentions
- Project notes file (`SNUGBOLT.md`, `AGENTS.md` or `CLAUDE.md`) is given to the model
- Safety: paths cannot leave the project folder, dangerous commands are always blocked (checked word by word, any spelling), commands that
  could read outside the project always ask, opening web pages asks first in Code mode, timeouts and output caps

**Tools (MCP)**
- Add MCP servers (a program on your PC, or a web address). Off until you enable them; every call asks first
  (a server can be marked trusted). Blocked in Plan mode. Paste a config from other apps to import it.

**Models**
- Recommended models for *your* PC, including Mixture-of-Experts models that answer like a big model and run like a small one
  (see [docs/MODELS.md](docs/MODELS.md) for the research and measured speeds)
- One-click engine install (llama.cpp, matched to your GPU), Hugging Face search and download with resume, speed test
- "Fits your GPU" badge with an estimated speed on CPU, import any `.gguf`, the last model loads automatically (cancellable), idle unload
- Per-model context length and temperature; a built-in 30-question self-test that shows whether a model picks the right tool

**Cloud (optional, secondary)**
- Add OpenAI, Anthropic, OpenRouter, Groq, DeepSeek, Gemini or any OpenAI-compatible server with your own key.
  Keys live in the OS keychain only. One warning before the first cloud message. No automatic switching between local and cloud.

**Everything else**
- Chats in local SQLite, settings in the data folder (portable mode keeps them), Hugging Face token in the OS keychain,
  web tools can never open addresses on your PC or local network, no telemetry, English UI + Hindi, light/dark themes, accent colours, text size, spacing,
  reduced motion and high contrast

## Develop
```bash
npm install
npm run dev              # UI in the browser with a mock backend
npm run tauri dev        # the full desktop app
cargo test -p snugbolt-core -p snugbolt-runtime
npm test
npm run build && npx vite preview --port 4173 &  npm run e2e     # browser end-to-end tests
```
Live tests against a real engine: set `SNUGBOLT_LLAMA_SERVER` and `SNUGBOLT_TEST_MODEL`, then
`cargo test -p snugbolt-runtime --test live_engine -- --nocapture`.

## Windows builds
Run the "Windows build" workflow in GitHub Actions: it produces an NSIS installer and a portable zip
(a `portable.flag` file next to the exe keeps all data in `./data`).

## Docs
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) · [docs/BRIEF.md](docs/BRIEF.md) · [docs/PLAN.md](docs/PLAN.md)

## Credits
Design ideas from open-source projects, see [NOTICE](NOTICE).
