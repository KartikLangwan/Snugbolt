//! OpenAI-compatible streaming chat client. The same code talks to the local `llama-server`
//! (default) and, later, to a cloud provider when the user adds their own API key.

use serde_json::{json, Value};
use snugbolt_core::agent::{ChatMsg, Delta, Llm, LlmReply, ToolCallReq};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sampling {
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    pub min_p: Option<f32>,
    pub repeat_penalty: Option<f32>,
}

impl Sampling {
    /// Values from the page, kept inside what the engine accepts (anything else is dropped).
    pub fn clamped(top_p: Option<f32>, top_k: Option<u32>, min_p: Option<f32>, repeat_penalty: Option<f32>) -> Self {
        Self {
            top_p: top_p.filter(|v| v.is_finite()).map(|v| v.clamp(0.05, 1.0)),
            top_k: top_k.map(|v| v.clamp(1, 200)),
            min_p: min_p.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 0.5)),
            repeat_penalty: repeat_penalty.filter(|v| v.is_finite()).map(|v| v.clamp(0.8, 2.0)),
        }
    }
}

pub struct ChatClient {
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub temperature: f32,
    pub cancel: Arc<AtomicBool>,
    /// `Some(false)` asks reasoning models not to think; `Some(true)` asks them to; `None` = model default.
    pub thinking: Option<bool>,
    /// "low" | "medium" | "high" for models whose template has a reasoning-effort setting (local engine only).
    pub effort: Option<String>,
    /// Sampling choices for the local engine (top_p, top_k, min_p, repeat penalty); None = the engine's own default.
    pub sampling: Sampling,
    /// Path appended to `base_url`. The local engine serves `/v1/...`; cloud base URLs already end in the version.
    pub path: String,
    /// Shown in network activity for cloud requests.
    pub purpose: Option<String>,
    /// Upper limit for the answer length (None = the server's default).
    pub max_tokens: Option<u32>,
    /// Milliseconds to wait for every received token (set by the temperature guard; 0 = full speed). Waiting makes the engine wait too.
    pub throttle: Option<Arc<std::sync::atomic::AtomicU32>>,
}

impl ChatClient {
    pub fn local(base_url: String, cancel: Arc<AtomicBool>) -> Self {
        Self { base_url, api_key: Some(crate::engine::engine_key().to_string()), model: "local".into(), temperature: 0.7, cancel, thinking: None, effort: None, sampling: Sampling::default(), path: "/v1/chat/completions".into(), purpose: None, max_tokens: None, throttle: None }
    }

    /// A cloud (or other remote) OpenAI-compatible endpoint with the user's own key.
    pub fn cloud(base_url: &str, key: String, model: String, cancel: Arc<AtomicBool>) -> Self {
        Self { base_url: base_url.trim_end_matches('/').to_string(), api_key: Some(key), model, temperature: 0.7, cancel, thinking: None, effort: None, sampling: Sampling::default(), path: "/chat/completions".into(), purpose: Some(if crate::cloud::is_lan(base_url) { "Network chat".into() } else { "Cloud chat".into() }), max_tokens: None, throttle: None }
    }
}

#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct Bench {
    /// Tokens per second while writing the answer.
    pub gen_tps: f32,
    /// Tokens per second while reading the prompt.
    pub prompt_tps: f32,
    pub gen_tokens: u32,
}

/// Measure the loaded model with a fixed short prompt, using the engine's own timings.
pub fn benchmark(base_url: &str) -> Result<Bench, String> {
    let body = json!({
        "model": "local", "stream": false, "temperature": 0, "max_tokens": 80,
        "messages": [{"role": "user", "content": "Write one paragraph about why the ocean is salty."}]
    });
    let resp = crate::http_local()
        .post(&format!("{base_url}/v1/chat/completions"))
        .set("Authorization", &format!("Bearer {}", crate::engine::engine_key()))
        .timeout(std::time::Duration::from_secs(180))
        .send_json(body)
        .map_err(|e| friendly(&format!("could not reach the engine: {e}")))?;
    parse_bench(&resp.into_json::<Value>().map_err(|e| e.to_string())?)
}

