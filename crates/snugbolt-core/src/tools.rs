//! Tool definitions and strict validation of model-produced tool calls.
//! The model decides little; Rust checks everything.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_TOOL_CALLS_PER_MESSAGE: usize = 3;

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
}

#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub name: &'static str,
    pub params: &'static [&'static str],
    pub help: &'static str,
    pub modes: &'static [Mode],
}

const TOOLS: &[ToolSpec] = &[
    ToolSpec { name: "web_search", params: &["query"], help: "find current info on the web", modes: &[Mode::Chat] },
    ToolSpec { name: "fetch_page", params: &["url"], help: "read one web page", modes: &[Mode::Chat] },
    ToolSpec { name: "calculator", params: &["expr"], help: "do math", modes: &[Mode::Chat, Mode::Code] },
    ToolSpec { name: "read_file", params: &["path"], help: "read a file", modes: &[Mode::Code] },
    ToolSpec { name: "list_dir", params: &["path"], help: "list a folder", modes: &[Mode::Code] },
    ToolSpec { name: "write_file", params: &["path", "content"], help: "write a file (user approves)", modes: &[Mode::Code] },
];

pub fn tools_for_mode(mode: Mode) -> impl Iterator<Item = &'static ToolSpec> {
    TOOLS.iter().filter(move |t| t.modes.contains(&mode))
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
    /// Arguments in declared order, all strings.
    pub args: Vec<String>,
}

/// Validate one call. `raw` looks like `{"name":"web_search","arguments":{"query":"..."}}`.
/// Extra arguments are rejected, missing or non-string ones too.
pub fn validate_call(mode: Mode, raw: &str) -> Result<ValidCall, ToolError> {
    let v: Value = serde_json::from_str(raw).map_err(|_| ToolError::NotJson)?;
    let name = v.get("name").and_then(Value::as_str).ok_or_else(|| ToolError::BadArg("name".into()))?;
    let spec = TOOLS.iter().find(|t| t.name == name).ok_or_else(|| ToolError::Unknown(name.into()))?;
    if !spec.modes.contains(&mode) {
        return Err(ToolError::WrongMode(name.into()));
    }
    let args = v.get("arguments").and_then(Value::as_object).ok_or_else(|| ToolError::BadArg("arguments".into()))?;
    if let Some(extra) = args.keys().find(|k| !spec.params.contains(&k.as_str())) {
        return Err(ToolError::BadArg(format!("unexpected '{extra}'")));
    }
    let mut out = Vec::new();
    for p in spec.params {
        let s = args.get(*p).and_then(Value::as_str).ok_or_else(|| ToolError::BadArg((*p).into()))?;
        if s.trim().is_empty() {
            return Err(ToolError::BadArg((*p).into()));
        }
        out.push(s.to_string());
    }
    if spec.name == "fetch_page" && !(out[0].starts_with("http://") || out[0].starts_with("https://")) {
        return Err(ToolError::BadArg("url must start with http(s)://".into()));
    }
    Ok(ValidCall { name: spec.name, args: out })
}

/// Enforce the per-message cap before running anything.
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
    fn accepts_good_search_call() {
        let c = validate_call(Mode::Chat, r#"{"name":"web_search","arguments":{"query":"rust stable version"}}"#).unwrap();
        assert_eq!(c.name, "web_search");
        assert_eq!(c.args, vec!["rust stable version"]);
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
    fn code_mode_allows_file_tools() {
        assert!(validate_call(Mode::Code, r#"{"name":"read_file","arguments":{"path":"src/main.rs"}}"#).is_ok());
    }

    #[test]
    fn call_budget_is_three() {
        assert!(check_call_budget(2).is_ok());
        assert_eq!(check_call_budget(3).unwrap_err(), ToolError::TooMany);
    }
}
