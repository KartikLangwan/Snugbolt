//! Live test against a real llama-server + GGUF. Skipped unless both env vars are set:
//!   SNUGBOLT_LLAMA_SERVER=/path/to/llama-server SNUGBOLT_TEST_MODEL=/path/to/model.gguf
//!   cargo test -p snugbolt-runtime --test live_engine -- --nocapture

use snugbolt_core::agent::{run_agent, ChatMsg, Host, StreamEvent, ToolCard};
use snugbolt_core::permissions::Posture;
use snugbolt_core::tools::Mode;
use snugbolt_core::workspace::Workspace;
use snugbolt_runtime::engine::{Engine, EngineOpts};
use snugbolt_runtime::llm::ChatClient;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

fn env() -> Option<(PathBuf, PathBuf)> {
    Some((PathBuf::from(std::env::var("SNUGBOLT_LLAMA_SERVER").ok()?), PathBuf::from(std::env::var("SNUGBOLT_TEST_MODEL").ok()?)))
}

struct H { tokens: String, cards: Vec<ToolCard> }
impl Host for H {
    fn emit(&mut self, ev: &StreamEvent) {
        match ev { StreamEvent::Token { text } => self.tokens.push_str(text), StreamEvent::Tool { card } => self.cards.push(card.clone()), _ => {} }
    }
    fn approve(&mut self, _c: &ToolCard) -> bool { true }
    fn cancelled(&self) -> bool { false }
    fn run_command(&mut self, _c: &str) -> Result<String, String> { Ok("ok".into()) }
    fn run_code(&mut self, code: &str) -> Result<String, String> { snugbolt_runtime::sandbox::run_js(code, std::time::Duration::from_secs(10)) }
    fn web_search(&mut self, _q: &str) -> Result<String, String> { Ok("none".into()) }
    fn fetch_page(&mut self, _u: &str) -> Result<String, String> { Ok("none".into()) }
}

#[test]
fn real_engine_loads_and_streams_a_chat_answer() {
    let Some((bin, model)) = env() else { eprintln!("skipped: set SNUGBOLT_LLAMA_SERVER and SNUGBOLT_TEST_MODEL"); return };
    let logs = tempfile::tempdir().unwrap();
    let opts = EngineOpts { ctx: 4096, threads: 0, flash_attn: true, idle_minutes: 0, kv_quant: false };
    let t0 = Instant::now();
    let mut eng = Engine::start(&bin, &model, &opts, logs.path(), 120).expect("engine starts");
    eprintln!("MODEL LOAD TIME: {} ms (wall {} ms)", eng.load_ms, t0.elapsed().as_millis());
    assert!(eng.is_running());

    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    let ws = Workspace::default();
    let mut host = H { tokens: String::new(), cards: vec![] };
    let mut msgs = vec![ChatMsg::new("system", "You are a helpful assistant. Be brief."), ChatMsg::new("user", "Say hello in five words.")];
    let t1 = Instant::now();
    let out = run_agent(&mut client, &mut host, &ws, Mode::Chat, Posture::Ask, 3, &mut msgs).expect("chat works");
    let secs = t1.elapsed().as_secs_f32();
    eprintln!("ANSWER: {:?}", out.final_text);
    eprintln!("TOKENS: {}  TIME: {:.2}s  SPEED: {:.1} tok/s", out.tokens, secs, out.tokens as f32 / secs);
    assert!(!out.final_text.trim().is_empty(), "model produced text");
    assert_eq!(host.tokens, out.final_text, "streamed text equals final text");
    eng.stop();
    assert!(!eng.is_running());
}

#[test]
fn real_model_can_use_a_file_tool_in_code_mode() {
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 4096, ..Default::default() }, logs.path(), 120).expect("engine starts");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "The secret code word is PINEAPPLE.\n").unwrap();
    let ws = Workspace::new(vec![dir.path().to_path_buf()]);
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    let mut host = H { tokens: String::new(), cards: vec![] };
    let sys = snugbolt_core::prompt::build_system_prompt("2026-11-29", Mode::Code);
    let mut msgs = vec![ChatMsg::new("system", &sys), ChatMsg::new("user", "Read notes.txt and tell me the secret code word.")];
    let out = run_agent(&mut client, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut msgs).expect("agent runs");
    eprintln!("TOOL CARDS: {:?}", host.cards.iter().map(|c| (c.name.clone(), c.status)).collect::<Vec<_>>());
    eprintln!("FINAL: {:?}", out.final_text);
    // A 0.5B model may not call tools reliably; this test records what happens. The loop itself must not fail.
}

