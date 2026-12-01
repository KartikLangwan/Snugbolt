//! Deep research, run by the app step by step instead of hoping a small model follows a long prompt.
//!
//! The model splits the question into search queries; for each one the app searches the web and reads the best pages; after
//! every page (and over the search snippets) the model writes a few notes; from all notes the model writes the report. Every
//! model call is small (one page at a time), so it works on small context windows too, and a failed search or page never
//! stops the run: the next query or page is tried. Every step shows as a tool card; the app adds the source links.

use crate::agent::{CardStatus, ChatMsg, Delta, Host, Llm, Outcome, Source, StreamEvent, ToolCard};
use std::collections::BTreeMap;

/// How much the run does (the owner asked for a thorough search that takes its time).
pub const SUB_QUESTIONS: usize = 6;
pub const PAGES_PER_QUESTION: usize = 2;
pub const MAX_PAGES: usize = 12;
/// Characters of one page given to the model for its notes.
pub const PAGE_CHARS: usize = 3500;

const PLAN_SYSTEM: &str = "You plan web research. Reply only with a numbered list of 3 to 6 short web search queries that together answer the question. No other text.";
const NOTES_SYSTEM: &str = "You take research notes. From the page text, write up to 5 short bullet points with facts that help answer the question: names, numbers, dates. Copy facts exactly; never invent. If the page has nothing useful, reply NONE.";
const REPORT_SYSTEM: &str = "You write a research report from notes. Use only facts from the notes; never invent. Start with a short direct answer, then sections with ## headings: key facts (with numbers and dates), where sources disagree, what is still uncertain. Mention which site each important fact comes from. Do not write links. Reply in the language of the question.";

/// One search result the research step can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit { pub title: String, pub url: String, pub snippet: String }

/// The sub-questions from the planning reply ("1. foo", "- bar", ...). Falls back to the question itself.
pub fn parse_plan(reply: &str, question: &str) -> Vec<String> {
    let mut out: Vec<String> = reply.lines().map(|l| l.trim().trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ')' | '-' | '*' | '•' | ' ')).trim().trim_matches('"').to_string())
        .filter(|l| l.chars().count() >= 4 && l.chars().count() <= 160 && !l.ends_with(':'))
        .collect();
    out.dedup();
    out.truncate(SUB_QUESTIONS);
    if out.is_empty() { out.push(question.chars().take(160).collect()); }
    out
}

/// The site name of an address, for the notes and the report ("example.com").
pub fn site(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("").trim_start_matches("www.").to_string()
}

fn card(id: String, name: &str, arg: (&str, &str), summary: String, status: CardStatus, output: Option<String>) -> ToolCard {
    let mut args = BTreeMap::new();
    args.insert(arg.0.to_string(), arg.1.to_string());
    ToolCard { id, name: name.into(), args, status, summary: Some(summary), output, diff: None }
}

