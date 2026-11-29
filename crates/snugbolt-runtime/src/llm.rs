//! OpenAI-compatible streaming chat client. The same code talks to the local `llama-server`
//! (default) and, later, to a cloud provider when the user adds their own API key.

use serde_json::{json, Value};
use snugbolt_core::agent::{ChatMsg, Delta, Llm, LlmReply, ToolCallReq};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct ChatClient {
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub temperature: f32,
    pub cancel: Arc<AtomicBool>,
    /// `Some(false)` asks reasoning models not to think; `Some(true)` asks them to; `None` = model default.
    pub thinking: Option<bool>,
}

impl ChatClient {
    pub fn local(base_url: String, cancel: Arc<AtomicBool>) -> Self {
        Self { base_url, api_key: None, model: "local".into(), temperature: 0.7, cancel, thinking: None }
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
        "This conversation is too long for the model's context window. Start a new chat, or raise Context length in Settings > Models & Engine and reload the model.".into()
    } else if m.contains("could not reach the engine") || m.contains("connection refused") || m.contains("connection reset") || m.contains("broken pipe") {
        "The local engine stopped responding. Pick the model again in the model menu to reload it.".into()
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
        if let Some(on) = self.thinking {
            // Chat templates of reasoning models (Qwen3 and others) read this switch; others ignore it.
            body["chat_template_kwargs"] = json!({ "enable_thinking": on });
        }
        // The local engine must never be reached through a proxy; cloud providers may be.
        let agent = if crate::is_local_url(&self.base_url) { crate::http_local() } else { crate::http() };
        let mut req = agent.post(&format!("{}/v1/chat/completions", self.base_url)).set("Content-Type", "application/json");
        if let Some(k) = &self.api_key {
            req = req.set("Authorization", &format!("Bearer {k}"));
        }
        let resp = match req.send_json(body) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let text = r.into_string().unwrap_or_default();
                let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(String::from)).unwrap_or(text);
                return Err(format!("engine returned {code}: {}", msg.chars().take(300).collect::<String>()));
            }
            Err(e) => return Err(format!("could not reach the engine: {e}")),
        };
        parse_sse(BufReader::new(resp.into_reader()), on_delta, &self.cancel)
    }
}

/// Parse an OpenAI-style SSE stream into a reply. Reasoning (`reasoning_content`) is passed on as `Delta::Think`.
pub fn parse_sse<R: BufRead>(reader: R, on_delta: &mut dyn FnMut(Delta), cancel: &AtomicBool) -> Result<LlmReply, String> {
    let mut content = String::new();
    let mut calls: Vec<(String, String, String)> = Vec::new(); // id, name, args
    let mut tokens = 0u32;
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            break; // dropping the connection stops generation in llama-server
        }
        let line = line.map_err(|e| format!("stream error: {e}"))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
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
        let Some(delta) = v.pointer("/choices/0/delta") else { continue };
        if let Some(t) = delta.get("content").and_then(Value::as_str) {
            if !t.is_empty() {
                content.push_str(t);
                on_delta(Delta::Text(t));
            }
        }
        if let Some(t) = delta.get("reasoning_content").and_then(Value::as_str) {
            if !t.is_empty() {
                on_delta(Delta::Think(t));
            }
        }
        if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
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
    Ok(LlmReply { content, tool_calls, tokens })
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
        assert!(friendly("could not reach the engine: Connection refused").contains("Pick the model again"));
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
