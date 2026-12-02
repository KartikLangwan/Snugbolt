//! Tool definitions and strict validation of model-produced tool calls.
//! The model decides little; Rust checks everything.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Chat answers use at most this many tool calls in total.
pub const MAX_TOOL_CALLS_PER_MESSAGE: usize = 3;
/// Code mode may take many small steps (read, edit, run tests, fix...).
pub const MAX_STEPS_CODE: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Chat,
    Code,
}

impl Mode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Chat => "Chat",
            Mode::Code => "Code",
        }
    }
    pub fn max_steps(&self) -> usize {
        match self {
            // Room for two broken calls to be fixed; at most MAX_TOOL_CALLS_PER_MESSAGE calls actually run (see the agent loop).
            Mode::Chat => MAX_TOOL_CALLS_PER_MESSAGE + 2,
            Mode::Code => MAX_STEPS_CODE,
        }
    }
}

/// What a tool does to the outside world. Drives the permission decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Reads inside the workspace. Always allowed.
    Read,
    /// Reads the web. Allowed (no side effects on the PC).
    Net,
    /// Changes files.
    Write,
    /// Runs a command.
    Exec,
    /// Clicks or types in a web page of the AI browser (can submit forms): asked first, never in Plan mode.
    Interact,
    /// Pure computation.
    Pure,
}

#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub name: &'static str,
    pub params: &'static [&'static str],
    pub help: &'static str,
    pub kind: ToolKind,
    pub modes: &'static [Mode],
}

const BOTH: &[Mode] = &[Mode::Chat, Mode::Code];
const CODE: &[Mode] = &[Mode::Code];
const CHAT: &[Mode] = &[Mode::Chat];

pub const TOOLS: &[ToolSpec] = &[
    ToolSpec { name: "web_search", params: &["query"], help: "find current info on the web", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "fetch_page", params: &["url"], help: "read one web page", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "run_code", params: &["code"], help: "run JavaScript in a safe sandbox for math and data work; print with console.log", kind: ToolKind::Pure, modes: BOTH },
    ToolSpec { name: "calculator", params: &["expr"], help: "do math", kind: ToolKind::Pure, modes: CHAT },
    ToolSpec { name: "read_file", params: &["path"], help: "read a file", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "list_dir", params: &["path"], help: "list a folder", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "project_map", params: &[], help: "see the files and folders of the project at a glance (start here in a new project)", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "glob", params: &["pattern"], help: "find files by name, e.g. src/**/*.rs", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "grep", params: &["pattern"], help: "search text in all files", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "edit_file", params: &["path", "old", "new"], help: "replace one exact text snippet in a file", kind: ToolKind::Write, modes: CODE },
    ToolSpec { name: "write_file", params: &["path", "content"], help: "create or overwrite a file", kind: ToolKind::Write, modes: CODE },
    ToolSpec { name: "todo", params: &["items"], help: "save your task list, one task per line starting with [ ] to do, [~] doing or [x] done", kind: ToolKind::Pure, modes: CODE },
    ToolSpec { name: "browser_open", params: &["url"], help: "open a web page in the browser panel and read it; use when web_search or fetch_page are not enough", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "browser_read", params: &[], help: "read the text of the page that is open in the browser panel", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "browser_click", params: &["target"], help: "click a link or button in the browser page, named by its visible text (or x,y from the last screenshot)", kind: ToolKind::Interact, modes: BOTH },
    ToolSpec { name: "browser_type", params: &["target", "text"], help: "type into a text field of the browser page (name its label or placeholder); end the text with a newline to press Enter", kind: ToolKind::Interact, modes: BOTH },
    ToolSpec { name: "browser_screenshot", params: &[], help: "take a screenshot of the open browser page (the user sees it in the chat); open the page with browser_open first", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "browser_tab", params: &["action"], help: "browser tabs: 'list', 'new <url>', 'switch <n>' or 'close <n>'", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "browser_scroll", params: &["direction"], help: "scroll the browser page: down, up, top or bottom", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "browser_press", params: &["key"], help: "press a key in the browser page: Enter, Escape, Tab, ArrowDown, PageDown...", kind: ToolKind::Interact, modes: BOTH },
    ToolSpec { name: "helper", params: &["task"], help: "ask a small second model to look something up (read files, search) and report back in a few lines; saves your own context", kind: ToolKind::Net, modes: BOTH },
    ToolSpec { name: "run_command", params: &["command"], help: "run a shell command in the workspace", kind: ToolKind::Exec, modes: CODE },
];