/// Run deep research for `question`. `context` is a short note about the conversation so far (may be empty).
pub fn run_research(llm: &mut dyn Llm, host: &mut dyn Host, question: &str, context: &str) -> Result<Outcome, String> {
    let mut out = Outcome::default();
    let mut quiet = |_: Delta| {};
    let ask = |llm: &mut dyn Llm, sys: &str, user: String, out: &mut Outcome, on: &mut dyn FnMut(Delta)| -> Result<String, String> {
        let r = llm.complete(&[ChatMsg::new("system", sys), ChatMsg::new("user", &user)], None, on)?;
        out.tokens += r.tokens; out.gen_ms += r.gen_ms;
        Ok(r.content.trim().to_string())
    };

    // 1. Plan.
    let plan_reply = ask(llm, PLAN_SYSTEM, format!("{}Question: {question}", if context.is_empty() { String::new() } else { format!("Conversation so far: {context}\n") }), &mut out, &mut quiet).unwrap_or_default();
    let queries = parse_plan(&plan_reply, question);
    host.emit(&StreamEvent::Tool { card: card("rs-plan".into(), "research_plan", ("question", question), format!("Plan: {} searches", queries.len()), CardStatus::Done, Some(queries.iter().enumerate().map(|(i, q)| format!("{}. {q}", i + 1)).collect::<Vec<_>>().join("\n"))) });

    // 2. Search and read, taking notes page by page.
    let mut notes: Vec<(String, String, String)> = Vec::new(); // (sub-question, site, notes)
    let mut opened: Vec<String> = Vec::new();
    let mut all_sources: Vec<Source> = Vec::new();
    for (qi, q) in queries.iter().enumerate() {
        if host.cancelled() { out.cancelled = true; return Ok(out); }
        let sid = format!("rs-s{qi}");
        host.emit(&StreamEvent::Tool { card: card(sid.clone(), "web_search", ("query", q), format!("Search the web: {q}"), CardStatus::Running, None) });
        let hits = match host.web_search_hits(q) {
            Ok(h) if !h.is_empty() => h,
            first => {
                // Try once more with the whole question added: a failed or empty search does not stop the research.
                let again = host.web_search_hits(&format!("{q} {question}"));
                match again { Ok(h) if !h.is_empty() => h, _ => {
                    let why = match first { Err(e) => e, Ok(_) => "no results".into() };
                    host.emit(&StreamEvent::Tool { card: card(sid, "web_search", ("query", q), format!("Search the web: {q}"), CardStatus::Error, Some(why)) });
                    continue;
                } }
            }
        };
        host.emit(&StreamEvent::Tool { card: card(sid, "web_search", ("query", q), format!("Search the web: {q}"), CardStatus::Done, Some(hits.iter().map(|h| format!("{} ({})", h.title, site(&h.url))).collect::<Vec<_>>().join("\n"))) });
        // The snippets of all results first: they often hold the key facts, and many pages cannot be read without a browser.
        let snippets: String = hits.iter().filter(|h| !h.snippet.trim().is_empty()).take(8).map(|h| format!("[{}] {}: {}", site(&h.url), h.title, h.snippet.trim())).collect::<Vec<_>>().join("\n");
        if snippets.len() > 80 {
            let n = ask(llm, NOTES_SYSTEM, format!("Question: {q}\nSearch results:\n{snippets}"), &mut out, &mut quiet).unwrap_or_default();
            if !n.is_empty() && !n.to_uppercase().starts_with("NONE") { notes.push((q.clone(), "search results".into(), n.chars().take(700).collect())); }
        }
        let mut read_here = 0;
        for h in hits.iter() {
            if read_here >= PAGES_PER_QUESTION || opened.len() >= MAX_PAGES { break; }
            if opened.contains(&h.url) { continue; }
            if host.cancelled() { out.cancelled = true; return Ok(out); }
            opened.push(h.url.clone());
            let pid = format!("rs-p{}", opened.len());
            host.emit(&StreamEvent::Tool { card: card(pid.clone(), "fetch_page", ("url", &h.url), format!("Read {}", site(&h.url)), CardStatus::Running, None) });
            let page = match host.fetch_page(&h.url) {
                Ok(p) if p.trim().len() > 200 => p,
                other => { host.emit(&StreamEvent::Tool { card: card(pid, "fetch_page", ("url", &h.url), format!("Read {}", site(&h.url)), CardStatus::Error, Some(other.err().unwrap_or_else(|| "The page had almost no text.".into()))) }); continue; }
            };
            out.tool_calls += 1;
            let text: String = page.chars().take(PAGE_CHARS).collect();
            let n = ask(llm, NOTES_SYSTEM, format!("Question: {q}\nPage from {}:\n{text}", site(&h.url)), &mut out, &mut quiet).unwrap_or_default();
            let useful = !n.is_empty() && !n.to_uppercase().starts_with("NONE");
            if useful { notes.push((q.clone(), site(&h.url), n.chars().take(900).collect())); read_here += 1; all_sources.push(Source { title: h.title.clone(), url: h.url.clone() }); }
            host.emit(&StreamEvent::Tool { card: card(pid, "fetch_page", ("url", &h.url), format!("Read {}", site(&h.url)), CardStatus::Done, Some(if useful { notes.last().map(|x| x.2.clone()).unwrap_or_default() } else { "Nothing useful for this question.".into() })) });
        }
        if opened.len() >= MAX_PAGES { break; }
    }

    // 3. Report, streamed to the screen.
    host.emit(&StreamEvent::Break);
    if notes.is_empty() {
        let msg = "I searched but could not read any useful page for this question (the searches or pages failed). Try again in a moment, or rephrase the question.";
        host.emit(&StreamEvent::Token { text: msg.into() });
        out.final_text = msg.into();
        return Ok(out);
    }
    let mut body = format!("Question: {question}\n\nNotes:\n");
    for (q, s, n) in &notes { body.push_str(&format!("\n[{s}] about \"{q}\":\n{n}\n")); }
    let mut on_delta = |d: Delta| { if let Delta::Text(t) = d { host.emit(&StreamEvent::Token { text: t.to_string() }) } };
    let r = llm.complete(&[ChatMsg::new("system", REPORT_SYSTEM), ChatMsg::new("user", &body)], None, &mut on_delta)?;
    out.tokens += r.tokens; out.gen_ms += r.gen_ms; out.truncated = r.truncated;
    if r.prompt_tokens > 0 { out.context_tokens = r.prompt_tokens + r.tokens; }
    out.final_text = r.content;
    // The links, for the chips under the answer (the model never writes them).
    if !all_sources.is_empty() { all_sources.dedup_by(|a, b| a.url == b.url); host.emit(&StreamEvent::Sources { items: all_sources }); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::LlmReply;
    use serde_json::Value;

    #[test]
    fn the_plan_is_read_from_a_numbered_list_and_falls_back_to_the_question() {
        assert_eq!(parse_plan("1. kettle energy use\n2) best kettles 2026\n- kettle prices", "q"), vec!["kettle energy use", "best kettles 2026", "kettle prices"]);
        assert_eq!(parse_plan("", "Which kettle is best?"), vec!["Which kettle is best?"]);
        assert_eq!(site("https://www.example.com/a/b"), "example.com");
    }

    /// Plans 2 searches, writes notes for every page, then the report.
    struct Model(Vec<String>);
    impl Llm for Model {
        fn complete(&mut self, m: &[ChatMsg], _t: Option<&Value>, on: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
            let sys = m[0].content.clone();
            self.0.push(sys.clone());
            let text = if sys.starts_with("You plan") { "1. kettle energy\n2. kettle prices".to_string() } else if sys.starts_with("You take") { "- A boil uses 0.1 kWh".into() } else { "Short answer: about 0.1 kWh per boil.\n## Key facts\n- 0.1 kWh".into() };
            on(Delta::Text(&text));
            Ok(LlmReply { content: text, tokens: 5, ..Default::default() })
        }
    }
    struct Web { events: Vec<StreamEvent>, fail_first_search: bool }
    impl Host for Web {
        fn emit(&mut self, ev: &StreamEvent) { self.events.push(ev.clone()); }
        fn approve(&mut self, _c: &ToolCard) -> bool { true }
        fn cancelled(&self) -> bool { false }
        fn run_command(&mut self, _c: &str) -> Result<String, String> { Err("no".into()) }
        fn web_search(&mut self, _q: &str) -> Result<String, String> { Ok(String::new()) }
        fn web_search_hits(&mut self, q: &str) -> Result<Vec<Hit>, String> {
            if self.fail_first_search { self.fail_first_search = false; return Err("search engine busy".into()); }
            Ok((0..3).map(|i| Hit { title: format!("{q} {i}"), url: format!("https://site{i}.com/{}", q.replace(' ', "-")), snippet: format!("A kettle boil uses about 0.1 kWh according to site{i}, measured in 2026 tests of many kettles.") }).collect())
        }
        fn fetch_page(&mut self, url: &str) -> Result<String, String> { if url.contains("site1") { Err("timeout".into()) } else { Ok(format!("Page {url} {}", "text ".repeat(100))) } }
    }

    #[test]
    fn research_searches_reads_several_pages_takes_notes_and_writes_a_report() {
        let mut llm = Model(vec![]);
        let mut web = Web { events: vec![], fail_first_search: true };
        let o = run_research(&mut llm, &mut web, "How much energy does a kettle use?", "").unwrap();
        assert!(o.final_text.contains("0.1 kWh"));
        let done = |name: &str| web.events.iter().filter(|e| matches!(e, StreamEvent::Tool { card } if card.name == name && card.status == CardStatus::Done)).count();
        assert_eq!(done("web_search"), 2, "a failed search is tried again, it does not stop the research");
        assert!(done("fetch_page") >= 4, "two pages per sub-question, a failing page is skipped for the next one");
        assert!(web.events.iter().any(|e| matches!(e, StreamEvent::Sources { items } if items.len() >= 4)), "the app adds the source links");
        assert!(llm.0.iter().filter(|s| s.starts_with("You take")).count() >= 4, "notes after every page");
    }
}