#[test]
fn real_model_reads_then_edits_a_file_with_approval() {
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 4096, ..Default::default() }, logs.path(), 120).expect("engine starts");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("greeting.txt"), "hello world\n").unwrap();
    let ws = Workspace::new(vec![dir.path().to_path_buf()]);
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    client.temperature = 0.2;
    let mut host = H { tokens: String::new(), cards: vec![] };
    let sys = snugbolt_core::prompt::build_system_prompt("2026-11-29", Mode::Code);
    let mut msgs = vec![ChatMsg::new("system", &sys), ChatMsg::new("user", "In greeting.txt replace the word world with Snugbolt.")];
    let t0 = Instant::now();
    let out = run_agent(&mut client, &mut host, &ws, Mode::Code, Posture::Ask, 20, &mut msgs).expect("agent runs");
    eprintln!("SECONDS: {:.1}", t0.elapsed().as_secs_f32());
    eprintln!("CARDS: {:?}", host.cards.iter().map(|c| (c.name.clone(), c.status)).collect::<Vec<_>>());
    eprintln!("FILE NOW: {:?}", std::fs::read_to_string(dir.path().join("greeting.txt")).unwrap());
    eprintln!("FINAL: {:?}", out.final_text);
}

#[test]
fn real_model_uses_the_code_sandbox_for_math() {
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 4096, ..Default::default() }, logs.path(), 120).expect("engine starts");
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    client.temperature = 0.1;
    let ws = Workspace::default();
    let mut host = H { tokens: String::new(), cards: vec![] };
    let sys = snugbolt_core::prompt::build_system_prompt("2026-11-29", Mode::Chat);
    let mut msgs = vec![ChatMsg::new("system", &sys), ChatMsg::new("user", "Use the run_code tool to compute the sum of all integers from 1 to 1000, then tell me the result.")];
    let t0 = Instant::now();
    let out = run_agent(&mut client, &mut host, &ws, Mode::Chat, Posture::Ask, 3, &mut msgs).expect("agent runs");
    eprintln!("SECONDS: {:.1}", t0.elapsed().as_secs_f32());
    eprintln!("CARDS: {:?}", host.cards.iter().map(|c| (c.name.clone(), c.status, c.output.clone())).collect::<Vec<_>>());
    eprintln!("FINAL: {:?}", out.final_text);
}

#[test]
fn real_engine_benchmark_reports_speed() {
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 4096, ..Default::default() }, logs.path(), 120).expect("engine starts");
    let b = snugbolt_runtime::llm::benchmark(&eng.base_url()).expect("benchmark works");
    eprintln!("BENCH: generate {:.1} tok/s, prompt {:.1} tok/s, {} tokens", b.gen_tps, b.prompt_tps, b.gen_tokens);
    assert!(b.gen_tps > 0.0 && b.gen_tokens > 0);
}