/// Per-request switches from the composer menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolFlags {
    pub web: bool,
    pub interpreter: bool,
    /// The AI browser is on (Settings > Connections): only then its tools are sent to the model.
    pub browser: bool,
    /// The helper model (sub-agent) is on: only then the `helper` tool is sent.
    pub helper: bool,
    /// How many times the agent may re-prompt or retry a step that stalled, came back empty, looped or
    /// stopped half way (0 = never).
    pub recoveries: usize,
    /// The model's context window in tokens (0 = unknown): long runs shorten old tool results before they overflow it.
    pub ctx_tokens: usize,
}

impl Default for ToolFlags {
    fn default() -> Self {
        Self { web: true, interpreter: true, browser: false, helper: false, recoveries: 3, ctx_tokens: 0 }
    }
}

impl ToolFlags {
    pub fn allows(&self, tool: &str) -> bool {
        match tool {
            "web_search" | "fetch_page" => self.web,
            "run_code" => self.interpreter,
            t if t.starts_with("browser_") => self.browser,
            "helper" => self.helper,
            _ => true,
        }
    }
}

pub fn tools_for_mode(mode: Mode) -> impl Iterator<Item = &'static ToolSpec> {
    TOOLS.iter().filter(move |t| t.modes.contains(&mode))
}

/// Tools of this mode that are switched on.
pub fn tools_for(mode: Mode, flags: ToolFlags) -> impl Iterator<Item = &'static ToolSpec> {
    tools_for_mode(mode).filter(move |t| flags.allows(t.name))
}

pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

/// OpenAI-style `tools` array for llama-server's native tool calling (`--jinja`).
/// Only the active mode's tools are sent, and every parameter is a plain string.
pub fn openai_tools(mode: Mode) -> Value {
    openai_tools_for(mode, ToolFlags::default())
}

