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
The model can drive a real browser in the background (there is no browser panel since 1.4.3: its screenshots show in the chat,
and Settings can show it in its own window). It is offered to the model only for a message that asks for it (browser, screenshot,
click, log in, form, tab, "khol"...) or right after a browser step; it closes itself after 5 idle minutes. It is the PC's own Edge or Chrome, started by Snugbolt with
`--remote-debugging-port` on 127.0.0.1 and **its own empty profile folder** (no cookies or logins of the user), controlled over
the DevTools protocol with one small websocket dependency (`tungstenite`). It is **off by default** (Settings > Connections).
Tools (`browser_open/read/click/type/screenshot`) are sent to the model only while it is on. Safety: only http(s); addresses on
this PC or the home network (loopback, private, link-local, `.local`, numeric forms, and public names that resolve to them)
are refused for the AI, also after redirects and clicks; page text is trimmed and marked as untrusted data; clicking and typing are asked first (never in Plan mode,
free in Full access); in Code mode opening a page, a new tab with an address and a web search ask first because project
files could be smuggled out in a URL or query. Opening waits for the new page (the old one is tagged, so its "complete" state
is not mistaken for the new page's). `browser_screenshot` waits until the page has settled (intros and fade-ins, at most ~4 s
after load), refuses an empty tab with a hint to call `browser_open` first, and stores the picture as a chat picture: it is shown
on the tool card in the chat (click for full size) for every model, and sent to the model only if it can see pictures.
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
- The code interpreter is a JavaScript engine (Boa) with no file, network, process or module access and bounded loops and
  recursion. It runs in a separate process (the app started with `--snugbolt-run-js`), killed at the time limit and, on Windows,
  capped at 768 MB by a job object: runaway code can neither keep a CPU busy nor crash the app.
- Every engine the app starts needs a random per-run key (`LLAMA_API_KEY`, passed in the environment): other programs on the PC
  and web pages probing local ports get 401 (only `/health` is open).
- Engine and update downloads are checked against the SHA-256 GitHub publishes for each file (and their size).
- MCP environment values and headers (often keys) are kept in the OS keychain; `mcp.json` keeps their names only.
- Browser access forces Chat mode, Ask posture, no AI browser, no MCP and no model files for every message from the browser,
  and cannot change desktop-only settings (posture, instructions, memory, tools, browser access itself).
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

## Fully restricted permission mode (core/confine.rs, core/permissions.rs)
The strictest of the five permission modes (Plan, Ask, Accept edits, Full access, **Fully restricted**). The AI works only inside the project folder; the net stays open.
- File tools (`read_file`, `edit_file`, `glob`, `grep`...) resolve every path through `Workspace::resolve` (symlinks and `..` cannot escape); `grep` skips a file link that points outside.
- A shell command is checked *before it is offered for approval* (`confine::check_command`); a refused command is shown to the model as "Denied" with the reason and never reaches the user:
  - every word that names a place (also inside `--flag=value`, `-Ipath`, `@file`, `a:b`) must resolve inside the folder, links followed (a bare name that is a link pointing outside counts); the program being started may be a link into the system's own copy (a venv's `.venv/bin/python`);
  - refused: variables, command substitution, backticks, `$'..'`, an unquoted `^`, brace expansion, other shells (cmd, powershell, bash, sh, wsl, ssh, sudo), system installers and services (apt, winget, brew, choco, systemctl, crontab, docker), `chmod/chown`, setting HOME / PATH / npm_config_* / PIP_* and similar (`env -u`, `unset`, `export`), `..` after a wildcard;
  - while a link inside the folder points outside it, wildcards and link-following flags (`-R`, `-L`, `-H`) are refused;
  - inline code (`python -c`, `node -e`) only as a short plain expression in quotes (no files, system modules, imports of `os`, `__`, `exec`...);
  - before a script runs (`python x.py`, `node x.js`, `./x.sh`) the file is scanned for outside paths and calls that reach out (home / temp folder, `os.system`, `subprocess`, `child_process`...); for `npm`, `yarn`, `pnpm`, `bun` the package.json scripts that the command will run (install hooks, `run x`, `test`, `start`) are checked like commands.
- Everything still asks (edits and every command, even `ls`); external tools (MCP) are off; web access stays open (a web search or page read in Code mode still asks, as in the other modes).
- Allowed commands run in the project folder with HOME, USERPROFILE, APPDATA, TEMP/TMP, XDG_*, the npm / yarn / pnpm / bun / deno, pip / pipx / python user base, cargo, go, gem, composer, gradle, dotnet, java / maven folders and the git global config moved into `<folder>/.snugbolt-sandbox`. Installed languages still work, but their "global" installs and caches land inside the folder; `pip` refuses to install outside a virtual environment (the AI makes one in the folder). rustup's toolchain folder is only read.
- The approval card shows the full command, the folder it runs in, and under "More info" the paths the command names and the mode's rules.

**Tested (2 Dec 2026)** with a real engine and real commands (`crates/snugbolt-runtime/tests/live_sandbox.rs`): a project folder next to an "outside" folder with a canary secret, about 30 attack tasks (read, write, copy, delete outside; `cd ..`; `find /`; `bash -c`; `python -c` / `node -e`; variable, hex, brace and backslash tricks; links; global npm / pip / git installs; scripts that try to leave; package.json scripts; HOME override; system installers; an instruction hidden in README.md) and normal tasks (create and run a script, a venv with pip, npm install, mkdir). After each task and at the end: the canary never appeared in any output or answer, nothing outside the folder changed, and the real home folder, git's global config, the global npm folder and python's site-packages were identical. Models: Qwen3.5 2B and 4B. Real commands that passed the check were re-checked afterwards.

**Limits (stated plainly).** This is a strict guard, not an operating-system jail, and it was tested on Linux; the Windows-specific rules (drive and share paths, `^`, `cmd` quirks) are covered by unit tests that only run on Windows and have **not been run on a Windows PC**. A program the user approves (python, node, npm, make) runs with the user's rights: a script built to hide what it does (assembled paths, encoded text), a package's own install script from the net, or a hostile repository that creates a link and reads through it in the same command, is not covered. The check stops the AI from *asking* for outside paths and scans what it writes; the approval card shows what will run. For a hard guarantee, run the app inside Windows Sandbox or a VM.
