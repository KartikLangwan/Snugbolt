//! Deep research with a real model and the real web (the app's own search engines and page reader).
//! Opt-in: needs SNUGBOLT_LLAMA_SERVER and SNUGBOLT_TEST_MODEL, and internet access. Without them it skips.
use snugbolt_core::agent::{Host, StreamEvent, ToolCard, CardStatus};
use snugbolt_core::research::{run_research, Hit};
use snugbolt_core::search::SearchProvider;
use snugbolt_runtime::engine::{Engine, EngineOpts};
use snugbolt_runtime::llm::ChatClient;
use snugbolt_runtime::web;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct RealWeb { events: Vec<StreamEvent> }
impl Host for RealWeb {
    fn emit(&mut self, ev: &StreamEvent) {
        if let StreamEvent::Tool { card } = ev { if card.status != CardStatus::Running { println!("STEP {} {:?}: {} {}", card.name, card.status, card.summary.clone().unwrap_or_default(), if card.status == CardStatus::Error { card.output.clone().unwrap_or_default() } else { String::new() }); } }
        self.events.push(ev.clone());
    }
    fn approve(&mut self, _c: &ToolCard) -> bool { true }
    fn cancelled(&self) -> bool { false }
    fn run_command(&mut self, _c: &str) -> Result<String, String> { Err("no".into()) }
    fn web_search(&mut self, _q: &str) -> Result<String, String> { Err("unused".into()) }
    fn web_search_hits(&mut self, q: &str) -> Result<Vec<Hit>, String> {
        let r = web::ExaHosted.search(q, 8).or_else(|_| web::DuckDuckGo.search(q, 8)).map_err(|e| e.to_string())?;
        Ok(r.into_iter().map(|x| Hit { title: x.title, url: x.url, snippet: x.snippet }).collect())
    }
    fn fetch_page(&mut self, url: &str) -> Result<String, String> { web::fetch_page_text(url, 6000) }
}

#[test]
fn real_model_does_deep_research_on_the_real_web() {
    let (Ok(bin), Ok(model)) = (std::env::var("SNUGBOLT_LLAMA_SERVER"), std::env::var("SNUGBOLT_TEST_MODEL")) else { eprintln!("skipped: no model"); return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&PathBuf::from(bin), &PathBuf::from(model), &EngineOpts { ctx: 8192, ..Default::default() }, logs.path(), 600).expect("engine starts");
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    client.temperature = 0.3; client.thinking = Some(false);
    let mut host = RealWeb { events: vec![] };
    let t0 = std::time::Instant::now();
    let o = run_research(&mut client, &mut host, "How much electricity does an electric kettle use per boil, and how can I save energy when boiling water?", "").expect("research runs");
    println!("TIME {:?}\nREPORT:\n{}", t0.elapsed(), o.final_text);
    let pages = host.events.iter().filter(|e| matches!(e, StreamEvent::Tool { card } if card.name == "fetch_page" && card.status == CardStatus::Done)).count();
    let sources = host.events.iter().filter_map(|e| if let StreamEvent::Sources { items } = e { Some(items.len()) } else { None }).sum::<usize>();
    println!("PAGES {pages} SOURCES {sources}");
    assert!(pages >= 4, "it read several real pages ({pages})");
    assert!(sources >= 3, "the report has several sources ({sources})");
    assert!(o.final_text.len() > 300, "a real report came back");
}