pub fn openai_tools_for(mode: Mode, flags: ToolFlags) -> Value {
    Value::Array(
        tools_for(mode, flags)
            .map(|t| {
                let props: serde_json::Map<String, Value> = t.params.iter().map(|p| ((*p).to_string(), json!({"type": "string"}))).collect();
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.help,
                    "parameters": {"type": "object", "properties": props, "required": t.params}
                }})
            })
            .collect(),
    )
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ToolError {
    #[error("unknown tool: {0}")]
    Unknown(String),
    #[error("tool {0} is not available in this mode")]
    WrongMode(String),
    #[error("missing or invalid argument: {0}")]
    BadArg(String),
    #[error("too many tool calls in one message (max {MAX_TOOL_CALLS_PER_MESSAGE})")]
    TooMany,
    #[error("not valid JSON")]
    NotJson,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidCall {
    pub name: &'static str,
    pub kind: ToolKind,
    /// Arguments in declared order, all strings.
    pub args: Vec<String>,
}

/// Router-style call: `{"name":"web_search","arguments":{"query":"..."}}`.
pub fn validate_call(mode: Mode, raw: &str) -> Result<ValidCall, ToolError> {
    let v: Value = serde_json::from_str(raw).map_err(|_| ToolError::NotJson)?;
    let name = v.get("name").and_then(Value::as_str).ok_or_else(|| ToolError::BadArg("name".into()))?;
    let args = v.get("arguments").cloned().unwrap_or(Value::Null);
    validate_named(mode, name, &args)
}

/// Small models often use a near-miss name for a tool. These are mapped to the real tool, never to
/// anything more powerful than what the name says.
pub fn canonical_name(name: &str) -> &str {
    let n = name.trim();
    let l = n.to_ascii_lowercase().replace(['-', ' ', '.'], "_");
    // A real tool name always wins over a forgiving alias (browser_open is a tool of its own).
    if let Some(t) = TOOLS.iter().find(|t| t.name == l) { return t.name; }
    let mapped = match l.as_str() {
        "search" | "websearch" | "web" | "google" | "google_search" | "internet_search" | "browser_search" | "search_web" | "duckduckgo" => "web_search",
        "fetch" | "fetch_url" | "open_url" | "browse" | "read_url" | "open_page" | "visit" | "get_page" | "read_page" => "fetch_page",
        "calc" | "calculate" | "math" | "eval_math" | "compute" => "calculator",
        "js" | "javascript" | "run_js" | "execute_code" | "code_interpreter" | "run_javascript" | "eval" => "run_code",
        "bash" | "shell" | "terminal" | "exec" | "execute" | "execute_command" | "run_shell" | "cmd" | "powershell" => "run_command",
        "cat" | "read" | "open_file" | "view_file" | "view" => "read_file",
        "ls" | "list" | "list_files" | "list_directory" | "dir" => "list_dir",
        "find_files" | "find" | "search_files" => "glob",
        "search_text" | "search_code" | "ripgrep" | "rg" => "grep",
        "edit" | "str_replace" | "replace_in_file" | "apply_edit" | "str_replace_editor" => "edit_file",
        "write" | "create_file" | "save_file" | "new_file" => "write_file",
        "todo_write" | "todowrite" | "tasks" | "plan" => "todo",
        _ => return spec(n).map(|s| s.name).unwrap_or(n),
    };
    mapped
}

/// Other names models use for a parameter.
fn aliases(param: &str) -> &'static [&'static str] {
    match param {
        "query" => &["q", "search", "search_query", "text", "keywords", "term", "question", "prompt", "input"],
        "url" => &["link", "href", "website", "page", "uri", "address", "site"],
        "expr" => &["expression", "input", "math", "formula", "equation", "calculation", "query"],
        "code" => &["script", "source", "js", "javascript", "program", "input"],
        "path" => &["file", "filepath", "file_path", "filename", "dir", "directory", "folder", "target", "name"],
        "pattern" => &["glob", "query", "search", "regex", "text", "term", "needle"],
        "old" => &["old_string", "old_str", "old_text", "search", "find", "original", "before"],
        "new" => &["new_string", "new_str", "new_text", "replace", "replacement", "after"],
        "content" => &["text", "contents", "data", "body", "file_text", "code"],
        "items" => &["tasks", "todos", "list", "todo", "plan"],
        "command" => &["cmd", "shell", "script", "bash", "line"],
        _ => &[],
    }
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        // A list of tasks or lines given as an array: one per line.
        Value::Array(a) if a.iter().all(|x| x.is_string()) => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")),
        _ => None,
    }
}

