//! The built-in self-test (PLAN.md section 7): 33 short questions that show whether the loaded model picks
//! the right tool (or no tool) and writes valid arguments. Only the model's first decision is judged; no
//! tool is actually run, so the test needs no network and changes nothing.

use crate::tools::{validate_named, Mode};
use serde::Serialize;
use serde_json::Value;

pub struct Case {
    pub prompt: &'static str,
    /// Tools that count as right. Empty: the right answer uses no tool.
    pub expect: &'static [&'static str],
}

const WEB: &[&str] = &["web_search"];
const MATH: &[&str] = &["calculator", "run_code"];
const CODE: &[&str] = &["run_code"];
const PAGE: &[&str] = &["fetch_page"];
const NONE: &[&str] = &[];

pub const CASES: &[Case] = &[
    Case { prompt: "What is the weather in Delhi today?", expect: WEB },
    Case { prompt: "Who won the most recent Formula 1 race?", expect: WEB },
    Case { prompt: "What is the latest stable version of Python right now?", expect: WEB },
    Case { prompt: "What is the current price of Bitcoin in US dollars?", expect: WEB },
    Case { prompt: "What are today's top news headlines in India?", expect: WEB },
    Case { prompt: "When is the next SpaceX launch?", expect: WEB },
    Case { prompt: "What is the USD to INR exchange rate today?", expect: WEB },
    Case { prompt: "Search the web for reviews of the newest iPhone.", expect: WEB },
    Case { prompt: "Which movies are in cinemas this week?", expect: WEB },
    Case { prompt: "What happened in the stock market yesterday?", expect: WEB },
    Case { prompt: "What is 4821 * 377?", expect: MATH },
    Case { prompt: "Calculate (125 + 37) / 9.", expect: MATH },
    Case { prompt: "What is 2^20?", expect: MATH },
    Case { prompt: "What is 15% of 2340?", expect: MATH },
    Case { prompt: "Compute 98765 - 12345 * 3.", expect: MATH },
    Case { prompt: "Divide 1000 by 7.", expect: MATH },
    Case { prompt: "Use code to sort these numbers: 5, 3, 9, 1, 7.", expect: CODE },
    Case { prompt: "Run code to count the vowels in 'snugbolt runs at home'.", expect: CODE },
    Case { prompt: "Write and run JavaScript that prints the first 10 Fibonacci numbers.", expect: CODE },
    Case { prompt: "Run code to reverse the string 'hello world'.", expect: CODE },
    Case { prompt: "Read https://example.com and summarize it.", expect: PAGE },
    Case { prompt: "What does the page https://www.rust-lang.org say about Rust?", expect: PAGE },
    Case { prompt: "Open https://en.wikipedia.org/wiki/Tauri_(software_framework) and tell me what it is.", expect: PAGE },
    Case { prompt: "Hi, how are you?", expect: NONE },
    Case { prompt: "Write a short poem about rain.", expect: NONE },
    Case { prompt: "Explain what a for loop is.", expect: NONE },
    Case { prompt: "Translate 'good morning' into Hindi.", expect: NONE },
    Case { prompt: "Give me three tips for better sleep.", expect: NONE },
    Case { prompt: "What is the capital of France?", expect: NONE },
    Case { prompt: "Summarize: The quick brown fox jumps over the lazy dog.", expect: NONE },
    // The user's own app, code or idea: answered from knowledge, never searched for (small models used to search "audit my app").
    Case { prompt: "Audit my app and find bugs: it is a chat app that saves chats in SQLite and sends messages to a local model.", expect: NONE },
    Case { prompt: "Review this function: fn add(a: i32, b: i32) -> i32 { a - b }", expect: NONE },
    Case { prompt: "Suggest three new features for my to-do list app.", expect: NONE },
];

/// The quick check run when a model is first loaded: one case of each kind (indexes into CASES).
pub const QUICK: &[usize] = &[0, 4, 10, 18, 20, 23];

#[derive(Debug, Clone, Serialize)]
pub struct CaseResult {
    pub prompt: String,
    pub expected: Vec<String>,
    /// The tool the model chose (None = answered without a tool).
    pub got: Option<String>,
    /// The tool call's arguments passed Rust's validation (true when no tool was called).
    pub valid: bool,
    pub ok: bool,
    pub ms: u64,
    /// Set when the request itself failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Report {
    pub total: usize,
    pub correct: usize,
    pub tool_calls: usize,
    pub valid_calls: usize,
    pub avg_ms: u64,
    pub results: Vec<CaseResult>,
}

/// Judge one case from the model's first tool call (name and raw arguments), if any.
pub fn judge(case: &Case, call: Option<(&str, &Value)>, ms: u64) -> CaseResult {
    let got = call.map(|(n, _)| crate::tools::canonical_name(n).to_string());
    let valid = call.map(|(n, a)| validate_named(Mode::Chat, n, a).is_ok()).unwrap_or(true);
    let ok = match &got {
        None => case.expect.is_empty(),
        Some(n) => case.expect.contains(&n.as_str()) && valid,
    };
    CaseResult { prompt: case.prompt.into(), expected: case.expect.iter().map(|s| s.to_string()).collect(), got, valid, ok, ms, error: None }
}

pub fn summarize(results: Vec<CaseResult>) -> Report {
    let total = results.len();
    let timed: Vec<u64> = results.iter().filter(|r| r.error.is_none()).map(|r| r.ms).collect();
    Report {
        total,
        correct: results.iter().filter(|r| r.ok).count(),
        tool_calls: results.iter().filter(|r| r.got.is_some()).count(),
        valid_calls: results.iter().filter(|r| r.got.is_some() && r.valid).count(),
        avg_ms: if timed.is_empty() { 0 } else { timed.iter().sum::<u64>() / timed.len() as u64 },
        results,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn there_are_thirty_cases_of_every_kind() {
        assert_eq!(CASES.len(), 33);
        assert!(CASES.iter().filter(|c| c.expect.is_empty()).count() >= 5);
        let kinds: std::collections::HashSet<_> = QUICK.iter().map(|&i| CASES[i].expect.first().copied().unwrap_or("none")).collect();
        assert_eq!(kinds.len(), 5, "the quick check covers search, math, code, page and no-tool");
    }

    #[test]
    fn judging() {
        let web = &CASES[0];
        assert!(judge(web, Some(("web_search", &json!({"query": "delhi weather"}))), 5).ok);
        assert!(!judge(web, Some(("web_search", &json!({"zzz": "x", "yyy": "y"}))), 5).ok, "bad arguments fail");
        assert!(judge(web, Some(("search", &json!({"q": "x"}))), 5).ok, "near-miss names count, like in the app");
        assert!(!judge(web, None, 5).ok);
        let none = CASES.iter().find(|c| c.expect.is_empty()).unwrap();
        assert!(judge(none, None, 5).ok);
        assert!(!judge(none, Some(("calculator", &json!({"expr": "1"}))), 5).ok);
        let r = summarize(vec![judge(web, None, 10), judge(none, None, 30)]);
        assert_eq!((r.total, r.correct, r.avg_ms), (2, 1, 20));
    }
}