/// Needs a vision model whose projector sits next to it as `<name>.mmproj.gguf`, plus a picture:
///   SNUGBOLT_VISION_MODEL=/path/v.gguf SNUGBOLT_TEST_IMAGE=/path/red.jpg (a big red square on white)
#[test]
fn real_vision_model_sees_a_picture() {
    let (Some(bin), Some(model), Some(img)) = (std::env::var("SNUGBOLT_LLAMA_SERVER").ok(), std::env::var("SNUGBOLT_VISION_MODEL").ok(), std::env::var("SNUGBOLT_TEST_IMAGE").ok()) else { eprintln!("skipped: vision env not set"); return };
    let model = PathBuf::from(model);
    assert!(snugbolt_runtime::engine::mmproj_for(&model).is_some(), "projector next to the model");
    let logs = tempfile::tempdir().unwrap();
    let opts = EngineOpts { ctx: 4096, threads: 0, flash_attn: true, idle_minutes: 0, kv_quant: false };
    let mut eng = Engine::start(&PathBuf::from(bin), &model, &opts, logs.path(), 180).expect("engine starts");
    let bytes = std::fs::read(&img).unwrap();
    use base64::Engine as _;
    let url = format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    let mut host = H { tokens: String::new(), cards: vec![] };
    let mut user = ChatMsg::new("user", "What colour is the big square in this picture? Answer with one word.");
    user.images.push(url);
    let mut msgs = vec![user];
    let out = run_agent(&mut client, &mut host, &Workspace::default(), Mode::Chat, Posture::Ask, 2, &mut msgs).expect("vision chat works");
    eprintln!("VISION ANSWER: {:?}", out.final_text);
    assert!(out.final_text.to_lowercase().contains("red"), "model should say red, said: {}", out.final_text);
    eng.stop();
}

/// Model check used to choose the catalog: the app's own quick tool check (6 cases), plus a real Code-mode task
/// (find and read a file, then answer from it). Prints one `REPORT` line. Needs a real model.
#[test]
fn real_model_tool_report() {
    use snugbolt_core::agent::Llm;
    use snugbolt_core::selftest::{judge, CASES, QUICK};
    use snugbolt_core::tools::{openai_tools_for, ToolFlags};
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let ctx: u32 = std::env::var("SNUGBOLT_TEST_CTX").ok().and_then(|v| v.parse().ok()).unwrap_or(8192);
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx, ..Default::default() }, logs.path(), 600).expect("engine starts");
    let flags = ToolFlags::default();
    let tools = openai_tools_for(Mode::Chat, flags);
    let sys = snugbolt_core::prompt::build_system_prompt_full("2026-11-30", Mode::Chat, flags, &model.file_stem().unwrap().to_string_lossy());
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    client.temperature = 0.0; client.thinking = Some(false); client.max_tokens = Some(160);
    let (mut correct, mut valid, mut calls, mut ms_sum) = (0, 0, 0, 0u64);
    for &i in QUICK {
        let case = &CASES[i];
        let t0 = Instant::now();
        let r = client.complete(&[ChatMsg::new("system", &sys), ChatMsg::new("user", case.prompt)], Some(&tools), &mut |_| {});
        let ms = t0.elapsed().as_millis() as u64; ms_sum += ms;
        if let Ok(reply) = r {
            let text_calls = if reply.tool_calls.is_empty() { snugbolt_core::tools::parse_text_tool_calls(&reply.content).0 } else { vec![] };
            let first = reply.tool_calls.first().map(|c| (c.name.as_str(), &c.args)).or_else(|| text_calls.first().map(|(n, a)| (n.as_str(), a)));
            let res = judge(case, first, ms);
            correct += usize::from(res.ok);
            valid += usize::from(res.valid);
            calls += usize::from(first.is_some());
            eprintln!("  case {:?}: ok={} got={:?} {}ms", case.prompt, res.ok, res.got, ms);
        } else { eprintln!("  case {:?}: ERROR {:?}", case.prompt, r.err()); }
    }
    // Requests about the user's own app, code or ideas must be answered without a tool (no web search).
    let (mut quiet, mut quiet_n) = (0, 0);
    for case in CASES.iter().skip(30) {
        quiet_n += 1;
        if let Ok(reply) = client.complete(&[ChatMsg::new("system", &sys), ChatMsg::new("user", case.prompt)], Some(&tools), &mut |_| {}) {
            let text_calls = if reply.tool_calls.is_empty() { snugbolt_core::tools::parse_text_tool_calls(&reply.content).0 } else { vec![] };
            let got = reply.tool_calls.first().map(|c| c.name.clone()).or_else(|| text_calls.first().map(|(n, _)| n.clone()));
            quiet += usize::from(got.is_none());
            eprintln!("  own-app case {:?}: tool={:?}", case.prompt, got);
        }
    }
    // Code mode: really find and read a file.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/notes.txt"), "The secret code word is PINEAPPLE.\n").unwrap();
    let ws = Workspace::new(vec![dir.path().to_path_buf()]);
    let mut c2 = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    c2.temperature = 0.2;
    let mut host = H { tokens: String::new(), cards: vec![] };
    let sys2 = snugbolt_core::prompt::build_system_prompt_full("2026-11-30", Mode::Code, Default::default(), &model.file_stem().unwrap().to_string_lossy());
    let mut msgs = vec![ChatMsg::new("system", &sys2), ChatMsg::new("user", "Find the file notes.txt in this project, read it and tell me the secret code word.")];
    let t1 = Instant::now();
    let out = run_agent(&mut c2, &mut host, &ws, Mode::Code, Posture::Ask, 12, &mut msgs);
    let used: Vec<String> = host.cards.iter().map(|c| c.name.clone()).collect();
    let file_ok = out.as_ref().map(|o| o.final_text.to_uppercase().contains("PINEAPPLE")).unwrap_or(false);
    let tps = out.as_ref().ok().map(|o| if o.gen_ms > 0 { o.tokens as f32 * 1000.0 / o.gen_ms as f32 } else { 0.0 }).unwrap_or(0.0);
    eprintln!("REPORT quick={correct}/{} own_app_no_tool={quiet}/{quiet_n} valid={valid} calls={calls} avg_ms={} | code_task_ok={file_ok} tools={used:?} secs={:.0} gen_tps={tps:.1}", QUICK.len(), ms_sum / QUICK.len() as u64, t1.elapsed().as_secs_f32());
}