/// Native tool call from the API: a name plus an arguments object (or a JSON string of one).
/// Forgiving on purpose, so small models succeed: near-miss tool and parameter names are understood,
/// numbers are accepted as text, extra arguments are ignored, and a one-parameter tool takes a lone
/// value whatever its key. Paths, commands and URLs are still checked by the layers that use them.
pub fn validate_named(mode: Mode, name: &str, args: &Value) -> Result<ValidCall, ToolError> {
    let canonical = canonical_name(name);
    let spec = spec(canonical).ok_or_else(|| ToolError::Unknown(name.into()))?;
    if !spec.modes.contains(&mode) {
        return Err(ToolError::WrongMode(name.into()));
    }
    let parsed;
    let args = match args {
        Value::String(s) => {
            let t = s.trim();
            parsed = match serde_json::from_str::<Value>(t) {
                Ok(v) => v,
                // A bare string for a one-parameter tool: `web_search("rust")`.
                Err(_) if spec.params.len() == 1 && !t.is_empty() => json!({ spec.params[0]: t }),
                Err(_) => return Err(ToolError::NotJson),
            };
            &parsed
        }
        Value::Null if spec.name == "list_dir" => { parsed = json!({"path": "."}); &parsed }
        Value::Null if spec.params.is_empty() => { parsed = json!({}); &parsed }
        other => other,
    };
    let obj = args.as_object().ok_or_else(|| ToolError::BadArg("arguments".into()))?;
    let mut out = Vec::new();
    for p in spec.params {
        let found = obj.get(*p).and_then(value_text)
            .or_else(|| aliases(p).iter().find_map(|a| obj.get(*a).and_then(value_text)))
            .or_else(|| if spec.params.len() == 1 && obj.len() == 1 { obj.values().next().and_then(value_text) } else { None })
            .or_else(|| if spec.name == "list_dir" { Some(".".into()) } else { None });
        let s = found.ok_or_else(|| ToolError::BadArg((*p).into()))?;
        // `new` (edit_file) and `content` (write_file) may legitimately be empty.
        let may_be_empty = matches!((*p, spec.name), ("new", "edit_file") | ("content", "write_file") | ("path", "list_dir"));
        if s.trim().is_empty() && !may_be_empty {
            return Err(ToolError::BadArg((*p).into()));
        }
        out.push(s);
    }
    if spec.name == "fetch_page" || spec.name == "browser_open" {
        let u = out[0].trim().to_string();
        // "example.com/page" is understood as https://example.com/page
        out[0] = if u.starts_with("http://") || u.starts_with("https://") { u } else if !u.contains("://") && u.contains('.') && !u.contains(' ') { format!("https://{u}") } else { return Err(ToolError::BadArg("url must start with http(s)://".into())) };
    }
    Ok(ValidCall { name: spec.name, kind: spec.kind, args: out })
}

/// Tool calls written as text instead of the API's tool-call field (common with small models or chat
/// templates without native tool support): `<tool_call>{json}</tool_call>`, `[TOOL_CALLS] [...]`, or a reply
/// that is only a JSON object like `{"name": "...", "arguments": {...}}` (optionally in a ```json block).
/// Returns the calls (name, arguments) and the text without them.
pub fn parse_text_tool_calls(content: &str) -> (Vec<(String, Value)>, String) {
    let mut calls = Vec::new();
    let mut rest = content.to_string();
    // <tool_call> ... </tool_call>  (Qwen, Hermes and many fine-tunes)
    while let Some(i) = rest.find("<tool_call>") {
        let after = &rest[i + 11..];
        let end = after.find("</tool_call>").unwrap_or(after.len());
        if let Some(c) = call_from_json(after[..end].trim()) { calls.extend(c); }
        let cut_end = (i + 11 + end + if after[end..].starts_with("</tool_call>") { 12 } else { 0 }).min(rest.len());
        rest.replace_range(i..cut_end, "");
    }
    // [TOOL_CALLS][...]  (Mistral)
    if let Some(i) = rest.find("[TOOL_CALLS]") {
        if let Some(c) = call_from_json(rest[i + 12..].trim()) { calls.extend(c); rest.truncate(i); }
    }
    if calls.is_empty() {
        // The whole reply is one JSON call, maybe fenced.
        let t = rest.trim();
        let inner = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).and_then(|x| x.trim_end().strip_suffix("```")).unwrap_or(t).trim();
        if inner.starts_with('{') || inner.starts_with('[') {
            if let Some(c) = call_from_json(inner) { calls.extend(c); rest.clear(); }
        }
    }
    (calls, rest.trim().to_string())
}

