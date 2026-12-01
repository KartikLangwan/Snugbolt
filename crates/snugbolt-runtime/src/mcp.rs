//! MCP (Model Context Protocol) client: lets the user add tool servers (file systems, GitHub, databases...)
//! that the model can call. Two transports: a local program speaking JSON-RPC over stdin/stdout, and a
//! remote HTTP endpoint ("streamable HTTP"). The app never starts a server the user did not add and enable.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ServerConfig {
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    /// "stdio" or "http".
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Skip the approval prompt for this server's tools (except in Plan mode).
    #[serde(default)]
    pub trusted: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// Letters, digits, `_` and `-` only: the form models accept as a function name.
pub fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    t.trim_matches('_').chars().take(24).collect()
}

/// The name the model sees: `mcp_<server>_<tool>` (at most 64 characters).
pub fn model_name(server: &str, tool: &str) -> String {
    let n = format!("mcp_{}_{}", sanitize(server), sanitize(tool));
    n.chars().take(64).collect()
}

enum Transport {
    Stdio { child: Child, stdin: ChildStdin, rx: Receiver<Value> },
    Http { url: String, headers: BTreeMap<String, String>, session: Option<String> },
}

pub struct McpClient {
    pub name: String,
    t: Transport,
    next_id: u64,
    pub tools: Vec<McpTool>,
}

const INIT_TIMEOUT: Duration = Duration::from_secs(60); // first run of `npx` may download the server

