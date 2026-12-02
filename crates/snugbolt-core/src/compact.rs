//! Compaction: when a conversation nears the end of the model's context window, the older part is replaced by a short,
//! structured summary written by a model (the main one, or a small one loaded just for this). The summary is stored with
//! the chat (role "summary", JSON `{"upto": <last message id it covers>, "text": ...}`), so later messages build on it
//! instead of silently losing the start of the conversation, which is what made small models forget the goal and loop.

use crate::agent::ChatMsg;
use serde::{Deserialize, Serialize};

/// Compact when the history would fill this share of the room left for it (whatever the window size, 4k included).
pub const COMPACT_AT: f32 = 0.9;
/// The newest messages that are always kept word for word (the summary covers what came before them).
pub const KEEP_RECENT: usize = 4;

/// The instruction for the model that writes the summary (system message). Small, so even a 0.5B model follows it.
pub const SUMMARY_SYSTEM: &str = "You are the memory of a chat app. Another AI will continue this conversation knowing only what you write, \
so keep everything it needs: the user's goal, every request, names, numbers, file paths, commands and decisions, what is done and \
what is still open. Never invent anything. Never repeat a line. Write in the language of the conversation.";

/// Put after the conversation: small models follow an instruction that comes last much better than a template.
pub const SUMMARY_ASK: &str = "Write the summary of the conversation above now, at most 200 words. Use these headings, each followed by short bullet \
points taken from the conversation: Goal, Done so far, Facts (names, numbers, file paths and commands copied exactly), Open tasks, Last request.";

/// A stored summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Summary { pub upto: i64, pub text: String }

impl Summary {
    pub fn parse(content: &str) -> Option<Summary> { serde_json::from_str(content).ok().filter(|s: &Summary| !s.text.trim().is_empty()) }
    pub fn to_json(&self) -> String { serde_json::to_string(self).unwrap_or_default() }
}

/// The summary as the first message the model sees: clearly marked, with a nudge not to redo finished steps.
pub fn summary_message(text: &str) -> ChatMsg {
    ChatMsg::new("user", &format!("[Summary of the earlier part of this conversation]\n{}\n[End of summary. Continue from here; do not repeat steps that are already done.]", text.trim()))
}

/// Rough tokens (about 4 characters each), as everywhere in the app.
pub fn tokens(msgs: &[ChatMsg]) -> usize { msgs.iter().map(|m| m.content.chars().count().div_ceil(4) + 4).sum() }

/// Should the history be compacted? `room` is the window minus the system prompt and the reserve for the answer.
pub fn needed(history_tokens: usize, room: usize) -> bool { room > 0 && history_tokens as f32 > room as f32 * COMPACT_AT }

/// The conversation as plain text for the summary model: every message cut to `per_msg` characters, the whole to `max`
/// (the newest part wins), with an earlier summary first so nothing it held is lost.
pub fn transcript(earlier: Option<&str>, msgs: &[ChatMsg], per_msg: usize, max: usize) -> String {
    let mut parts: Vec<String> = msgs.iter().filter(|m| !m.content.trim().is_empty()).map(|m| {
        let who = match m.role.as_str() { "user" => "User", "assistant" => "Assistant", "tool" => "Tool result", r => r };
        // The user's own words go in whole (up to 4000 characters each): they hold the goal and the requests.
        let limit = if m.role == "user" { per_msg.max(4000) } else { per_msg };
        let body: String = m.content.trim().chars().take(limit).collect();
        format!("{who}: {body}{}", if m.content.trim().chars().count() > limit { " ..." } else { "" })
    }).collect();
    // Keep the newest messages when the whole is too long.
    let mut total: usize = parts.iter().map(|p| p.len() + 1).sum();
    while total > max && parts.len() > 1 { total -= parts.remove(0).len() + 1; }
    let mut out = String::new();
    if let Some(e) = earlier.filter(|e| !e.trim().is_empty()) { out.push_str("Earlier summary:\n"); out.push_str(e.trim()); out.push_str("\n\n"); }
    out.push_str("Conversation:\n");
    out.push_str(&parts.join("\n"));
    out
}

/// A summary that is unusable (empty, only the headings, the instructions echoed back, or the model repeating itself)
/// is not stored.
pub fn usable(text: &str) -> bool {
    let t = text.trim();
    if t.chars().count() < 40 { return false; }
    let low = t.to_lowercase();
    if low.contains("do not invent") || low.contains("copied exactly") || low.contains("copy names") { return false; }
    // Lines with real content, not just a heading like "Goal:" or "**Open tasks:**".
    let content = t.lines().map(|l| l.trim().trim_start_matches(['-', '*', '#', ' ']).trim_end_matches(['*', ' '])).filter(|l| {
        let w = l.split_whitespace().count();
        !(l.ends_with(':') && w <= 5) && w >= 2
    }).count();
    if content < 2 { return false; }
    let lines: Vec<&str> = t.lines().map(str::trim).filter(|l| l.len() > 8).collect();
    let mut uniq = lines.clone(); uniq.sort(); uniq.dedup();
    lines.len() < 4 || uniq.len() * 2 >= lines.len()
}