fn call_from_json(text: &str) -> Option<Vec<(String, Value)>> {
    let v: Value = serde_json::from_str(text).ok().or_else(|| {
        // Trailing chatter after the JSON: take the first balanced object or array.
        let end = balanced_end(text)?;
        serde_json::from_str(&text[..end]).ok()
    })?;
    let one = |o: &Value| -> Option<(String, Value)> {
        let f = o.get("function").filter(|f| f.is_object()).unwrap_or(o);
        let name = f.get("name").or_else(|| o.get("tool")).or_else(|| o.get("tool_name")).and_then(Value::as_str)?.to_string();
        let args = f.get("arguments").or_else(|| f.get("parameters")).or_else(|| f.get("args")).or_else(|| f.get("input")).cloned().unwrap_or(Value::Object(Default::default()));
        Some((name, args))
    };
    match &v {
        Value::Array(a) => { let c: Vec<_> = a.iter().filter_map(one).collect(); (!c.is_empty()).then_some(c) }
        Value::Object(_) => one(&v).map(|c| vec![c]),
        _ => None,
    }
}

fn balanced_end(s: &str) -> Option<usize> {
    let (open, close) = match s.chars().next()? { '{' => ('{', '}'), '[' => ('[', ']'), _ => return None };
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, c) in s.char_indices() {
        if in_str { if esc { esc = false } else if c == '\\' { esc = true } else if c == '"' { in_str = false } continue; }
        if c == '"' { in_str = true } else if c == open { depth += 1 } else if c == close { depth -= 1; if depth == 0 { return Some(i + 1); } }
    }
    None
}

/// Tool-call markup written as text is hidden from what the user sees and from stored history.
pub fn strip_tool_markup(text: &str) -> String {
    let (calls, rest) = parse_text_tool_calls(text);
    if calls.is_empty() && !text.contains("<tool_call>") { text.to_string() } else { rest }
}