impl McpClient {
    pub fn connect(cfg: &ServerConfig) -> Result<McpClient, String> {
        let t = if cfg.kind == "http" { connect_http(cfg)? } else { connect_stdio(cfg)? };
        let mut c = McpClient { name: cfg.name.clone(), t, next_id: 0, tools: vec![] };
        c.request("initialize", json!({"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "snugbolt", "version": env!("CARGO_PKG_VERSION")}}), INIT_TIMEOUT)
            .map_err(|e| format!("could not start \"{}\": {e}", cfg.name))?;
        c.notify("notifications/initialized", json!({}))?;
        c.tools = c.list_tools()?;
        Ok(c)
    }

    fn list_tools(&mut self) -> Result<Vec<McpTool>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..10 {
            let params = cursor.as_ref().map(|c| json!({"cursor": c})).unwrap_or_else(|| json!({}));
            let r = self.request("tools/list", params, Duration::from_secs(30))?;
            for t in r.get("tools").and_then(Value::as_array).cloned().unwrap_or_default() {
                let Some(name) = t.get("name").and_then(Value::as_str) else { continue };
                out.push(McpTool { name: name.to_string(), description: t.get("description").and_then(Value::as_str).unwrap_or("").to_string(), schema: t.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}})) });
            }
            cursor = r.get("nextCursor").and_then(Value::as_str).map(String::from);
            if cursor.is_none() { break; }
        }
        Ok(out)
    }

    /// Call a tool and return its text. Server-reported tool errors come back as `Err`.
    pub fn call(&mut self, tool: &str, args: &Value, timeout: Duration) -> Result<String, String> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": if args.is_null() { json!({}) } else { args.clone() }}), timeout)?;
        let mut text = String::new();
        for item in r.get("content").and_then(Value::as_array).cloned().unwrap_or_default() {
            match item.get("type").and_then(Value::as_str) {
                Some("text") => { text.push_str(item.get("text").and_then(Value::as_str).unwrap_or("")); text.push('\n'); }
                Some("image") => text.push_str("[image result not shown]\n"),
                Some("resource") => text.push_str(item.pointer("/resource/text").and_then(Value::as_str).unwrap_or("[resource]")),
                _ => {}
            }
        }
        if text.trim().is_empty() { if let Some(s) = r.get("structuredContent") { text = s.to_string(); } }
        let text = text.trim().to_string();
        if r.get("isError").and_then(Value::as_bool).unwrap_or(false) { Err(if text.is_empty() { "the tool reported an error".into() } else { text }) } else { Ok(text) }
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        match &mut self.t {
            Transport::Stdio { stdin, .. } => write_line(stdin, &msg),
            Transport::Http { .. } => { let _ = http_post(&mut self.t, &msg, Duration::from_secs(10), None); Ok(()) }
        }
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let resp = match &mut self.t {
            Transport::Stdio { child, stdin, rx } => {
                write_line(stdin, &msg)?;
                let deadline = Instant::now() + timeout;
                loop {
                    let left = deadline.saturating_duration_since(Instant::now());
                    match rx.recv_timeout(left) {
                        Ok(v) => {
                            if v.get("id") == Some(&json!(id)) && (v.get("result").is_some() || v.get("error").is_some()) { break v; }
                            // Requests from the server: answer "ping", refuse the rest politely.
                            if let (Some(m), Some(sid)) = (v.get("method").and_then(Value::as_str), v.get("id")) {
                                let reply = if m == "ping" { json!({"jsonrpc": "2.0", "id": sid, "result": {}}) } else { json!({"jsonrpc": "2.0", "id": sid, "error": {"code": -32601, "message": "not supported by this client"}}) };
                                let _ = write_line(stdin, &reply);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => return Err(format!("{method} timed out after {}s", timeout.as_secs())),
                        Err(RecvTimeoutError::Disconnected) => {
                            let _ = child.try_wait();
                            return Err("the server stopped (check its command in Settings)".into());
                        }
                    }
                }
            }
            Transport::Http { .. } => http_post(&mut self.t, &msg, timeout, Some(id))?,
        };
        if let Some(e) = resp.get("error") {
            return Err(e.get("message").and_then(Value::as_str).unwrap_or("error").to_string());
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    }

    pub fn is_alive(&mut self) -> bool {
        match &mut self.t {
            Transport::Stdio { child, .. } => matches!(child.try_wait(), Ok(None)),
            Transport::Http { .. } => true,
        }
    }

    pub fn stop(&mut self) {
        if let Transport::Stdio { child, .. } = &mut self.t {
            let pid = child.id();
            crate::process::kill_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for McpClient {
    fn drop(&mut self) { self.stop(); }
}

fn write_line(stdin: &mut ChildStdin, v: &Value) -> Result<(), String> {
    let mut s = v.to_string();
    s.push('\n');
    stdin.write_all(s.as_bytes()).and_then(|_| stdin.flush()).map_err(|_| "the server is not running".to_string())
}

fn connect_stdio(cfg: &ServerConfig) -> Result<Transport, String> {
    if cfg.command.trim().is_empty() { return Err("no command set".into()); }
    let mut cmd;
    #[cfg(windows)]
    {
        // `npx`, `uvx` and friends are .cmd scripts on Windows; cmd.exe finds and runs them.
        use std::os::windows::process::CommandExt;
        cmd = Command::new("cmd");
        cmd.arg("/C").arg(&cfg.command).args(&cfg.args).creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args);
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.envs(&cfg.env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| format!("could not run \"{}\": {e}", cfg.command))?;
    #[cfg(windows)]
    crate::engine::job::assign(&child);
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                if tx.send(v).is_err() { break; }
            }
        }
    });
    Ok(Transport::Stdio { child, stdin, rx })
}

fn connect_http(cfg: &ServerConfig) -> Result<Transport, String> {
    let url = cfg.url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) { return Err("the address must start with https:// (or http://)".into()); }
    Ok(Transport::Http { url: url.to_string(), headers: cfg.headers.clone(), session: None })
}

