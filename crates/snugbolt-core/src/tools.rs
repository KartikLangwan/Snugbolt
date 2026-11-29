//! Tool definitions and strict validation of model-produced tool calls.
//! The model decides little; Rust checks everything.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Chat answers use at most this many tool calls in total.
pub const MAX_TOOL_CALLS_PER_MESSAGE: usize = 3;
/// Code mode may take many small steps (read, edit, run tests, fix...).
pub const MAX_STEPS_CODE: usize = 20;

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
            Mode::Chat => MAX_TOOL_CALLS_PER_MESSAGE,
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
    ToolSpec { name: "glob", params: &["pattern"], help: "find files by name, e.g. src/**/*.rs", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "grep", params: &["pattern"], help: "search text in all files", kind: ToolKind::Read, modes: CODE },
    ToolSpec { name: "edit_file", params: &["path", "old", "new"], help: "replace one exact text snippet in a file", kind: ToolKind::Write, modes: CODE },
    ToolSpec { name: "write_file", params: &["path", "content"], help: "create or overwrite a file", kind: ToolKind::Write, modes: CODE },
    ToolSpec { name: "todo", params: &["items"], help: "save your task list, one task per line starting with [ ] to do, [~] doing or [x] done", kind: ToolKind::Pure, modes: CODE },
    ToolSpec { name: "run_command", params: &["command"], help: "run a shell command in the workspace", kind: ToolKind::Exec, modes: CODE },
];

/// Per-request switches from the composer menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolFlags {
    pub web: bool,
    pub interpreter: bool,
}

impl Default for ToolFlags {
    fn default() -> Self {
        Self { web: true, interpreter: true }
    }
}

impl ToolFlags {
    pub fn allows(&self, tool: &str) -> bool {
        match tool {
            "web_search" | "fetch_page" => self.web,
            "run_code" => self.interpreter,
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

/// Native tool call from the API: a name plus an arguments object (or a JSON string of one).
pub fn validate_named(mode: Mode, name: &str, args: &Value) -> Result<ValidCall, ToolError> {
    let spec = spec(name).ok_or_else(|| ToolError::Unknown(name.into()))?;
    if !spec.modes.contains(&mode) {
        return Err(ToolError::WrongMode(name.into()));
    }
    let parsed;
    let args = match args {
        Value::String(s) => {
            parsed = serde_json::from_str::<Value>(s).map_err(|_| ToolError::NotJson)?;
            &parsed
        }
        other => other,
    };
    let obj = args.as_object().ok_or_else(|| ToolError::BadArg("arguments".into()))?;
    if let Some(extra) = obj.keys().find(|k| !spec.params.contains(&k.as_str())) {
        return Err(ToolError::BadArg(format!("unexpected '{extra}'")));
    }
    let mut out = Vec::new();
    for p in spec.params {
        let s = obj.get(*p).and_then(Value::as_str).ok_or_else(|| ToolError::BadArg((*p).into()))?;
        // `new` (edit_file) and `content` (write_file) may legitimately be empty.
        let may_be_empty = matches!((*p, spec.name), ("new", "edit_file") | ("content", "write_file"));
        if s.trim().is_empty() && !may_be_empty {
            return Err(ToolError::BadArg((*p).into()));
        }
        out.push(s.to_string());
    }
    if spec.name == "fetch_page" && !(out[0].starts_with("http://") || out[0].starts_with("https://")) {
        return Err(ToolError::BadArg("url must start with http(s)://".into()));
    }
    Ok(ValidCall { name: spec.name, kind: spec.kind, args: out })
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

#[cfg(test)]
mod tests {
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
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{"query":"x","extra":"y"}}"#), Err(ToolError::BadArg(_))));
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{"query":"  "}}"#), Err(ToolError::BadArg(_))));
        assert!(matches!(validate_call(Mode::Chat, r#"{"name":"fetch_page","arguments":{"url":"file:///etc/passwd"}}"#), Err(ToolError::BadArg(_))));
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
        let off = ToolFlags { web: false, interpreter: false };
        let s = openai_tools_for(Mode::Chat, off).to_string();
        assert!(!s.contains("web_search") && !s.contains("fetch_page") && !s.contains("run_code") && s.contains("calculator"));
        let on = openai_tools_for(Mode::Chat, ToolFlags::default()).to_string();
        assert!(on.contains("web_search") && on.contains("run_code"));
        assert!(validate_named(Mode::Chat, "run_code", &json!({"code": "1+1"})).is_ok());
        assert!(!ToolFlags { web: true, interpreter: false }.allows("run_code"));
    }

    #[test]
    fn openai_schema_only_has_active_mode_tools() {
        let chat = openai_tools(Mode::Chat).to_string();
        assert!(chat.contains("web_search") && !chat.contains("edit_file"));
        let code = openai_tools(Mode::Code).to_string();
        assert!(code.contains("edit_file") && code.contains("run_command") && !code.contains("calculator"));
    }
}