/// The temperature guard's pause really slows a running model down (tokens per second drops) and lifting it restores speed.
#[test]
fn real_throttle_slows_the_model_and_lifting_it_restores_speed() {
    use snugbolt_core::agent::Llm;
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 4096, ..Default::default() }, logs.path(), 300).expect("engine starts");
    let throttle = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let mut client = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    client.temperature = 0.0; client.thinking = Some(false); client.max_tokens = Some(40);
    client.throttle = Some(throttle.clone());
    let msgs = [ChatMsg::new("user", "Count from 1 to 40 separated by spaces.")];
    let mut tps = |label: &str| {
        let t0 = Instant::now();
        let r = client.complete(&msgs, None, &mut |_| {}).expect("answers");
        let secs = t0.elapsed().as_secs_f32();
        let rate = r.tokens as f32 / secs;
        eprintln!("{label}: {} tokens in {secs:.1}s = {rate:.1} tok/s", r.tokens);
        rate
    };
    let _warm = tps("warm-up");
    let full = tps("full speed");
    throttle.store(120, std::sync::atomic::Ordering::Relaxed);
    let slow = tps("guard on (120 ms per token)");
    throttle.store(0, std::sync::atomic::Ordering::Relaxed);
    let back = tps("guard off again");
    assert!(slow < 9.0, "slowed to under 9 tok/s (was {slow})");
    assert!(slow < full * 0.8 || full < 11.0, "slower than before: {slow} vs {full}");
    assert!(back > slow, "speed is restored: {back} vs {slow}");
}

/// Compaction with a real model: a long conversation is summarised into the app's headings, keeping the facts.
#[test]
fn real_model_writes_a_usable_compaction_summary() {
    use snugbolt_core::agent::{ChatMsg, Llm};
    use snugbolt_core::compact::{tidy, transcript, usable, SUMMARY_ASK, SUMMARY_SYSTEM};
    let Some((bin, model)) = env() else { return };
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 8192, ..Default::default() }, logs.path(), 600).expect("engine starts");
    let mut msgs = vec![ChatMsg::new("user", "I am building a website for my kettle shop called Orion Kettles. The prices page must show the Orion kettle at 47 euros.")];
    for i in 0..10 {
        msgs.push(ChatMsg::new("assistant", &format!("Step {i}: I updated src/pages/prices.html and checked the layout. {}", "Details of the change. ".repeat(20))));
        msgs.push(ChatMsg::new("user", &format!("Good. Next, step {}: also add a contact form to src/pages/contact.html.", i + 1)));
    }
    let mut c = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    c.temperature = 0.2; c.thinking = Some(false); c.max_tokens = Some(500);
    let r = c.complete(&[ChatMsg::new("system", SUMMARY_SYSTEM), ChatMsg::new("user", &format!("{}\n\n{SUMMARY_ASK}", transcript(None, &msgs, 600, 20_000)))], None, &mut |_| {}).expect("summary");
    let text = tidy(&r.content); // as the app stores it
    println!("SUMMARY ({:.1}s):\n{}", r.gen_ms as f64 / 1000.0, text);
    assert!(usable(&text), "a usable summary (not empty, not repeating)");
    let l = text.to_lowercase();
    assert!(l.contains("47") && l.contains("orion") && (l.contains("prices.html") || l.contains("contact.html")), "it keeps names, numbers and file names");
}