pub fn parse_bench(v: &Value) -> Result<Bench, String> {
    let t = v.get("timings").ok_or("the engine did not report timings")?;
    let f = |k: &str| t.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let b = Bench { gen_tps: f("predicted_per_second"), prompt_tps: f("prompt_per_second"), gen_tokens: t.get("predicted_n").and_then(Value::as_u64).unwrap_or(0) as u32 };
    if b.gen_tps <= 0.0 {
        return Err("the engine reported no speed".into());
    }
    Ok(b)
}

/// Turn raw engine errors into something a person can act on.
pub fn friendly(msg: &str) -> String {
    let m = msg.to_lowercase();
    if m.contains("exceed") && m.contains("context") || m.contains("context size") || m.contains("n_ctx") || m.contains("too long") {
        "This conversation is too long for the model's context window. Start a new chat, or raise the context size (click the meter under the message box, or Settings > AI & Models).".into()
    } else if m.contains("could not reach the engine") || m.contains("connection refused") || m.contains("connection reset") || m.contains("broken pipe") || m.contains("stream error") || m.contains("decoding chunks") || m.contains("ended unexpectedly") || m.contains("stalled") {
        "The local engine stopped while answering (it may have crashed or run out of memory). Snugbolt starts it again, or pick the model in the model menu.".into()
    } else if m.contains("loading model") || m.contains("503") {
        "The model is still loading. Try again in a moment.".into()
    } else if m.contains("out of memory") || m.contains("cuda error") || m.contains("failed to allocate") {
        "The model ran out of memory. Pick a smaller model or lower Context length in Settings, then reload.".into()
    } else {
        msg.to_string()
    }
}

pub fn messages_to_json(msgs: &[ChatMsg]) -> Vec<Value> {
    msgs.iter()
        .map(|m| match m.role.as_str() {
            "tool" => json!({"role": "tool", "tool_call_id": m.tool_call_id, "content": m.content}),
            "assistant" if !m.tool_calls.is_empty() => json!({
                "role": "assistant",
                "content": m.content,
                "tool_calls": m.tool_calls.iter().map(|c| json!({
                    "id": c.id, "type": "function",
                    "function": {"name": c.name, "arguments": match &c.args { Value::String(s) => s.clone(), other => other.to_string() }}
                })).collect::<Vec<_>>()
            }),
            "user" if !m.images.is_empty() => {
                let mut parts = vec![json!({"type": "text", "text": m.content})];
                parts.extend(m.images.iter().map(|u| json!({"type": "image_url", "image_url": {"url": u}})));
                json!({"role": "user", "content": parts})
            }
            role => json!({"role": role, "content": m.content}),
        })
        .collect()
}