/// Clean a model's summary before it is stored: repeated lines (small models loop) are dropped, the length is capped.
pub fn tidy(text: &str) -> String {
    // Hidden thinking that leaked into the reply is not part of the summary.
    let mut text = text.to_string();
    while let (Some(a), Some(b)) = (text.find("<think>"), text.find("</think>")) { if b > a { text.replace_range(a..b + 8, ""); } else { break; } }
    let text = text.as_str();
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<&str> = Vec::new();
    for l in text.lines() {
        let key = l.trim().trim_start_matches(['-', '*', ' ']).to_lowercase();
        if key.len() > 3 && seen.contains(&key) { continue; }
        if key.len() > 3 { seen.push(key); }
        out.push(l);
    }
    let t: String = out.join("\n").trim().chars().take(1800).collect();
    t
}

/// A summary built from the messages themselves, without a model: used when the model's summary is unusable, so
/// compaction never loses the goal. Goal = the first request, facts = file names, numbers and commands found in the text.
pub fn extractive(earlier: Option<&str>, msgs: &[ChatMsg]) -> String {
    let cut = |s: &str, n: usize| { let t: String = s.trim().replace('\n', " ").chars().take(n).collect(); if s.trim().chars().count() > n { format!("{t} ...") } else { t } };
    let users: Vec<&ChatMsg> = msgs.iter().filter(|m| m.role == "user").collect();
    let mut out = String::new();
    if let Some(e) = earlier.filter(|e| !e.trim().is_empty()) { out.push_str("Earlier summary:\n"); out.push_str(e.trim()); out.push('\n'); }
    if let Some(first) = users.first() { out.push_str(&format!("Goal:\n- {}\n", cut(&first.content, 300))); }
    let done: Vec<String> = msgs.iter().filter(|m| m.role == "assistant" && !m.content.trim().is_empty()).rev().take(4).map(|m| format!("- {}", cut(m.content.split(['.', '\n']).next().unwrap_or(""), 140))).collect();
    if !done.is_empty() { out.push_str("Done so far (latest steps):\n"); for d in done.iter().rev() { out.push_str(d); out.push('\n'); } }
    let mut facts: Vec<String> = Vec::new();
    for m in msgs {
        for w in m.content.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '"' | '`')) {
            let w = w.trim_end_matches(['.', ':', '!', '?']);
            let is_path = w.contains('/') && w.contains('.') && w.len() < 120 && !w.starts_with("http");
            let is_file = w.contains('.') && w.rsplit('.').next().map(|e| matches!(e, "rs" | "ts" | "tsx" | "js" | "py" | "html" | "css" | "json" | "md" | "txt" | "toml")).unwrap_or(false);
            let is_num = w.chars().any(|c| c.is_ascii_digit()) && w.len() <= 12 && w.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '%' | '-' | '/' | ':'));
            if (is_path || is_file || is_num) && !facts.iter().any(|f| f == w) && facts.len() < 20 { facts.push(w.to_string()); }
        }
    }
    if !facts.is_empty() { out.push_str(&format!("Facts (names, numbers, files):\n- {}\n", facts.join(", "))); }
    if let Some(last) = users.last() { out.push_str(&format!("Last request:\n- {}\n", cut(&last.content, 300))); }
    out.trim().to_string()
}

/// Inside a long run (Code tasks, long tool use): when the messages near the window, older tool results are shortened
/// first (they are the biggest and least needed later). Returns how many were shortened.
pub fn shrink_tool_results(msgs: &mut [ChatMsg], limit_tokens: usize) -> usize {
    if limit_tokens == 0 || tokens(msgs) <= limit_tokens { return 0; }
    let idx: Vec<usize> = msgs.iter().enumerate().filter(|(_, m)| m.role == "tool" && m.content.chars().count() > 400).map(|(i, _)| i).collect();
    let mut n = 0;
    // The three newest results stay whole: the model is working with them right now.
    for &i in idx.iter().rev().skip(3).rev() {
        let short: String = msgs[i].content.chars().take(300).collect();
        msgs[i].content = format!("{short} ...[shortened to save room]");
        n += 1;
        if tokens(msgs) <= limit_tokens { break; }
    }
    n
}