fn http_post(t: &mut Transport, msg: &Value, timeout: Duration, want_id: Option<u64>) -> Result<Value, String> {
    let Transport::Http { url, headers, session } = t else { return Err("not http".into()) };
    crate::netlog::record("MCP server", url);
    let agent = if crate::is_local_url(url) { crate::http_local() } else { crate::http() };
    let mut req = agent.post(url).timeout(timeout).set("Content-Type", "application/json").set("Accept", "application/json, text/event-stream").set("MCP-Protocol-Version", PROTOCOL_VERSION);
    for (k, v) in headers.iter() { req = req.set(k, v); }
    if let Some(s) = session.as_ref() { req = req.set("Mcp-Session-Id", s); }
    let resp = match req.send_json(msg.clone()) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => return Err(format!("server answered {code}: {}", r.into_string().unwrap_or_default().chars().take(200).collect::<String>())),
        Err(e) => return Err(format!("could not reach the server: {e}")),
    };
    if let Some(s) = resp.header("Mcp-Session-Id") { *session = Some(s.to_string()); }
    let Some(id) = want_id else { return Ok(Value::Null) };
    let ctype = resp.header("Content-Type").unwrap_or("").to_lowercase();
    if ctype.contains("text/event-stream") {
        for line in BufReader::new(resp.into_reader()).lines().map_while(Result::ok) {
            if let Some(d) = line.strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(d.trim()) {
                    if v.get("id") == Some(&json!(id)) { return Ok(v); }
                }
            }
        }
        Err("the server closed the stream without an answer".into())
    } else {
        resp.into_json::<Value>().map_err(|e| format!("bad answer from the server: {e}"))
    }
}

/// Stored list of servers (`mcp.json` in the data folder).
pub fn parse_config(text: &str) -> Vec<ServerConfig> {
    serde_json::from_str::<Vec<ServerConfig>>(text).unwrap_or_default()
}

/// Check a server entry before saving it. Returns a message for the user.
pub fn validate_config(c: &ServerConfig) -> Result<(), String> {
    if c.name.trim().is_empty() || sanitize(&c.name).is_empty() { return Err("Give the server a name (letters and numbers).".into()); }
    match c.kind.as_str() {
        "http" => { if !(c.url.starts_with("https://") || c.url.starts_with("http://")) { return Err("The address must start with https://".into()); } }
        "stdio" => { if c.command.trim().is_empty() { return Err("Enter the command that starts the server, for example npx.".into()); } }
        _ => return Err("Choose a type: program on this PC, or web address.".into()),
    }
    Ok(())
}

/// Parse a pasted config in the format Claude Desktop and other apps use:
/// `{"mcpServers": {"name": {"command": "npx", "args": [...], "env": {...}}, "web": {"url": "https://..."}}}`.
pub fn import_json(text: &str) -> Result<Vec<ServerConfig>, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "That is not valid JSON.".to_string())?;
    let servers = v.get("mcpServers").or_else(|| v.get("servers")).unwrap_or(&v).as_object().ok_or("Expected an object with \"mcpServers\".")?;
    let mut out = Vec::new();
    for (name, s) in servers {
        let strs = |k: &str| s.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
        let map = |k: &str| -> BTreeMap<String, String> { s.get(k).and_then(Value::as_object).map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default() };
        let url = s.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let c = ServerConfig { name: name.clone(), enabled: false, kind: if url.is_empty() { "stdio".into() } else { "http".into() }, command: s.get("command").and_then(Value::as_str).unwrap_or("").to_string(), args: strs("args"), env: map("env"), url, headers: map("headers"), trusted: false };
        if validate_config(&c).is_ok() { out.push(c); }
    }
    if out.is_empty() { return Err("No usable servers found in that text.".into()); }
    Ok(out)
}

/// What `mcp.json` holds instead of an environment value or header (they are often API keys): the value itself is in the
/// OS keychain. The UI only ever sees this marker too, and sends it back for "unchanged".
pub const SECRET_MARK: &str = "\u{2022}saved-in-keychain";

fn secret_id(server: &str, kind: &str, key: &str) -> String {
    format!("mcp:{}:{kind}:{key}", sanitize(server))
}

