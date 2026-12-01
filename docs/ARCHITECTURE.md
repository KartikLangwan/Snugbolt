# Snugbolt architecture

```
crates/snugbolt-core      pure Rust: prompt, tool validation, permissions, workspace sandbox, agent loop, store, fit
crates/snugbolt-runtime   I/O: llama-server manager, streaming client, HF, web search, sandbox (Boa), commands, git,
                          MCP client, cloud providers, OS keychain, document reading (PDF/Office)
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

## Extra tools and the cloud
- **MCP** (`runtime/mcp.rs`): stdio and HTTP transports, JSON-RPC, paged tool lists, timeouts, process-tree kill (job object on Windows).
  Tools reach the model as `mcp_<server>_<tool>` functions through `Host::external_tools`; Rust checks the arguments against
  the tool's schema and treats every call like running a command (never in Plan mode, ask unless the server is trusted).
- **Cloud** (`runtime/cloud.rs`, `secrets.rs`): the same streaming client with a different base URL and the user's key.
  Keys are read from the OS keychain only when a request is made, never returned to the UI, never in files or logs.
  The UI chooses local or cloud per message; there is no fallback in either direction.
- **Pictures**: stored as small JPEG files, referenced by `[[image: name]]` markers in the message; sent as image parts when
  the loaded model has a projector (`<model>.mmproj.gguf` next to it, passed as `--mmproj`).

## The AI browser (runtime/browser.rs)
The model can drive a real browser shown in the side panel. It is the PC's own Edge or Chrome, started by Snugbolt with
`--remote-debugging-port` on 127.0.0.1 and **its own empty profile folder** (no cookies or logins of the user), controlled over
the DevTools protocol with one small websocket dependency (`tungstenite`). It is **off by default** (Settings > Connections).
Tools (`browser_open/read/click/type/screenshot`) are sent to the model only while it is on. Safety: only http(s); addresses on
this PC or the home network (loopback, private, link-local, `.local`, numeric forms) are refused for the AI, also after
redirects and clicks; page text is trimmed and marked as untrusted data; clicking and typing are asked first (never in Plan mode,
free in Full access); in Code mode opening a page asks first because project files could be smuggled out in a URL.
`tests/live_browser.rs` drives a real Chromium against a local page (open, read, click by words, type + Enter, screenshot).

Tabs: each tab has its own DevTools connection (`/json/new`, `/json/activate`, `/json/close`); tabs a page opens by itself are
picked up from `/json/list`. The panel sets the page size to about 1.4 times its own width (`Emulation.setDeviceMetricsOverride`)
so the picture is readable, and passes the user's clicks, wheel and keys to the page (`Input.dispatchMouseEvent`, `insertText`).
Before starting, leftover browser processes that use the app's private profile (from a crashed run) are ended; the user's own
browser is never touched.

## Compacting (core/compact.rs)
Before each message the app measures the stored history against the room in the window (window minus system prompt and a
reserve for the answer). At 90 percent the whole chat (every user message in full, replies and tool results shortened) goes
to the compact model with its own start-up prompt ("you are the memory of a chat app ..."). The recommended compact model is
Huihui Qwen3.5 0.8B abliterated (0.53 GB, Settings > AI & Models), started only for the summary and stopped right after; the
main model can do it instead. The summary is tidied (leaked thinking and repeated lines removed), checked (headings alone or an
echoed template are rejected; then a summary is built from the messages without a model) and stored as a `summary` row. The
main model's context then holds only the summary plus the message being answered; the chat shows the summary as a card.
During a run, old tool results are shortened before the window overflows. `/compact` summarises the whole chat on demand.

## Deep research (core/research.rs)
Chat only, switched on by the user (+ menu or `/research`). The app runs it step by step instead of relying on a small model
to follow a long prompt: the model plans 3 to 6 search queries; for each the app searches and opens the two best new pages
(up to 12); after every page the model writes up to five notes; a failed search is tried again with the whole question and a
failing page is skipped for the next result. The report is written from the notes only, and the app adds the source links.
Every model call holds one page at most, so this works with small context windows. The owner approved this exception to the
3-tool-call rule on 30 Nov 2026.

## The helper model (sub-agent)
Optional second small model (Settings > AI & Models, switched on in a chat). Only then the `helper` tool exists. It is started
on a second port when enough memory is free, does read-only work (Plan posture, no commands, no web) and returns at most
1500 characters, so the main model's context stays free. It stops when the main model is unloaded.

## Projects and sessions (Code mode)
Each Code session belongs to one project folder (`chats.project` in SQLite; older sessions have none and keep working in every
added folder). The folder is checked against the user's list when the session is created and again on every message
(`AppState::session_roots`), so the agent, `@file` search, the Files panel and the terminal only ever see that project.
Deleting a project asks first, then deletes its sessions (with their pictures and undo records); files on disk are never touched.

The page keeps a session that is still answering mounted but hidden when another one is opened ("parked" in `App.tsx`), so a
long task or a pending approval carries on and comes back as it was. There is one engine slot, so a message sent in another
session meanwhile waits and goes out when the running answer is done.

## Safety model
- Paths are resolved and must stay inside a workspace folder (symlinks and `..` cannot escape).
- Dangerous commands (`rm -rf /`, `format`, `curl | sh`, ...) never run, in any mode.
- The code interpreter is an in-process JavaScript engine with no file, network, process or module access,
  bounded loops and recursion, and a time limit.
- Local engine traffic never goes through a proxy; downloads honor system certificates and proxy settings.
- The engine never outlives the app: Windows job object, plus a stale-process cleanup at the next start.
- No telemetry. Network use is limited to what the user asks: search, model downloads, engine updates.

## Testing
- `cargo test`: core (107), runtime (105) and shell unit tests, including real git repos, streaming commands, cancel/timeout,
  the sandbox and its escape attempts, Hugging Face parsing, engine arguments.
- Live tests (opt-in; without their environment variables they skip and report "ok" without running anything): a real llama-server and model: chat, file tools, edit with approval, code sandbox, web, HF download/resume.
- `npm test` (70): i18n parity (Hindi = English keys), markdown rendering and safety, titles, per-model settings, setup cancel, stream/attachment/export logic.
- `npm run e2e` and the other `e2e/*.mjs` suites: about 230 browser checks against the mock backend (race conditions, approvals,
  terminal, git, undo, attachments, engine install, catalog, context slider, AI browser, CSP, projects and background sessions).
- `e2e/desktop.mjs`: the **real desktop app** (debug build with the frontend inside) driven through WebKitWebDriver + tauri-driver under
  Xvfb, with a real llama-server and real models: load from the menu, answer, calculator tool, Stop, context slider (checks the engine
  really runs with the new `-c`), pictures (text-only model refuses clearly, vision model sees a real picture), PDF/Word reading,
  delete Cancel/Esc with real files, a real Code-mode bug fix by a 4B model (tests pass, Undo all reverts it), terminal, killing the
  engine mid-answer and recovering, Restore to here, the helper model (a second engine), a message sent while a model loads,
  the session's project stored by the real backend, and Ctrl+Q leaving no engine behind.

## Known limits
- GPU speed and the Windows installer must be measured on a real Windows PC (CI builds them).
- The terminal is one scrolling screen with an inline prompt, but one command at a time, not a full PTY (no vim or interactive programs).
- Scanned PDFs (pictures of pages) have no text; OCR is not included.
- MCP and cloud providers were tested against mock servers and local OpenAI-compatible endpoints, not against live paid services.
- Voice output is not built.
- Voice input is deliberately not built: the WebView's speech recognition sends audio to an online service, which breaks
  "stays home". A local speech model (whisper.cpp) would be the honest way, at the cost of another download.
- The self-test judges only the model's first decision per question; scores must be measured on the owner's PC.
