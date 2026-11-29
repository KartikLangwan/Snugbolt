# Snugbolt: enhanced brief (v3)

Written from the owner's latest instructions. This is the checklist the work is judged against.

## Goal
A **reliable, stable, fast, lightweight** desktop AI app (Windows first, Rust + Tauri) that runs local GGUF models,
with a polished Claude/ChatGPT/Jan-style Chat and a Claude-Code/Codex-style Code mode. Everything shipped must
actually work. A smaller feature that works beats a bigger one that doesn't.

## Non-negotiables (carried over)
Local first, no telemetry, no silent cloud fallback, keys in OS keychain, chats in local SQLite,
English UI with switchable second language (Hindi), tiny model prompt, Rust validates every tool call,
every write/command goes through the permission posture.

## Work items

### 1. Reliability (first, always)
- One answer at a time. A second send while one is running is refused with a clear message, never a crash or mixed output.
- Switching/deleting a chat or mode while an answer streams must not mix events into another chat.
- Unloading or replacing a model while answering stops the answer cleanly.
- Every failure shows a human message with what to do next (no raw errors, no silent failures).
- Process hygiene: the engine never outlives the app (job object, stale cleanup), no zombie commands (timeouts, kill trees).
- Regression tests for each bug found. Real-app (desktop) end-to-end checks, not only unit tests.

### 2. Logo
- More detailed and premium, less "flat cartoon / AI look". Delivered as SVG + ico + png set, used in the app.

### 3. UI polish
- Keep the Code-mode layout the owner liked. Tighten spacing, typography, empty states, motion, dark mode, focus states.
- Consistent components; no layout jumps; works from 860px wide; keyboard friendly.

### 4. Code mode (Claude Code / Codex / Kilo style)
- Right panel tabs: **Files**, **Changes** (session edits + real `git status`), **Terminal**.
- Terminal: run commands in the workspace folder with streaming output, stop button, history; agent commands appear in it too. (Simple line terminal, not a full PTY; stated plainly.)
- Undo for any applied edit. Project instructions file (`SNUGBOLT.md` / `AGENTS.md` / `CLAUDE.md`) read into the prompt (size-capped).
- Settings: default permission mode, command timeout, max agent steps, project-instructions toggle.
- Already done: workspaces (multiple folders), 4 permission postures, diff approval, blocked dangerous commands, path sandbox.

### 5. Chat (ChatGPT / Claude / Jan style)
- Attach documents (text, code, markdown, CSV, JSON, logs) as context; PDF/images only if they truly work.
- Thinking mode (auto/on/off) with a collapsible "thought" block for reasoning models.
- Code interpreter: run JavaScript in an isolated in-process sandbox (no files, no network) for calculations and data work.
- Composer tools menu (web search, code interpreter, thinking, attach), regenerate, copy, export chat to Markdown, custom instructions.

### 6. Performance
- Lazy everything, small bundle, models mmap-loaded and kept warm, idle unload, one slot, prompt-cache reuse.
- Measure and report: UI bundle size, engine load time, tokens/sec (on this CPU box; GPU numbers need the owner's PC).

## Definition of done (per feature)
1. Works in the real desktop app (xvfb + real llama-server where possible).
2. Unit/integration tests cover the logic and the failure paths.
3. English + Hindi strings (parity test passes).
4. No new warnings; `cargo test`, `npm test`, `tsc`, build all green.
5. Reported honestly: what was verified, what was not.