/// Check tool arguments against the common subset of JSON Schema that MCP servers use: the arguments must
/// be an object, required keys must be present, and each known property must have the declared simple type.
pub fn validate_schema_args(schema: &Value, args: &Value) -> Result<(), String> {
    let obj = match args {
        Value::Object(m) => m,
        Value::Null => return if schema.get("required").and_then(Value::as_array).map(|r| r.is_empty()).unwrap_or(true) { Ok(()) } else { Err("arguments must be a JSON object".into()) },
        _ => return Err("arguments must be a JSON object".into()),
    };
    if let Some(req) = schema.get("required").and_then(Value::as_array) {
        for r in req.iter().filter_map(Value::as_str) {
            if !obj.contains_key(r) {
                return Err(format!("missing required argument \"{r}\""));
            }
        }
    }
    if let Some(props) = schema.get("properties").and_then(Value::as_object) {
        for (k, v) in obj {
            let Some(want) = props.get(k).and_then(|p| p.get("type")).and_then(Value::as_str) else { continue };
            let ok = match want {
                "string" => v.is_string(),
                "integer" => v.is_i64() || v.is_u64(),
                "number" => v.is_number(),
                "boolean" => v.is_boolean(),
                "array" => v.is_array(),
                "object" => v.is_object(),
                _ => true,
            };
            if !ok {
                return Err(format!("argument \"{k}\" must be of type {want}"));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoState { Todo, Doing, Done }

pub const MAX_TODOS: usize = 12;

/// Parse the model's task list: one task per line, `[ ]`, `[~]` or `[x]` first (a leading `-` is fine).
/// Lines without a marker count as to-do. Empty lines are skipped; long lines are cut.
pub fn parse_todo(text: &str) -> Vec<(TodoState, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*']).trim();
            if l.is_empty() { return None; }
            let (state, rest) = if let Some(r) = l.strip_prefix("[x]").or_else(|| l.strip_prefix("[X]")) { (TodoState::Done, r) }
                else if let Some(r) = l.strip_prefix("[~]") { (TodoState::Doing, r) }
                else if let Some(r) = l.strip_prefix("[ ]") { (TodoState::Todo, r) }
                else { (TodoState::Todo, l) };
            let t: String = rest.trim().chars().take(120).collect();
            if t.is_empty() { None } else { Some((state, t)) }
        })
        .take(MAX_TODOS)
        .collect()
}

pub fn check_call_budget(already_made: usize) -> Result<(), ToolError> {
    if already_made >= MAX_TOOL_CALLS_PER_MESSAGE {
        Err(ToolError::TooMany)
    } else {
        Ok(())
    }
}

/// Does this message call for the AI browser? Plain questions go to web_search and fetch_page; the browser (slower, and able to
/// click and type on sites) is offered only when the user asks for it or the task needs a real page: a screenshot, clicking,
/// logging in, filling a form, tabs. English, Hinglish and Hindi.
pub fn wants_browser(text: &str) -> bool {
    let t = text.to_lowercase();
    const PHRASES: &[&str] = &["screen shot", "log in", "sign in", "sign up", "fill in", "fill out", "fill the", "type into", "go to the site", "go to the website"];
    if PHRASES.iter().any(|p| t.contains(p)) { return true; }
    // Whole words only ("tab" must not match "tablet"); word stems for Hinglish and Hindi ("khol", "kholo", "kholke", "खोलो").
    const WORDS: &[&str] = &["browser", "browsers", "screenshot", "ss", "screenshots", "screengrab", "click", "clicks", "login", "signin", "signup", "form", "forms", "tab", "tabs", "scroll", "navigate", "dabao"];
    const STEMS: &[&str] = &["khol", "ब्राउज़र", "ब्राउजर", "स्क्रीनशॉट", "खोल", "क्लिक", "लॉगिन"];
    t.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\u{0900}'..='\u{097F}')).any(|w| WORDS.contains(&w) || STEMS.iter().any(|s| w.starts_with(s)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_browser_is_offered_only_when_the_message_needs_it() {
        for t in ["browser kholo aur example.com ka screenshot lo", "google.com ka ss lo", "Take a screenshot of kartiklangwan.runs-on.dev", "Log in to my account and check the order",
                  "click the Pricing button", "fill the form on that page", "open a new tab", "ब्राउज़र खोलो", "site khol ke dekh"] {
            assert!(wants_browser(t), "{t}");
        }
        for t in ["What is the weather in Delhi today?", "Audit my app and find bugs", "Read https://example.com and summarize it", "latest Python version",
                  "Write a poem about rain", "who is the prime minister of India", "what is a tablet computer"] {
            assert!(!wants_browser(t), "{t}");
        }
    }

    use super::*;

    #[test]
    fn todo_lists_parse_states_and_limits() {
        let t = parse_todo("- [x] read the parser\n[~] fix empty tokens\n[ ] run tests\nwrite notes\n\n[ ]\n");
        assert_eq!(t.len(), 4);
        assert_eq!((t[0].0, t[0].1.as_str()), (TodoState::Done, "read the parser"));
        assert_eq!(t[1].0, TodoState::Doing);
        assert_eq!((t[3].0, t[3].1.as_str()), (TodoState::Todo, "write notes"));
        assert_eq!(parse_todo(&"[ ] x\n".repeat(30)).len(), MAX_TODOS);
        assert_eq!(parse_todo(&format!("[ ] {}", "y".repeat(500)))[0].1.len(), 120);
        assert!(parse_todo("").is_empty());
    }

    #[test]
    fn todo_is_a_code_mode_tool_only() {
        assert!(tools_for_mode(Mode::Code).any(|t| t.name == "todo"));
        assert!(!tools_for_mode(Mode::Chat).any(|t| t.name == "todo"));
    }

    #[test]
    fn accepts_good_search_call() {
        let c = validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{"query":"rust stable version"}}"#).unwrap();
        assert_eq!(c.name, "web_search");
        assert_eq!(c.args, vec!["rust stable version"]);
        assert_eq!(c.kind, ToolKind::Net);
    }

    #[test]
    fn rejects_bad_calls() {
        assert_eq!(validate_call(Mode::Chat, "nope").unwrap_err(), ToolError::NotJson);
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"rm_rf","arguments":{}}"#), Err(ToolError::Unknown(_))));
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"write_file","arguments":{"path":"a","content":"b"}}"#), Err(ToolError::WrongMode(_))));
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{}}"#), Err(ToolError::BadArg(_))));
        assert!(validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{"query":"x","extra":"y"}}"#).is_ok(), "extra arguments are ignored");
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{"query":"  "}}"#), Err(ToolError::BadArg(_))));
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"fetch_page","arguments":{"url":"file:///etc/passwd"}}"#), Err(ToolError::BadArg(_))));
    }

    #[test]
    fn small_model_mistakes_are_understood() {
        let c = validate_named(Mode::Chat, "search", &json!({"q": "delhi weather"})).unwrap();
        assert_eq!((c.name, c.args[0].as_str()), ("web_search", "delhi weather"));
        assert_eq!(validate_named(Mode::Chat, "calculator", &json!({"expression": 12})).unwrap().args[0], "12");
        assert_eq!(validate_named(Mode::Chat, "web_search", &Value::String("rust news".into())).unwrap().args[0], "rust news");
        assert_eq!(validate_named(Mode::Chat, "fetch_page", &json!({"link": "example.com/a"})).unwrap().args[0], "https://example.com/a");
        assert_eq!(validate_named(Mode::Code, "cat", &json!({"file_path": "src/a.rs"})).unwrap().name, "read_file");
        assert_eq!(validate_named(Mode::Code, "list_dir", &json!({})).unwrap().args[0], ".");
        let e = validate_named(Mode::Code, "str_replace", &json!({"path": "a", "old_string": "x", "new_string": "y"})).unwrap();
        assert_eq!((e.name, e.args.clone()), ("edit_file", vec!["a".to_string(), "x".into(), "y".into()]));
        assert_eq!(validate_named(Mode::Code, "todo", &json!({"items": ["[ ] a", "[x] b"]})).unwrap().args[0], "[ ] a\n[x] b");
        assert_eq!(validate_named(Mode::Code, "web_search", &json!({"anything": "one value"})).unwrap().args[0], "one value");
        // still strict where it matters
        assert!(validate_named(Mode::Chat, "bash", &json!({"cmd": "ls"})).is_err(), "no shell in chat mode, whatever the name");
        assert!(validate_named(Mode::Chat, "fetch_page", &json!({"url": "file:///etc/passwd"})).is_err());
        assert!(validate_named(Mode::Chat, "nope", &json!({})).is_err());
    }

    #[test]
    fn tool_calls_written_as_text_are_found() {
        let (c, rest) = parse_text_tool_calls("Let me check.\n<tool_call>\n{\"name\": \"web_search\", \"arguments\": {\"query\": \"x\"}}\n</tool_call>");
        assert_eq!(c.len(), 1); assert_eq!(c[0].0, "web_search"); assert_eq!(rest, "Let me check.");
        let (c, _) = parse_text_tool_calls("[TOOL_CALLS][{\"name\": \"calculator\", \"arguments\": {\"expr\": \"2+2\"}}]");
        assert_eq!(c[0].0, "calculator");
        let (c, rest) = parse_text_tool_calls("```json\n{\"name\": \"run_code\", \"parameters\": {\"code\": \"1\"}}\n```");
        assert_eq!((c[0].0.as_str(), rest.as_str()), ("run_code", ""));
        let (c, _) = parse_text_tool_calls("{\"function\": {\"name\": \"web_search\", \"arguments\": \"{\\\"query\\\": \\\"a\\\"}\"}} thanks");
        assert_eq!(c[0].0, "web_search");
        // ordinary answers are left alone
        let (c, rest) = parse_text_tool_calls("Here is JSON you asked for: {\"name\": \"Bob\"}");
        assert!(c.is_empty()); assert!(rest.contains("Bob"));
        assert_eq!(strip_tool_markup("Hi <tool_call>{\"name\":\"x\",\"arguments\":{}}</tool_call>"), "Hi");
        assert_eq!(strip_tool_markup("plain"), "plain");
    }

    #[test]
    fn code_mode_allows_file_tools_and_empty_replacement() {
        assert!(validate_call(Mode::Code, r#"{"name":"read_file","arguments":{"path":"src/main.rs"}}"#).is_ok());
        let c = validate_named(Mode::Code, "edit_file", &json!({"path":"a.txt","old":"x","new":""})).unwrap();
        assert_eq!(c.kind, ToolKind::Write);
        assert!(validate_named(Mode::Code, "edit_file", &json!({"path":"a.txt","old":"","new":"y"})).is_err(), "old must not be empty");
    }

    #[test]
    fn native_args_may_be_a_json_string() {
        let c = validate_named(Mode::Code, "run_command", &Value::String(r#"{"command":"cargo test"}"#.into())).unwrap();
        assert_eq!(c.args, vec!["cargo test"]);
        assert_eq!(c.kind, ToolKind::Exec);
    }

    #[test]
    fn call_budget_is_three() {
        assert!(check_call_budget(2).is_ok());
        assert_eq!(check_call_budget(3).unwrap_err(), ToolError::TooMany);
    }

    #[test]
    fn switched_off_tools_are_not_offered() {
        let off = ToolFlags { web: false, interpreter: false, ..ToolFlags::default() };
        let s = openai_tools_for(Mode::Chat, off).to_string();
        assert!(!s.contains("web_search") && !s.contains("fetch_page") && !s.contains("run_code") && s.contains("calculator"));
        let on = openai_tools_for(Mode::Chat, ToolFlags::default()).to_string();
        assert!(on.contains("web_search") && on.contains("run_code"));
        assert!(validate_named(Mode::Chat, "run_code", &json!({"code": "1+1"})).is_ok());
        assert!(!ToolFlags { web: true, interpreter: false, ..ToolFlags::default() }.allows("run_code"));
    }

    #[test]
    fn openai_schema_only_has_active_mode_tools() {
        let chat = openai_tools(Mode::Chat).to_string();
        assert!(chat.contains("web_search") && !chat.contains("edit_file"));
        let code = openai_tools(Mode::Code).to_string();
        assert!(code.contains("edit_file") && code.contains("run_command") && !code.contains("calculator"));
    }

    #[test]
    fn browser_tools_exist_only_when_the_ai_browser_is_on() {
        let off = openai_tools_for(Mode::Chat, ToolFlags::default()).to_string();
        assert!(!off.contains("browser_"), "no browser tools while it is off");
        let on = openai_tools_for(Mode::Chat, ToolFlags { browser: true, ..ToolFlags::default() }).to_string();
        for t in ["browser_open", "browser_read", "browser_click", "browser_type", "browser_screenshot", "browser_tab", "browser_scroll", "browser_press"] { assert!(on.contains(t), "{t}"); }
        assert!(validate_named(Mode::Chat, "browser_read", &Value::Null).is_ok(), "a tool without parameters takes no arguments");
        assert!(validate_named(Mode::Chat, "browser_read", &json!({})).is_ok());
        let c = validate_named(Mode::Code, "browser_open", &json!({"url": "example.com/a"})).unwrap();
        assert_eq!(c.args[0], "https://example.com/a");
        assert!(validate_named(Mode::Chat, "browser_open", &json!({"url": "file:///etc/passwd"})).is_err());
        assert!(validate_named(Mode::Chat, "browser_click", &json!({})).is_err(), "click needs a target");
        assert_eq!(validate_named(Mode::Chat, "browser_click", &json!({"target": "Sign in"})).unwrap().kind, ToolKind::Interact);
    }
}