/// A real multi-step Chat task (what the owner saw fail with some fast models): search, read the right page, answer from it,
/// then a calculation. The web is simulated (fixed results), so every model gets the same pages. Prints AGENT lines.
#[test]
fn real_model_agent_flow() {
    let Some((bin, model)) = env() else { return };
    struct W { cards: Vec<String>, searched: bool, fetched: bool }
    impl Host for W {
        fn emit(&mut self, ev: &StreamEvent) { if let StreamEvent::Tool { card } = ev { if card.status == snugbolt_core::agent::CardStatus::Running { self.cards.push(card.name.clone()); } } }
        fn approve(&mut self, _c: &ToolCard) -> bool { true }
        fn cancelled(&self) -> bool { false }
        fn run_command(&mut self, _c: &str) -> Result<String, String> { Err("no".into()) }
        fn run_code(&mut self, code: &str) -> Result<String, String> { snugbolt_runtime::sandbox::run_js(code, std::time::Duration::from_secs(10)) }
        fn web_search(&mut self, _q: &str) -> Result<String, String> {
            self.searched = true;
            Ok("1. Orion Kettle 2 review - Kettle World\nhttps://kettleworld.example/orion-2\nOur review of the new Orion Kettle 2: price, capacity and boil time.\n\n2. Best kettles 2026 - Home Mag\nhttps://homemag.example/kettles\nA list of kettles under 5000 rupees.".into())
        }
        fn fetch_page(&mut self, u: &str) -> Result<String, String> {
            self.fetched = true;
            Ok(if u.contains("orion") { "Orion Kettle 2 review. The Orion Kettle 2 holds 1.7 litres, boils a full kettle in 3 minutes 40 seconds and costs 2899 rupees.".into() } else { "A list of kettles. Nothing about Orion here.".into() })
        }
    }
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 8192, ..Default::default() }, logs.path(), 600).expect("engine starts");
    let flags = snugbolt_core::tools::ToolFlags { web: true, interpreter: true, ..Default::default() };
    let mut score = 0;
    let t0 = Instant::now();
    // 1. Search and read: the price is only on the review page.
    let mut c = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
    c.temperature = 0.2;
    let mut w = W { cards: vec![], searched: false, fetched: false };
    let mut m = vec![ChatMsg::new("system", &snugbolt_core::prompt::build_system_prompt_full("2026-12-02", Mode::Chat, flags, &model.file_stem().unwrap().to_string_lossy())), ChatMsg::new("user", "How much does the new Orion Kettle 2 cost? Look it up.")];
    let o = snugbolt_core::agent::run_agent_with(&mut c, &mut w, &Workspace::default(), Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), flags, &mut m);
    let a1 = o.as_ref().map(|o| o.final_text.clone()).unwrap_or_default();
    let ok1 = w.searched && w.fetched && a1.replace([',', ' ', '\u{a0}', '\u{202f}'], "").contains("2899");
    score += usize::from(ok1);
    eprintln!("AGENT search+read ok={ok1} tools={:?} answer={:?}", w.cards, a1.chars().take(120).collect::<String>());
    // 2. Math inside a real question: 2899 * 3, then the answer in words.
    let mut w2 = W { cards: vec![], searched: false, fetched: false };
    let mut m2 = vec![ChatMsg::new("system", &snugbolt_core::prompt::build_system_prompt_full("2026-12-02", Mode::Chat, flags, &model.file_stem().unwrap().to_string_lossy())), ChatMsg::new("user", "I want to buy 3 kettles at 2899 rupees each and 2 cups at 349 rupees each. What is the total? Calculate it exactly.")];
    let o2 = snugbolt_core::agent::run_agent_with(&mut c, &mut w2, &Workspace::default(), Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), flags, &mut m2);
    let a2 = o2.as_ref().map(|o| o.final_text.clone()).unwrap_or_default();
    let ok2 = a2.replace([',', ' ', '\u{a0}', '\u{202f}'], "").contains("9395");
    score += usize::from(ok2);
    eprintln!("AGENT math ok={ok2} tools={:?} answer={:?}", w2.cards, a2.chars().take(120).collect::<String>());
    // 3. A request about the user's own app: no web search, a useful answer.
    let mut w3 = W { cards: vec![], searched: false, fetched: false };
    let mut m3 = vec![ChatMsg::new("system", &snugbolt_core::prompt::build_system_prompt_full("2026-12-02", Mode::Chat, flags, &model.file_stem().unwrap().to_string_lossy())), ChatMsg::new("user", "Audit my app: it saves chats in SQLite and sends them to a local model. List possible bugs.")];
    let o3 = snugbolt_core::agent::run_agent_with(&mut c, &mut w3, &Workspace::default(), Mode::Chat, Posture::Ask, Mode::Chat.max_steps(), flags, &mut m3);
    let a3 = o3.as_ref().map(|o| o.final_text.clone()).unwrap_or_default();
    let ok3 = !w3.searched && a3.len() > 200;
    score += usize::from(ok3);
    eprintln!("AGENT own-app ok={ok3} tools={:?} answer_len={}", w3.cards, a3.len());
    eprintln!("AGENT-REPORT {score}/3 secs={:.0}", t0.elapsed().as_secs_f32());
}