fn secret_maps(c: &ServerConfig) -> [(&'static str, &BTreeMap<String, String>); 2] { [("env", &c.env), ("header", &c.headers)] }

/// Values in `new` go to the keychain and are replaced by the marker (a marker keeps what is stored). Secrets of entries that
/// are gone from `new` (compared with `old`) are removed from the keychain. Returns the list to write to `mcp.json`.
pub fn store_secrets(new: &[ServerConfig], old: &[ServerConfig], store: &dyn crate::secrets::SecretStore) -> Result<Vec<ServerConfig>, String> {
    let mut out = new.to_vec();
    for c in out.iter_mut() {
        let name = c.name.clone();
        for (kind, map) in [("env", &mut c.env), ("header", &mut c.headers)] {
            for (k, v) in map.iter_mut() {
                if v.is_empty() || v == SECRET_MARK { continue; }
                store.set(&secret_id(&name, kind, k), v)?;
                *v = SECRET_MARK.to_string();
            }
        }
    }
    for o in old {
        for (kind, map) in secret_maps(o) {
            for k in map.keys() {
                let still = out.iter().any(|n| n.name == o.name && secret_maps(n).iter().any(|(nk, nm)| *nk == kind && nm.contains_key(k)));
                if !still { let _ = store.delete(&secret_id(&o.name, kind, k)); }
            }
        }
    }
    Ok(out)
}

/// The real values, for starting the servers (a marker becomes the stored value, or empty if it is missing).
pub fn load_secrets(mut cfgs: Vec<ServerConfig>, store: &dyn crate::secrets::SecretStore) -> Vec<ServerConfig> {
    for c in cfgs.iter_mut() {
        let name = c.name.clone();
        for (kind, map) in [("env", &mut c.env), ("header", &mut c.headers)] {
            for (k, v) in map.iter_mut() {
                if v == SECRET_MARK { *v = store.get(&secret_id(&name, kind, k)).ok().flatten().unwrap_or_default(); }
            }
        }
    }
    cfgs
}

/// The list as the UI may see it: every non-empty value is the marker.
pub fn mask_secrets(mut cfgs: Vec<ServerConfig>) -> Vec<ServerConfig> {
    for c in cfgs.iter_mut() {
        for map in [&mut c.env, &mut c.headers] { for v in map.values_mut() { if !v.is_empty() { *v = SECRET_MARK.to_string(); } } }
    }
    cfgs
}

/// `mcp.json` from an older version still holds values in plain text.
pub fn has_plain_secrets(cfgs: &[ServerConfig]) -> bool {
    cfgs.iter().any(|c| secret_maps(c).iter().any(|(_, m)| m.values().any(|v| !v.is_empty() && v != SECRET_MARK)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn env_values_and_headers_live_in_the_keychain_not_in_the_file() {
        let store = crate::secrets::MemoryStore::default();
        let mut c = ServerConfig { name: "gh".into(), enabled: true, kind: "stdio".into(), command: "x".into(), args: vec![], env: BTreeMap::new(), url: String::new(), headers: BTreeMap::new(), trusted: false };
        c.env.insert("GITHUB_TOKEN".into(), "ghp_secret123".into());
        c.headers.insert("Authorization".into(), "Bearer abc".into());
        let saved = store_secrets(std::slice::from_ref(&c), &[], &store).unwrap();
        let file = serde_json::to_string(&saved).unwrap();
        assert!(!file.contains("ghp_secret123") && !file.contains("Bearer abc"), "{file}");
        assert!(!has_plain_secrets(&saved) && has_plain_secrets(std::slice::from_ref(&c)));
        assert_eq!(load_secrets(saved.clone(), &store)[0].env["GITHUB_TOKEN"], "ghp_secret123");
        assert_eq!(mask_secrets(load_secrets(saved.clone(), &store))[0].env["GITHUB_TOKEN"], SECRET_MARK, "the UI never gets the value");
        // Saving the masked list again (e.g. after switching the server off) keeps the value.
        let again = store_secrets(&mask_secrets(saved.clone()), &saved, &store).unwrap();
        assert_eq!(load_secrets(again.clone(), &store)[0].headers["Authorization"], "Bearer abc");
        // Removing the server removes its secrets.
        store_secrets(&[], &again, &store).unwrap();
        assert_eq!(load_secrets(again, &store)[0].env["GITHUB_TOKEN"], "");
    }

    use super::*;

    #[test]
    fn names_are_safe_for_the_model() {
        assert_eq!(sanitize("My Files!"), "My_Files");
        assert_eq!(model_name("my files", "read.file"), "mcp_my_files_read_file");
        assert!(model_name(&"x".repeat(100), &"y".repeat(100)).len() <= 64);
    }

    #[test]
    fn imports_the_common_config_format() {
        let j = r#"{"mcpServers":{"files":{"command":"npx","args":["-y","@modelcontextprotocol/server-filesystem","/tmp"],"env":{"A":"1"}},"web":{"url":"https://example.com/mcp","headers":{"Authorization":"Bearer x"}},"bad":{}}}"#;
        let v = import_json(j).unwrap();
        assert_eq!(v.len(), 2, "entries with nothing to run are skipped");
        let f = v.iter().find(|c| c.name == "files").unwrap();
        assert_eq!((f.kind.as_str(), f.command.as_str(), f.args.len(), f.env["A"].as_str(), f.enabled), ("stdio", "npx", 3, "1", false));
        assert_eq!(v.iter().find(|c| c.name == "web").unwrap().kind, "http");
        assert!(import_json("nope").is_err() && import_json("{}").is_err());
    }

    #[test]
    fn config_validation_messages() {
        let ok = ServerConfig { name: "a".into(), kind: "stdio".into(), command: "npx".into(), ..Default::default() };
        assert!(validate_config(&ok).is_ok());
        assert!(validate_config(&ServerConfig { name: "".into(), ..ok.clone() }).is_err());
        assert!(validate_config(&ServerConfig { command: " ".into(), ..ok.clone() }).is_err());
        assert!(validate_config(&ServerConfig { kind: "http".into(), url: "ftp://x".into(), ..ok.clone() }).is_err());
        assert!(validate_config(&ServerConfig { kind: "?".into(), ..ok }).is_err());
    }

    /// A tiny MCP server written in Python for the tests (stdio, newline-delimited JSON-RPC).
    const MOCK: &str = r#"
import sys, json
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m or "id" not in m: continue  # replies from the client and notifications
    method, i = m["method"], m["id"]
    if method == "initialize":
        send({"jsonrpc":"2.0","id":i,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"mock","version":"1"}}})
    elif method == "tools/list":
        if m.get("params",{}).get("cursor") == "p2":
            send({"jsonrpc":"2.0","id":i,"result":{"tools":[{"name":"fail","description":"always fails","inputSchema":{"type":"object","properties":{}}}]}})
        else:
            send({"jsonrpc":"2.0","id":i,"result":{"nextCursor":"p2","tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}}]}})
    elif method == "tools/call":
        n = m["params"]["name"]; a = m["params"]["arguments"]
        send({"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info"}})
        send({"jsonrpc":"2.0","id":99,"method":"ping"})
        if n == "echo": send({"jsonrpc":"2.0","id":i,"result":{"content":[{"type":"text","text":"echo: " + a["text"]}]}})
        elif n == "fail": send({"jsonrpc":"2.0","id":i,"result":{"isError":True,"content":[{"type":"text","text":"boom"}]}})
        elif n == "slow":
            import time; time.sleep(5)
    else:
        send({"jsonrpc":"2.0","id":i,"error":{"code":-32601,"message":"nope"}})
"#;

    fn python() -> Option<&'static str> {
        ["python3", "python"].into_iter().find(|p| Command::new(p).arg("--version").output().map(|o| o.status.success()).unwrap_or(false))
    }

    fn mock_cfg(dir: &std::path::Path, py: &str) -> ServerConfig {
        let f = dir.join("mock.py");
        std::fs::write(&f, MOCK).unwrap();
        ServerConfig { name: "mock".into(), enabled: true, kind: "stdio".into(), command: py.into(), args: vec![f.to_string_lossy().into_owned()], ..Default::default() }
    }

    #[test]
    fn stdio_server_lists_pages_and_calls_tools() {
        let Some(py) = python() else { eprintln!("skipped: no python"); return };
        let d = tempfile::tempdir().unwrap();
        let mut c = McpClient::connect(&mock_cfg(d.path(), py)).unwrap();
        assert_eq!(c.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), vec!["echo", "fail"], "both pages of the tool list are read");
        assert_eq!(c.call("echo", &json!({"text": "hi"}), Duration::from_secs(10)).unwrap(), "echo: hi");
        assert_eq!(c.call("fail", &json!({}), Duration::from_secs(10)).unwrap_err(), "boom", "tool errors come back as errors");
        assert!(c.is_alive());
        c.stop();
        assert!(!c.is_alive());
    }

    #[test]
    fn slow_tool_times_out_without_hanging_and_dead_server_reports_clearly() {
        let Some(py) = python() else { return };
        let d = tempfile::tempdir().unwrap();
        let mut c = McpClient::connect(&mock_cfg(d.path(), py)).unwrap();
        let t0 = Instant::now();
        let e = c.call("slow", &json!({}), Duration::from_millis(600)).unwrap_err();
        assert!(e.contains("timed out") && t0.elapsed() < Duration::from_secs(4), "{e}");
        c.stop();
        let e2 = c.call("echo", &json!({"text": "x"}), Duration::from_secs(2)).unwrap_err();
        assert!(e2.contains("not running") || e2.contains("stopped"), "{e2}");
    }

    #[test]
    fn missing_program_is_a_clear_error() {
        let cfg = ServerConfig { name: "x".into(), kind: "stdio".into(), command: "definitely-not-a-real-program-xyz".into(), ..Default::default() };
        let e = McpClient::connect(&cfg).err().unwrap();
        assert!(e.contains("could not"), "{e}");
    }

    #[test]
    fn http_server_json_and_event_stream_answers() {
        use std::io::Read;
        use std::net::TcpListener;
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten().take(8) {
                let mut s = s;
                // Read the whole request: headers, then Content-Length bytes of body.
                let mut data = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    data.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&data).to_string();
                    if let Some(i) = text.find("\r\n\r\n") {
                        let len = text[..i].to_lowercase().split("content-length:").nth(1).and_then(|r| r.lines().next()).and_then(|l| l.trim().parse::<usize>().ok()).unwrap_or(0);
                        if data.len() >= i + 4 + len { break; }
                    }
                    if n == 0 { break; }
                }
                let req = String::from_utf8_lossy(&data).to_string();
                let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
                let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                let id = v.get("id").cloned();
                let method = v.get("method").and_then(Value::as_str).unwrap_or("").to_string();
                let (ctype, out) = match (method.as_str(), id) {
                    ("initialize", Some(id)) => ("application/json", json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":PROTOCOL_VERSION}}).to_string()),
                    ("tools/list", Some(id)) => ("text/event-stream", format!("event: message\ndata: {}\n\n", json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"ping","description":"p","inputSchema":{"type":"object"}}]}}))),
                    ("tools/call", Some(id)) => ("application/json", json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"pong"}]}}).to_string()),
                    _ => ("application/json", "{}".to_string()),
                };
                let head = if method.starts_with("notifications/") { "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string() } else { format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nMcp-Session-Id: s1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()) };
                let _ = s.write_all(head.as_bytes());
            }
        });
        let cfg = ServerConfig { name: "web".into(), kind: "http".into(), url: format!("http://127.0.0.1:{port}/mcp"), enabled: true, ..Default::default() };
        let mut c = McpClient::connect(&cfg).unwrap();
        assert_eq!(c.tools[0].name, "ping");
        assert_eq!(c.call("ping", &json!({}), Duration::from_secs(5)).unwrap(), "pong");
    }
}