impl Llm for ChatClient {
    fn complete(&mut self, msgs: &[ChatMsg], tools: Option<&Value>, on_delta: &mut dyn FnMut(Delta)) -> Result<LlmReply, String> {
        let mut body = json!({
            "model": self.model,
            "messages": messages_to_json(msgs),
            "stream": true,
            "stream_options": {"include_usage": true},
            "temperature": self.temperature,
        });
        if let Some(t) = tools {
            body["tools"] = t.clone();
        }
        if let Some(n) = self.max_tokens {
            body["max_tokens"] = json!(n);
        }
        // `purpose` is set only for servers that are not this app's own engine.
        if self.purpose.is_none() {
            let r = |v: f32| ((f64::from(v) * 1000.0).round()) / 1000.0; // 0.9, not 0.8999999761581421
            if let Some(v) = self.sampling.top_p { body["top_p"] = json!(r(v)); }
            if let Some(v) = self.sampling.top_k { body["top_k"] = json!(v); }
            if let Some(v) = self.sampling.min_p { body["min_p"] = json!(r(v)); }
            if let Some(v) = self.sampling.repeat_penalty { body["repeat_penalty"] = json!(r(v)); }
        }
        if self.purpose.is_none() && (self.thinking.is_some() || self.effort.is_some()) {
            // Chat templates of reasoning models (Qwen3, gpt-oss and others) read these switches; others ignore them.
            let mut kw = serde_json::Map::new();
            if let Some(on) = self.thinking { kw.insert("enable_thinking".into(), json!(on)); }
            if let Some(e) = self.effort.as_deref().filter(|e| matches!(*e, "low" | "medium" | "high")) { kw.insert("reasoning_effort".into(), json!(e)); }
            body["chat_template_kwargs"] = Value::Object(kw);
        }
        // The local engine must never be reached through a proxy; cloud providers may be.
        let agent = if crate::cloud::is_lan(&self.base_url) { crate::http_local() } else { crate::http() };
        let url = format!("{}{}", self.base_url, self.path);
        if let Some(p) = &self.purpose { crate::netlog::record(p, &url); }
        let key = self.api_key.clone();
        let model = self.model.clone();

        // The request runs on its own thread so Stop works at once, even while the engine is still reading
        // a long prompt (no bytes arrive yet) or a cloud connection has stalled. That thread has its own
        // stop flag: the shared one is reset by the next message, which must not revive an old request.
        let throttle = self.throttle.clone();
        let req_cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<Piece>();
        {
            let req_cancel = req_cancel.clone();
            std::thread::spawn(move || {
                let r = send_and_parse(agent, &url, key.as_deref(), &model, body, &tx, &req_cancel, throttle);
                let _ = tx.send(Piece::Done(r));
            });
        }
        let mut partial = String::new();
        // Stall watchdog: an engine that goes silent is not waited for forever. Reading a long prompt on a CPU can
        // take minutes before the first word, so the limit before the first piece is long; once words flow, 60 s of silence is a stall.
        let mut last = std::time::Instant::now();
        let mut started = false;
        loop {
            let limit = if started { 60 } else { 600 };
            if last.elapsed().as_secs() >= limit {
                req_cancel.store(true, Ordering::Relaxed);
                return Err(format!("the engine stalled: no answer for {limit} s"));
            }
            // Checked on every piece, not only when the stream is quiet: a fast stream must stop at once too.
            if self.cancel.load(Ordering::Relaxed) {
                req_cancel.store(true, Ordering::Relaxed);
                return Ok(LlmReply { content: partial, ..Default::default() });
            }
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(Piece::Text(t)) => { last = std::time::Instant::now(); started = true; partial.push_str(&t); on_delta(Delta::Text(&t)); }
                Ok(Piece::Alive) => { last = std::time::Instant::now(); started = true; }
                Ok(Piece::Think(t)) => { last = std::time::Instant::now(); started = true; on_delta(Delta::Think(&t)) }
                Ok(Piece::Done(r)) => return r,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("the answer stream ended unexpectedly".into()),
            }
        }
    }
}

enum Piece {
    /// The engine sent something (even a tool-call fragment): not stalled.
    Alive,
    Text(String),
    Think(String),
    Done(Result<LlmReply, String>),
}

#[allow(clippy::too_many_arguments)]
fn send_and_parse(agent: ureq::Agent, url: &str, key: Option<&str>, model: &str, body: Value, tx: &std::sync::mpsc::Sender<Piece>, cancel: &AtomicBool, throttle: Option<Arc<std::sync::atomic::AtomicU32>>) -> Result<LlmReply, String> {
    let mut req = agent.post(url).set("Content-Type", "application/json");
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {k}"));
    }
    let resp = match req.send_json(body) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(String::from)).unwrap_or(text);
            if key.is_some() {
                return Err(match code {
                    401 | 403 => "The provider rejected the API key. Check it in Settings > Cloud.".to_string(),
                    404 => format!("The provider did not recognise the address or model \"{model}\". {}", msg.chars().take(160).collect::<String>()),
                    429 => "The provider says you are out of quota or sending too fast (rate limit). Try again later or check your plan.".to_string(),
                    _ => format!("The provider answered {code}: {}", msg.chars().take(300).collect::<String>()),
                });
            }
            return Err(format!("engine returned {code}: {}", msg.chars().take(300).collect::<String>()));
        }
        Err(e) if key.is_some() && crate::cloud::is_lan(url) => return Err(format!("Could not reach the server on your network ({e}). Is it running? Check the address in Settings > Connections.")),
        Err(e) if key.is_some() => return Err(format!("Could not reach the provider ({e}). Check your internet connection and the address in Settings > Cloud.")),
        Err(e) => return Err(format!("could not reach the engine: {e}")),
    };
    if cancel.load(Ordering::Relaxed) {
        return Ok(LlmReply::default()); // dropping the response closes the connection, which stops generation
    }
    parse_sse_with_tick(
        BufReader::new(resp.into_reader()),
        &mut |d| {
            let _ = tx.send(match d { Delta::Text(t) => Piece::Text(t.to_string()), Delta::Think(t) => Piece::Think(t.to_string()) });
        },
        cancel,
        &mut || {
            let _ = tx.send(Piece::Alive);
            // Temperature guard: waiting here makes the engine wait too (it cannot send into a full connection).
            if let Some(ms) = throttle.as_ref().map(|t| t.load(Ordering::Relaxed)).filter(|m| *m > 0) { std::thread::sleep(std::time::Duration::from_millis(ms as u64)); }
        },
    )
}