/// Capabilities are read from the model file, the thinking switch really changes the model's behaviour, and the engine accepts the
/// per-model sampling choices (top_k 1 makes the answer repeatable).
#[test]
fn real_model_capabilities_thinking_switch_and_sampling() {
    use snugbolt_core::agent::{Delta, Llm};
    let Some((bin, model)) = env() else { return };
    let meta = snugbolt_runtime::gguf::read_meta(&model).expect("header is readable");
    eprintln!("CAPS arch={:?} tools={} thinks={} effort={}", meta.arch, meta.tools, meta.thinks, meta.effort);
    let logs = tempfile::tempdir().unwrap();
    let eng = Engine::start(&bin, &model, &EngineOpts { ctx: 4096, ..Default::default() }, logs.path(), 300).expect("engine starts");
    let ask = |thinking: Option<bool>, sampling: snugbolt_runtime::llm::Sampling| -> (String, usize) {
        let mut c = ChatClient::local(eng.base_url(), Arc::new(AtomicBool::new(false)));
        c.temperature = 0.0;
        c.thinking = thinking;
        c.sampling = sampling;
        c.max_tokens = Some(400);
        let mut think = 0usize;
        let r = c.complete(&[ChatMsg::new("user", "What is 17 * 23? Answer with the number only.")], None, &mut |d| if let Delta::Think(t) = d { think += t.len() }).expect("answer");
        (r.content.trim().to_string(), think)
    };
    let (a_off, t_off) = ask(Some(false), Default::default());
    let (a_on, t_on) = ask(Some(true), Default::default());
    eprintln!("THINK off: answer={a_off:?} thinking_chars={t_off}; on: answer={a_on:?} thinking_chars={t_on}");
    assert_eq!(t_off, 0, "thinking off: no reasoning is produced");
    if meta.thinks { assert!(t_on > 0, "thinking on: the model reasons first"); }
    let s = snugbolt_runtime::llm::Sampling::clamped(Some(0.8), Some(1), Some(0.05), Some(1.05));
    let (x, _) = ask(Some(false), s);
    let (y, _) = ask(Some(false), s);
    eprintln!("SAMPLING repeatable with top_k=1: {x:?} == {y:?}");
    assert_eq!(x, y);
    assert!(x.contains("391") || a_off.contains("391"), "the answer is right: {x:?}");
}
