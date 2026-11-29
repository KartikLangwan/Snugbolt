# Snugbolt

**Fast AI that stays home.** A lightweight, local-first AI chat and coding app for your PC.

Run open models (GGUF, via llama.cpp) on your own machine. Chat like ChatGPT/Claude, or switch to **Code** mode
and let a local model read, edit and test a project, with every change shown as a diff and approved by you.

## What it does

**Chat**
- Streaming answers with Markdown, code blocks and copy buttons, Local/Cloud badge, speed readout, regenerate, stop
- Attach documents (text, code, Markdown, CSV, JSON, logs) with a "+" tools menu, or drag them in
- Web search (Exa keyless, DuckDuckGo fallback) with source chips
- Code interpreter: JavaScript in an isolated sandbox (no files, no network) for maths and data
- Thinking mode for reasoning models, shown as a collapsible "thought process"
- Custom instructions, chat export to Markdown, search, rename, delete

**Code** (Claude Code / Codex style)
- Add project folders; four permission modes: Plan (read-only), Ask, Accept edits, Full access
- Agent tools: read, list, glob, grep, edit, write, run command. Every edit shows a diff; undo any applied edit
- Right panel: Files, Changes (session edits + `git status` with diffs) and a Terminal (streaming output, stop, history)
- Slash commands (`/plan`, `/ask`, `/accept`, `/full`, `/terminal`, `/clear`) and `@file` mentions
- Project notes file (`SNUGBOLT.md`, `AGENTS.md` or `CLAUDE.md`) is given to the model
- Safety: paths cannot leave the project folder, dangerous commands are always blocked, timeouts and output caps

**Models**
- One-click engine install (llama.cpp, matched to your GPU), Hugging Face search and download with resume
- "Fits your GPU" badge, import any `.gguf`, the last model loads automatically, idle unload

**Everything else**
- Chats in local SQLite, no telemetry, API keys (later) in the OS keychain, English UI + Hindi, light/dark themes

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