/// Parse an OpenAI-style SSE stream into a reply. Reasoning (`reasoning_content`) is passed on as `Delta::Think`.
pub fn parse_sse<R: BufRead>(reader: R, on_delta: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<LlmReply, String> {
    parse_sse_with_tick(reader, on_delta, cancel, &mut || {})
}

/// Like `parse_sse`; `tick` runs for every line the engine sends (also while it writes a tool call, which has no text),
/// so the stall watchdog knows the engine is alive.
pub fn parse_sse_with_tick<R: BufRead>(reader: R, on_delta: &mut dyn FnMut(Delta), cancel: &AtomicBool, tick: &mut dyn FnMut()) -> Result<LlmReply, String> {
    let mut content = String::new();
    let mut calls: Vec<(String, String, String)> = Vec::new(); // id, name, args
    let mut tokens = 0u32;
    let mut pieces = 0u32;
    let mut prompt_tokens = 0u32;
    let mut truncated = false;
    let mut engine_ms: Option<f64> = None;
    let mut first: Option<std::time::Instant> = None;
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            break; // dropping the connection stops generation in llama-server
        }
        let line = line.map_err(|e| format!("stream error: {e}"))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        tick();
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(e) = v.get("error") {
            return Err(e.get("message").and_then(Value::as_str).unwrap_or("engine error").to_string());
        }
        if let Some(n) = v.pointer("/usage/completion_tokens").and_then(Value::as_u64) {
            tokens = n as u32;
        }
        if let Some(n) = v.pointer("/usage/prompt_tokens").and_then(Value::as_u64).or_else(|| v.pointer("/timings/prompt_n").and_then(Value::as_u64).map(|n| n + v.pointer("/timings/cache_n").and_then(Value::as_u64).unwrap_or(0))) {
            prompt_tokens = n as u32;
        }
        // llama-server reports its own generation timing; it excludes prompt reading.
        if let Some(ms) = v.pointer("/timings/predicted_ms").and_then(Value::as_f64) {
            engine_ms = Some(ms);
            if tokens == 0 {
                if let Some(n) = v.pointer("/timings/predicted_n").and_then(Value::as_u64) { tokens = n as u32; }
            }
        }
        if v.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length") {
            truncated = true;
        }
        let Some(delta) = v.pointer("/choices/0/delta") else { continue };
        if let Some(t) = delta.get("content").and_then(Value::as_str) {
            if !t.is_empty() {
                first.get_or_insert_with(std::time::Instant::now);
                pieces += 1;
                content.push_str(t);
                on_delta(Delta::Text(t));
            }
        }
        if let Some(t) = delta.get("reasoning_content").and_then(Value::as_str) {
            if !t.is_empty() {
                first.get_or_insert_with(std::time::Instant::now);
                pieces += 1;
                on_delta(Delta::Think(t));
            }
        }
        if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
            first.get_or_insert_with(std::time::Instant::now);
            pieces += 1;
            for tc in tcs {
                let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                while calls.len() <= idx {
                    calls.push((String::new(), String::new(), String::new()));
                }
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    calls[idx].0 = id.to_string();
                }
                if let Some(n) = tc.pointer("/function/name").and_then(Value::as_str) {
                    calls[idx].1.push_str(n);
                }
                if let Some(a) = tc.pointer("/function/arguments").and_then(Value::as_str) {
                    calls[idx].2.push_str(a);
                }
            }
        }
    }
    if tokens == 0 {
        tokens = pieces; // providers without usage: one streamed piece is about one token
    }
    let gen_ms = engine_ms.map(|m| m as u64).or_else(|| first.map(|f| f.elapsed().as_millis() as u64)).unwrap_or(0);
    let tool_calls = calls
        .into_iter()
        .enumerate()
        .filter(|(_, (_, name, _))| !name.is_empty())
        .map(|(i, (id, name, args))| ToolCallReq {
            id: if id.is_empty() { format!("call_{i}") } else { id },
            name,
            args: serde_json::from_str::<Value>(&args).unwrap_or(Value::String(args)),
        })
        .collect();
    Ok(LlmReply { content, tool_calls, tokens, gen_ms, truncated, prompt_tokens })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn run(s: &str) -> (LlmReply, String) {
        let mut shown = String::new();
        let r = parse_sse(Cursor::new(s.to_string()), &mut |d| if let Delta::Text(t) = d { shown.push_str(t) }, &AtomicBool::new(false)).unwrap();
        (r, shown)
    }

    /// One-shot HTTP server: answers with `status` and `body`, returns the raw request it received.
    fn serve_once(status: &str, ctype: &str, body: String) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/v1", l.local_addr().unwrap().port());
        let (status, ctype) = (status.to_string(), ctype.to_string());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                data.extend_from_slice(&chunk[..n]);
                let t = String::from_utf8_lossy(&data).to_string();
                if let Some(i) = t.find("\r\n\r\n") {
                    let len = t[..i].to_lowercase().split("content-length:").nth(1).and_then(|r| r.lines().next()).and_then(|l| l.trim().parse::<usize>().ok()).unwrap_or(0);
                    if data.len() >= i + 4 + len { break; }
                }
                if n == 0 { break; }
            }
            let resp = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = s.write_all(resp.as_bytes());
            String::from_utf8_lossy(&data).to_string()
        });
        (url, h)
    }

    #[test]
    fn length_stop_and_engine_timings_are_read() {
        let s = "data: {\"choices\":[{\"delta\":{\"content\":\"ab\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}],\"timings\":{\"predicted_ms\":500.0,\"predicted_n\":10}}\n\ndata: [DONE]\n";
        let (r, _) = run(s);
        assert!(r.truncated);
        let (u, _) = run("data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}],\"usage\":{\"prompt_tokens\":1500,\"completion_tokens\":20}}\n\ndata: [DONE]\n");
        assert_eq!((u.prompt_tokens, u.tokens), (1500, 20));
        assert_eq!(r.gen_ms, 500);
        assert_eq!(r.tokens, 10);
    }

    #[test]
    fn stop_works_while_tokens_stream_fast() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 8192];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n");
            for _ in 0..4000 {
                if s.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n").is_err() { break; }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let mut c = ChatClient::local(url, cancel.clone());
        let c2 = cancel.clone();
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(300)); c2.store(true, Ordering::Relaxed); });
        let t0 = std::time::Instant::now();
        let r = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {}).unwrap();
        assert!(!r.content.is_empty());
        assert!(t0.elapsed() < std::time::Duration::from_secs(2), "stop took {:?}", t0.elapsed());
    }

    #[test]
    fn stop_returns_quickly_while_the_engine_is_silent() {
        // A server that accepts the request and then says nothing (like an engine reading a long prompt).
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || { let (_s, _) = l.accept().unwrap(); std::thread::sleep(std::time::Duration::from_secs(5)); });
        let cancel = Arc::new(AtomicBool::new(false));
        let mut c = ChatClient::local(url, cancel.clone());
        let c2 = cancel.clone();
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(300)); c2.store(true, Ordering::Relaxed); });
        let t0 = std::time::Instant::now();
        let r = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {}).unwrap();
        assert!(r.content.is_empty());
        assert!(t0.elapsed() < std::time::Duration::from_secs(2), "stop took {:?}", t0.elapsed());
    }

    #[test]
    fn sampling_choices_reach_the_local_engine_clamped_and_never_a_cloud_provider() {
        let s = Sampling::clamped(Some(5.0), Some(0), Some(f32::NAN), Some(9.0));
        assert_eq!((s.top_p, s.top_k, s.min_p, s.repeat_penalty), (Some(1.0), Some(1), None, Some(2.0)));
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n".to_string();
        let (url, h) = serve_once("200 OK", "text/event-stream", sse.clone());
        let mut c = ChatClient::local(url.trim_end_matches("/v1").to_string(), Arc::new(AtomicBool::new(false)));
        c.sampling = Sampling::clamped(Some(0.9), Some(40), Some(0.05), Some(1.1));
        let _ = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {});
        let req = h.join().unwrap();
        assert!(req.contains("\"top_p\":0.9") && req.contains("\"top_k\":40") && req.contains("\"min_p\":0.05") && req.contains("\"repeat_penalty\":1.1"), "{req}");
        let (url, h) = serve_once("200 OK", "text/event-stream", sse);
        let mut c = ChatClient::cloud(&url, "k".into(), "m".into(), Arc::new(AtomicBool::new(false)));
        c.sampling = Sampling::clamped(Some(0.9), Some(40), Some(0.05), Some(1.1));
        let _ = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {});
        let req = h.join().unwrap();
        assert!(!req.contains("top_k") && !req.contains("min_p") && !req.contains("repeat_penalty"), "local-only fields must not reach a provider");
    }

    #[test]
    fn local_effort_reaches_the_template_and_a_cloud_provider_never_gets_it() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n".to_string();
        let (url, h) = serve_once("200 OK", "text/event-stream", sse.clone());
        let mut c = ChatClient::local(url.trim_end_matches("/v1").to_string(), Arc::new(AtomicBool::new(false)));
        c.effort = Some("high".into());
        let _ = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {});
        let req = h.join().unwrap();
        assert!(req.contains("\"reasoning_effort\":\"high\"") && !req.contains("enable_thinking"), "{req}");
        let (url, h) = serve_once("200 OK", "text/event-stream", sse.clone());
        let mut c = ChatClient::local(url.trim_end_matches("/v1").to_string(), Arc::new(AtomicBool::new(false)));
        c.effort = Some("loud".into());
        let _ = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {});
        assert!(!h.join().unwrap().contains("reasoning_effort"), "only low, medium or high are sent");
        let (url, h) = serve_once("200 OK", "text/event-stream", sse);
        let mut c = ChatClient::cloud(&url, "k".into(), "m".into(), Arc::new(AtomicBool::new(false)));
        c.effort = Some("high".into());
        let _ = c.complete(&[ChatMsg::new("user", "hi")], None, &mut |_| {});
        assert!(!h.join().unwrap().contains("reasoning_effort"));
    }

    #[test]
    fn cloud_client_uses_the_key_the_right_path_and_no_local_only_fields() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"hi from cloud\"}}]}\n\ndata: [DONE]\n\n".to_string();
        let (url, h) = serve_once("200 OK", "text/event-stream", sse);
        let mut c = ChatClient::cloud(&url, "sk-test-key-123".into(), "gpt-test".into(), Arc::new(AtomicBool::new(false)));
        c.thinking = Some(true); // must not be sent to a cloud provider
        let mut got = String::new();
        let r = c.complete(&[ChatMsg::new("user", "hello")], None, &mut |d| if let Delta::Text(t) = d { got.push_str(t) }).unwrap();
        assert_eq!(r.content, "hi from cloud");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /v1/chat/completions"), "{}", req.lines().next().unwrap_or(""));
        assert!(req.to_lowercase().contains("authorization: bearer sk-test-key-123"));
        assert!(req.contains("\"model\":\"gpt-test\""));
        assert!(!req.contains("chat_template_kwargs"), "local-only field must not leak to a provider");
    }

    #[test]
    fn cloud_errors_are_explained_in_plain_words() {
        for (status, want) in [("401 Unauthorized", "rejected the API key"), ("429 Too Many Requests", "rate limit"), ("404 Not Found", "model")] {
            let (url, h) = serve_once(status, "application/json", "{\"error\":{\"message\":\"nope\"}}".into());
            let mut c = ChatClient::cloud(&url, "sk-test-key-123".into(), "m".into(), Arc::new(AtomicBool::new(false)));
            let e = c.complete(&[ChatMsg::new("user", "x")], None, &mut |_| {}).unwrap_err();
            let _ = h.join();
            assert!(e.contains(want), "{status}: {e}");
            assert!(!e.contains("sk-test-key"), "the key must never appear in an error");
        }
    }

    #[test]
    fn user_pictures_become_image_parts() {
        let mut m = ChatMsg::new("user", "what is this?");
        m.images.push("data:image/jpeg;base64,AAAA".into());
        let j = messages_to_json(&[m]);
        assert_eq!(j[0]["content"][0]["text"], "what is this?");
        assert_eq!(j[0]["content"][1]["type"], "image_url");
        assert_eq!(j[0]["content"][1]["image_url"]["url"], "data:image/jpeg;base64,AAAA");
    }

    #[test]
    fn streams_text_and_usage() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
        let (r, shown) = run(sse);
        assert_eq!(r.content, "Hello");
        assert_eq!(shown, "Hello");
        assert_eq!(r.tokens, 2);
        assert!(r.tool_calls.is_empty());
    }

    #[test]
    fn assembles_a_streamed_tool_call() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"a.txt\\\"}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let (r, _) = run(sse);
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].name, "read_file");
        assert_eq!(r.tool_calls[0].args["path"], "a.txt");
    }

    #[test]
    fn bad_tool_arguments_stay_as_a_string_so_validation_reports_them() {
        let sse = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{oops\"}}]}}]}\n\ndata: [DONE]\n\n";
        let (r, _) = run(sse);
        assert!(r.tool_calls[0].args.is_string());
    }

    #[test]
    fn reasoning_is_streamed_separately_from_the_answer() {
        let sse = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"hmm\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";
        let mut think = String::new();
        let mut said = String::new();
        let r = parse_sse(Cursor::new(sse.to_string()), &mut |d| match d { Delta::Think(t) => think.push_str(t), Delta::Text(t) => said.push_str(t) }, &AtomicBool::new(false)).unwrap();
        assert_eq!((think.as_str(), said.as_str(), r.content.as_str()), ("hmm", "ok", "ok"), "reasoning never leaks into the stored answer");
    }

    #[test]
    fn benchmark_reads_the_engines_own_timings() {
        let v = json!({"timings": {"prompt_per_second": 210.5, "predicted_per_second": 38.25, "predicted_n": 80}});
        assert_eq!(parse_bench(&v).unwrap(), Bench { gen_tps: 38.25, prompt_tps: 210.5, gen_tokens: 80 });
        assert!(parse_bench(&json!({})).is_err());
        assert!(parse_bench(&json!({"timings": {"predicted_per_second": 0}})).is_err());
    }

    #[test]
    fn friendly_errors_tell_people_what_to_do() {
        assert!(friendly("engine returned 400: request (5000 tokens) exceeds the available context size (4096 tokens)").contains("too long"));
        assert!(friendly("could not reach the engine: Connection refused").contains("pick the model"));
        assert!(friendly("stream error: Error while decoding chunks").contains("stopped while answering"), "a killed engine mid-answer is explained");
        assert!(friendly("engine returned 503: Loading model").contains("still loading"));
        assert!(friendly("CUDA error: out of memory").contains("smaller model"));
        assert_eq!(friendly("something unusual"), "something unusual");
    }

    #[test]
    fn engine_error_in_stream_becomes_err() {
        let sse = "data: {\"error\":{\"message\":\"context full\"}}\n\n";
        let r = parse_sse(Cursor::new(sse.to_string()), &mut |_| {}, &AtomicBool::new(false));
        assert_eq!(r.unwrap_err(), "context full");
    }

    #[test]
    fn messages_serialise_tool_turns_the_openai_way() {
        let msgs = vec![
            ChatMsg::new("user", "hi"),
            ChatMsg { role: "assistant".into(), content: String::new(), tool_calls: vec![ToolCallReq { id: "c1".into(), name: "read_file".into(), args: json!({"path": "a"}) }], tool_call_id: None, images: vec![] },
            ChatMsg { role: "tool".into(), content: "text".into(), tool_calls: vec![], tool_call_id: Some("c1".into()), images: vec![] },
        ];
        let j = messages_to_json(&msgs);
        assert_eq!(j[1]["tool_calls"][0]["function"]["arguments"], "{\"path\":\"a\"}");
        assert_eq!(j[2]["tool_call_id"], "c1");
    }
}
