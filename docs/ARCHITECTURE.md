# Snugbolt architecture

```
crates/snugbolt-core      pure Rust: prompt, tool validation, permissions, workspace sandbox, agent loop, store, fit
crates/snugbolt-runtime   I/O: llama-server manager, streaming client, HF, web search, sandbox (Boa), commands, git
src-tauri                 thin Tauri v2 shell: commands + events, app state, persistence glue
src                       React UI (no UI library, hand-written CSS), mock backend for browser preview
```

## Why this shape
- **Reliability and lightness.** Core logic is plain Rust with traits (`Llm`, `Host`), so it is unit-tested without a GPU,
  a window or a network. The shell stays small. The UI uses no component or icon library (240 KB JS, 78 KB gzipped).
- **One model slot.** `llama-server` runs with `-np 1`, `-fit on` (layers placed automatically), flash attention,
  prompt-cache reuse and optional idle sleep. The model file is memory-mapped, so reloads are fast once cached.
- **Phone later.** `snugbolt-core` and `snugbolt-runtime` have no Tauri dependency.

## The agent loop (core/agent.rs)
The model proposes a tool call. Rust then: validates name and arguments, plans file edits with a diff, asks
the permission layer (Plan/Ask/Accept edits/Full), asks the user when needed, executes, trims the result, and feeds it back.
Limits: 3 calls per message, configurable total steps, repeated identical calls stopped, two invalid calls in a row
force a plain answer. Tool schemas are sent only for the active mode and enabled tools; the startup prompt stays tiny.

## Safety model
- Paths are resolved and must stay inside a workspace folder (symlinks and `..` cannot escape).
- Dangerous commands (`rm -rf /`, `format`, `curl | sh`, ...) never run, in any mode.
- The code interpreter is an in-process JavaScript engine with no file, network, process or module access,
  bounded loops and recursion, and a time limit.
- Local engine traffic never goes through a proxy; downloads honor system certificates and proxy settings.
- The engine never outlives the app: Windows job object, plus a stale-process cleanup at the next start.
- No telemetry. Network use is limited to what the user asks: search, model downloads, engine updates.

## Testing
- `cargo test`: core (55) and runtime (49) unit tests, including real git repos, streaming commands, cancel/timeout,
  the sandbox and its escape attempts, Hugging Face parsing, engine arguments.
- Live tests (opt-in): a real llama-server and model: chat, file tools, edit with approval, code sandbox, web, HF download/resume.
- `npm test`: i18n parity (Hindi = English keys), markdown safety, stream/attachment/export logic.
- `npm run e2e`: 40+ browser checks against the mock backend (race conditions, approvals, terminal, git, undo, attachments...).
- The real desktop app was also driven under a virtual display (auto-load, chat through the Rust command and event channel).

## Known limits
- GPU speed and the Windows installer must be measured on a real Windows PC (CI builds them).
- Terminal is a line terminal (one command at a time), not a full PTY.
- PDF/Office attachments and images are not supported yet.
- Cloud API providers and the OS-keychain key store are planned, not built.