/// Earlier than `shrink_tool_results`, like Claude's context editing: once the messages use more than half of the window, big
/// results the model has already used (page text, long command output) are cut to a few lines, except the two newest. The model
/// can run the tool again if it needs the detail. Returns how many were cut.
pub fn clear_stale_results(msgs: &mut [ChatMsg], window_tokens: usize) -> usize {
    if window_tokens == 0 || tokens(msgs) <= window_tokens / 2 { return 0; }
    let idx: Vec<usize> = msgs.iter().enumerate().filter(|(_, m)| m.role == "tool" && m.content.chars().count() > 1500).map(|(i, _)| i).collect();
    let mut n = 0;
    for &i in idx.iter().rev().skip(2).rev() {
        let short: String = msgs[i].content.chars().take(500).collect();
        msgs[i].content = format!("{short}\n...[older result cut to save room: run the tool again if you need the rest]");
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(role: &str, t: &str) -> ChatMsg { ChatMsg::new(role, t) }

    #[test]
    fn old_big_results_are_cut_once_half_the_window_is_used_and_the_newest_two_stay_whole() {
        let mut msgs = vec![m("system", "s"), m("user", "find it")];
        for i in 0..5 { msgs.push(m("tool", &format!("page {i} {}", "word ".repeat(600)))); }
        assert_eq!(clear_stale_results(&mut msgs, 100_000), 0, "plenty of room: nothing is touched");
        let before = tokens(&msgs);
        assert_eq!(clear_stale_results(&mut msgs, before * 2 - 10), 3, "over half: the three oldest big ones are cut");
        assert!(msgs[2].content.contains("older result cut") && msgs[2].content.starts_with("page 0"));
        assert!(!msgs[5].content.contains("cut to save") && !msgs[6].content.contains("cut to save"), "the newest two stay whole");
        assert!(tokens(&msgs) < before * 6 / 10, "{} -> {}", before, tokens(&msgs));
        assert_eq!(clear_stale_results(&mut msgs, before * 2 - 10), 0, "small results are left alone");
    }

    #[test]
    fn compaction_starts_near_the_end_of_any_window() {
        assert!(!needed(1000, 3000));
        assert!(needed(2800, 3000), "a 4k window compacts too, at 90 percent of its room");
        assert!(needed(29_000, 30_000));
        assert!(!needed(10, 0));
    }

    #[test]
    fn the_transcript_keeps_the_newest_part_and_the_earlier_summary() {
        let msgs: Vec<ChatMsg> = (0..50).map(|i| m(if i % 2 == 0 { "user" } else { "assistant" }, &format!("message number {i} {}", "x".repeat(200)))).collect();
        let t = transcript(Some("Goal: build a kettle site"), &msgs, 100, 2000);
        assert!(t.starts_with("Earlier summary:\nGoal: build a kettle site"));
        assert!(t.contains("message number 49") && !t.contains("message number 0 "), "newest kept, oldest dropped");
        assert!(t.len() < 2300);
    }

    #[test]
    fn repeated_lines_are_dropped_before_a_summary_is_stored() {
        let t = tidy("<think>\nlet me see\n</think>\nGoal: kettle site\n- Command: build\n- Command: build\n- Command: build\nOpen tasks:\n- test");
        assert_eq!(t, "Goal: kettle site\n- Command: build\nOpen tasks:\n- test");
    }

    #[test]
    fn a_summary_built_without_a_model_keeps_the_goal_files_and_numbers() {
        let msgs = vec![m("user", "Build the prices page: the Orion kettle costs 47 euros."), m("assistant", "I edited src/pages/prices.html. It now shows the price."), m("user", "Now add a contact form to contact.html")];
        let x = extractive(Some("Goal: kettle shop"), &msgs);
        assert!(x.contains("Goal:\n- Build the prices page") && x.contains("src/pages/prices.html") && x.contains("47") && x.contains("Last request:\n- Now add a contact form"));
        assert!(usable(&x));
    }

    #[test]
    fn repeated_or_empty_summaries_are_not_stored() {
        assert!(!usable("**Goal:**\nDone so far:\nFacts and decisions (copy names, numbers, file paths and commands exactly):\nOpen tasks:\nLast request:\nDo not invent anything, do not repeat yourself, no greetings."), "the template echoed back is not a summary");
        assert!(!usable("Goal:\nDone so far:\nOpen tasks:\nLast request:\nFacts:\n"), "headings alone are not a summary");
        assert!(!usable("ok"));
        assert!(!usable(&"Goal: do the thing again and again\n".repeat(10)));
        assert!(usable("Goal:\n- fix the parser\nDone so far:\n- read src/parser.rs\nOpen tasks:\n- run cargo test\nLast request:\n- fix empty tokens"));
    }

    #[test]
    fn a_summary_round_trips_and_is_shown_marked() {
        let s = Summary { upto: 42, text: "Goal: x".into() };
        assert_eq!(Summary::parse(&s.to_json()), Some(s));
        assert!(Summary::parse("{\"upto\":1,\"text\":\"  \"}").is_none());
        assert!(summary_message("Goal: x").content.contains("do not repeat steps"));
    }

    #[test]
    fn old_tool_results_are_shortened_first_and_the_newest_stay() {
        let mut msgs = vec![m("user", "task")];
        for i in 0..8 { msgs.push(m("tool", &format!("result {i} {}", "y".repeat(4000)))); }
        let before = tokens(&msgs);
        let n = shrink_tool_results(&mut msgs, before / 2);
        assert!(n > 0 && tokens(&msgs) <= before / 2 + 1500);
        assert!(msgs[8].content.len() > 4000 && msgs[7].content.len() > 4000 && msgs[6].content.len() > 4000, "the three newest stay whole");
        assert!(msgs[1].content.ends_with("[shortened to save room]"));
        assert_eq!(shrink_tool_results(&mut msgs, 0), 0, "0 means off");
    }
}
