//! A real model drives the real AI browser through the agent loop. Skipped unless all three are set:
//!   SNUGBOLT_LLAMA_SERVER, SNUGBOLT_TEST_MODEL, SNUGBOLT_BROWSER

use snugbolt_core::agent::{run_agent_with, ChatMsg, Host, StreamEvent, ToolCard};
use snugbolt_core::permissions::Posture;
use snugbolt_core::tools::{Mode, ToolFlags};
use snugbolt_core::workspace::Workspace;
use snugbolt_runtime::browser::Browser;
use snugbolt_runtime::engine::{Engine, EngineOpts};
use snugbolt_runtime::llm::ChatClient;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const HOME: &str = "<!doctype html><html><head><title>Lamp Shop</title></head><body><h1>Lamp Shop</h1><p>We sell lamps.</p><a href=\"/prices\">See prices</a></body></html>";
const PRICES: &str = "<!doctype html><html><head><title>Prices</title></head><body><h1>Price list</h1><p>The Aurora lamp costs 4950 rupees.</p></body></html>";

fn serve() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.split_whitespace().nth(1).unwrap_or("/").starts_with("/prices") { PRICES } else { HOME };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes());
        }
    });
    port
}

struct H { browser: Browser, calls: Vec<String>, shot: Option<String> }
impl Host for H {
    fn emit(&mut self, ev: &StreamEvent) { if let StreamEvent::Tool { card } = ev { if card.status == snugbolt_core::agent::CardStatus::Running { self.calls.push(card.name.clone()); } } }
    fn approve(&mut self, _c: &ToolCard) -> bool { true }
    fn cancelled(&self) -> bool { false }
    fn run_command(&mut self, _c: &str) -> Result<String, String> { Err("no".into()) }
    fn web_search(&mut self, _q: &str) -> Result<String, String> { Err("no web".into()) }
    fn fetch_page(&mut self, _u: &str) -> Result<String, String> { Err("no web".into()) }
    fn browser(&mut self, action: &str, args: &[String]) -> Result<String, String> {
        match action {
            "browser_open" => { self.browser.navigate(&args[0])?; self.browser.read() }
            "browser_read" => self.browser.read(),
            "browser_click" => { let r = self.browser.click(&args[0])?; Ok(format!("{r}\n{}", self.browser.read().unwrap_or_default())) }
            "browser_type" => { let r = self.browser.type_text(&args[0], &args[1])?; Ok(format!("{r}\n{}", self.browser.read().unwrap_or_default())) }
            "browser_screenshot" => { self.shot = None; Ok(format!("(no picture for this model) {}", self.browser.read()?)) }
            _ => Err("unknown".into()),
        }
    }
}

#[test]
fn a_real_model_uses_the_browser_to_find_a_price() {
    let (Ok(bin), Ok(model), Ok(exe)) = (std::env::var("SNUGBOLT_LLAMA_SERVER"), std::env::var("SNUGBOLT_TEST_MODEL"), std::env::var("SNUGBOLT_BROWSER")) else { eprintln!("skipped"); return };
    std::env::set_var("SNUGBOLT_BROWSER_ALLOW_LOCAL", "1");
    std::env::set_var("SNUGBOLT_BROWSER_NOSANDBOX", "1");
    let port = serve();
    let logs = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let eng = Engine::start(&PathBuf::from(bin), &PathBuf::from(model), &EngineOpts { ctx: 12288, ..Default::default() }, logs.path(), 600).expect("engine");
    let browser = Browser::start(Path::new(&exe), profile.path(), true).expect("browser");
    let mut host = H { browser, calls: vec![], shot: None };
    let flags = ToolFlags { browser: true, ..ToolFlags::default() };
    let sys = snugbolt_core::prompt::build_system_prompt_for("2026-11-30", Mode::Chat, flags);
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    client.temperature = 0.2;
    let q = format!("Open http://127.0.0.1:{port}/ in the browser, go to the prices page, and tell me how much the Aurora lamp costs.");
    let mut msgs = vec![ChatMsg::new("system", &sys), ChatMsg::new("user", &q)];
    let out = run_agent_with(&mut client, &mut host, &Workspace::default(), Mode::Chat, Posture::Full, 8, flags, &mut msgs).expect("agent runs");
    eprintln!("BROWSER TOOLS USED: {:?}\nANSWER: {}", host.calls, out.final_text);
    assert!(host.calls.iter().any(|c| c == "browser_open"), "it opened the page");
    assert!(out.final_text.contains("4950"), "it found the price on the second page: {}", out.final_text);
}
