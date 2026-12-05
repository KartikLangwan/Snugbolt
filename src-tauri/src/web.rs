//! Browser access (off by default): the app serves its own UI and a small API on http://127.0.0.1:<port>,
//! the way Ollama serves on 11434, so Snugbolt can be used from a browser on this PC, or (only when the
//! user allows it) from a phone or another PC at home.
//!
//! Safety:
//! - Listens on 127.0.0.1 only, unless "allow other devices on my network" is switched on.
//! - Every API call needs the secret token from the address Snugbolt shows (a web page from another site
//!   cannot read it), and a request with a foreign Origin header is refused.
//! - Only chat is offered: commands that touch files, folders, the terminal, keys or settings files of the
//!   desktop app are not reachable from the browser, and messages always run in Chat mode (no file or
//!   shell tools).

use crate::host::AppState;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use tauri::{ipc::Channel, AppHandle, Manager};

pub struct WebServer {
    pub port: u16,
    pub lan: bool,
    pub token: String,
    server: Arc<tiny_http::Server>,
    stopped: Arc<AtomicBool>,
}

impl WebServer {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.server.unblock();
    }
}

impl Drop for WebServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A random token (192 bits) from the operating system's random source.
pub fn new_token() -> String {
    let mut b = [0u8; 24];
    if getrandom::getrandom(&mut b).is_err() {
        // No OS randomness (should never happen): fall back to std's randomly keyed hasher, mixed with the time.
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in b.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// At most this many requests are handled at once; more get "busy" (a flood from the network cannot exhaust the PC).
const MAX_ACTIVE: usize = 32;

pub fn start(app: AppHandle, port: u16, lan: bool) -> Result<WebServer, String> {
    let addr = if lan { "0.0.0.0" } else { "127.0.0.1" };
    // A server that was just stopped may hold the port for a moment: try again briefly.
    let mut last = String::new();
    let mut bound = None;
    for _ in 0..20 {
        match tiny_http::Server::http((addr, port)) {
            Ok(s) => { bound = Some(s); break; }
            Err(e) => { last = e.to_string(); std::thread::sleep(std::time::Duration::from_millis(100)); }
        }
    }
    let server = Arc::new(bound.ok_or_else(|| format!("Could not open port {port}: {last}. Choose another port."))?);
    let token = new_token();
    let stopped = Arc::new(AtomicBool::new(false));
    {
        let (server, token, stopped) = (server.clone(), token.clone(), stopped.clone());
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        std::thread::spawn(move || {
            for req in server.incoming_requests() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                if active.load(Ordering::SeqCst) >= MAX_ACTIVE {
                    let _ = req.respond(tiny_http::Response::from_string("busy").with_status_code(503));
                    continue;
                }
                active.fetch_add(1, Ordering::SeqCst);
                let (app, token, active) = (app.clone(), token.clone(), active.clone());
                std::thread::spawn(move || {
                    struct Done(Arc<std::sync::atomic::AtomicUsize>);
                    impl Drop for Done { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::SeqCst); } }
                    let _done = Done(active);
                    handle(app, req, &token)
                });
            }
        });
    }
    snugbolt_runtime::applog::info(&format!("browser access on {addr}:{port}"));
    // Development builds only: the full address, so automated tests can open it. Never in a release build.
    #[cfg(debug_assertions)]
    snugbolt_runtime::applog::info(&format!("dev: browser access address http://127.0.0.1:{port}/?token={token}"));
    Ok(WebServer { port, lan, token, server, stopped })
}

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn security_headers() -> Vec<tiny_http::Header> {
    vec![
        header("X-Frame-Options", "DENY"),
        header("X-Content-Type-Options", "nosniff"),
        header("Referrer-Policy", "no-referrer"),
        header("Content-Security-Policy", "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'"),
        header("Cache-Control", "no-store"),
        // One request per connection: simple and robust (a reused connection could wait behind another).
        header("Connection", "close"),
    ]
}

fn respond_json(req: tiny_http::Request, status: u16, v: &Value) {
    let mut r = tiny_http::Response::from_string(v.to_string()).with_status_code(status).with_header(header("Content-Type", "application/json"));
    for h in security_headers() {
        r.add_header(h);
    }
    let _ = req.respond(r);
}

/// Constant-time comparison, so the token cannot be guessed byte by byte from response times.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn authorized(token: &str, given: Option<&str>, origin: Option<&str>, host: Option<&str>) -> bool {
    let token_ok = given.map(|g| same(g, token)).unwrap_or(false);
    // Browsers send Origin on cross-site requests; it must be this server itself.
    let origin_ok = match (origin, host) {
        (None, _) => true,
        (Some(o), Some(h)) => o == format!("http://{h}"),
        (Some(_), None) => false,
    };
    token_ok && origin_ok
}

fn handle(app: AppHandle, mut req: tiny_http::Request, token: &str) {
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("/").to_string();
    if !path.starts_with("/api/") {
        return serve_asset(&app, req, &path);
    }
    let get = |n: &'static str| req.headers().iter().find(|h| h.field.equiv(n)).map(|h| h.value.as_str().to_string());
    let (given, origin, host) = (get("X-Snugbolt-Token"), get("Origin"), get("Host"));
    if !authorized(token, given.as_deref(), origin.as_deref(), host.as_deref()) {
        return respond_json(req, 401, &json!({"error": "Open Snugbolt with the address shown in the app (it contains the access token)."}));
    }
    if *req.method() != tiny_http::Method::Post {
        return respond_json(req, 405, &json!({"error": "POST only"}));
    }
    let mut body = String::new();
    if req.as_reader().take(8_000_000).read_to_string(&mut body).is_err() { // a picture is at most 3 MB (4 MB as base64)
        return respond_json(req, 400, &json!({"error": "bad request"}));
    }
    let v: Value = match serde_json::from_str(&body) { Ok(v) => v, Err(_) => return respond_json(req, 400, &json!({"error": "bad JSON"})) };
    let cmd = v["cmd"].as_str().unwrap_or("").to_string();
    let args = v.get("args").cloned().unwrap_or(json!({}));
    match path.as_str() {
        "/api/invoke" => match dispatch(&app, &cmd, &args) {
            Ok(data) => respond_json(req, 200, &json!({"ok": true, "data": data})),
            Err(e) => respond_json(req, 200, &json!({"ok": false, "error": e})),
        },
        "/api/stream" => stream(app, req, cmd, args),
        _ => respond_json(req, 404, &json!({"error": "not found"})),
    }
}

fn serve_asset(app: &AppHandle, req: tiny_http::Request, path: &str) {
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() || !rel.contains('.') { "index.html" } else { rel };
    let Some(asset) = app.asset_resolver().get(rel.to_string()) else {
        let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404));
        return;
    };
    let mut bytes = asset.bytes;
    if rel == "index.html" {
        // Tells the page it runs in a browser served by Snugbolt (not in the desktop window).
        let html = String::from_utf8_lossy(&bytes).replacen("<head>", "<head><script>window.__SNUGBOLT_WEB__=1</script>", 1);
        bytes = html.into_bytes();
    }
    let mut r = tiny_http::Response::from_data(bytes).with_header(header("Content-Type", &asset.mime_type));
    for h in security_headers() {
        r.add_header(h);
    }
    let _ = req.respond(r);
}

fn stream(app: AppHandle, req: tiny_http::Request, cmd: String, args: Value) {
    let _ = APP_FOR_CANCEL.set(app.clone());
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let ev_tx = tx.clone();
    let channel: Channel<Value> = Channel::new(move |body| {
        if let tauri::ipc::InvokeResponseBody::Json(s) = body {
            let _ = ev_tx.send(format!("data: {s}\n\n").into_bytes());
        }
        Ok(())
    });
    std::thread::spawn(move || {
        let st = app.state::<AppState>();
        let result: Result<Value, String> = match cmd.as_str() {
            "chat_send" => {
                let opts = restrict_send_opts(args.get("opts").cloned().unwrap_or(json!({})));
                match serde_json::from_value::<crate::SendOpts>(opts) {
                    Ok(mut o) => { o.no_external = true; crate::chat_send(app.clone(), o, typed(channel)).map(|_| Value::Null) }
                    Err(e) => Err(format!("bad message: {e}")),
                }
            }
            "self_test" => crate::self_test(st, args["quick"].as_bool(), typed(channel)).map(|_| Value::Null),
            _ => Err("not available in the browser".into()),
        };
        let end = match result { Ok(v) => json!({"ok": true, "data": v}), Err(e) => json!({"ok": false, "error": e}) };
        let _ = tx.send(format!("event: end\ndata: {end}\n\n").into_bytes());
    });
    // Written straight to the connection and flushed after every event: a buffered response would hold
    // the words back until the answer is finished.
    let mut w = req.into_writer();
    let mut head = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n");
    for h in security_headers() { head.push_str(&format!("{}: {}\r\n", h.field, h.value)); }
    head.push_str("\r\n");
    if w.write_all(head.as_bytes()).and_then(|_| w.flush()).is_err() { return; }
    for chunk in rx {
        let last = chunk.starts_with(b"event: end");
        if w.write_all(&chunk).and_then(|_| w.flush()).is_err() {
            // The browser tab went away: stop the answer instead of computing it for nobody.
            if let Some(st) = APP_FOR_CANCEL.get() { st.state::<AppState>().cancel.store(true, Ordering::Relaxed); }
            break;
        }
        // The command has finished: close now (a copy of the event sender may still be alive elsewhere).
        if last { break; }
    }
}

/// What a message from the browser may use, whatever the page sent: Chat mode, ask before anything that acts, no AI browser,
/// no helper or summary model files of its choosing. MCP servers are switched off for it separately (`no_external`).
pub fn restrict_send_opts(mut opts: Value) -> Value {
    if !opts.is_object() { opts = json!({}); }
    opts["mode"] = json!("chat"); // the browser never gets file or shell tools
    opts["posture"] = json!("ask");
    opts["browser"] = json!(false);
    opts["browserWindow"] = json!(false);
    opts["helperModel"] = Value::Null;
    opts["compactModel"] = Value::Null;
    opts["projectInstructions"] = json!(false);
    opts
}

/// Settings the browser may not change: they decide what the desktop app is allowed to do (permissions, tools, model files,
/// browser access itself, start-up) or what every desktop chat is told (instructions, personas, memory).
pub const DESKTOP_ONLY_SETTINGS: &[&str] = &[
    "posture", "cmdTimeout", "maxSteps", "aiBrowser", "browserWindow", "helperModel", "helperOn", "compactModel", "projectInstructions",
    "activeProject", "customInstructions", "personas", "activePersona", "memoryOn", "memory", "goals", "cloudWarn", "webAccess", "webPort",
    "webLan", "startup", "tray", "closeToTray", "closeAction", "updateCheck", "thermalGuard", "thermalGpu", "thermalCpu", "gpuLimit", "cpuLimit", "hfToken",
    "autoload", "idleUnload", "threads", "flash", "kvQuant", "interpreter",
];

/// The settings file after a write from the browser: its changes, except that desktop-only settings keep their current values.
pub fn merge_web_settings(current: Option<&str>, incoming: &str) -> Result<String, String> {
    let mut v: Value = serde_json::from_str(incoming).map_err(|_| "invalid settings".to_string())?;
    let cur: Value = current.and_then(|c| serde_json::from_str(c).ok()).filter(Value::is_object).unwrap_or(json!({}));
    let obj = v.as_object_mut().ok_or("invalid settings")?;
    for k in DESKTOP_ONLY_SETTINGS {
        match cur.get(*k) { Some(old) => { obj.insert((*k).to_string(), old.clone()); } None => { obj.remove(*k); } }
    }
    Ok(v.to_string())
}

static APP_FOR_CANCEL: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

/// The typed channel a command expects, forwarding to the untyped one that writes events.
fn typed<T: serde::Serialize + Clone>(c: Channel<Value>) -> Channel<T> {
    Channel::new(move |body| {
        if let tauri::ipc::InvokeResponseBody::Json(s) = body {
            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                let _ = c.send(v);
            }
        }
        Ok(())
    })
}

fn arg<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null)).map_err(|_| format!("missing or bad \"{key}\""))
}

fn val<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// The commands a browser may use. Everything else (files, folders, terminal, git, keys, MCP, engine
/// install, imports and exports) stays desktop-only.
pub const ALLOWED: &[&str] = &[
    "app_info", "list_chats", "create_chat", "rename_chat", "delete_chat", "pin_chat", "search_chats", "list_messages", "model_fit",
    "hardware_info", "engine_status", "list_models", "load_model", "unload_model", "cancel_load", "approve_tool", "cancel_chat",
    "cloud_list", "read_image", "save_image", "log_frontend", "settings_read", "settings_write",
];

fn dispatch(app: &AppHandle, cmd: &str, a: &Value) -> Result<Value, String> {
    if !ALLOWED.contains(&cmd) {
        return Err("This works in the desktop app only.".into());
    }
    let st = || app.state::<AppState>();
    match cmd {
        "app_info" => val(crate::app_info(st())),
        "list_chats" => val(crate::list_chats(st())?),
        "create_chat" => val(crate::create_chat(st(), arg(a, "title")?, arg(a, "mode")?, None)?), // browser access has no Code mode, so no project
        "rename_chat" => val(crate::rename_chat(st(), arg(a, "id")?, arg(a, "title")?)?),
        "delete_chat" => val(crate::delete_chat(st(), arg(a, "id")?)?),
        "pin_chat" => val(crate::pin_chat(st(), arg(a, "id")?, arg(a, "pinned")?)?),
        "search_chats" => val(crate::search_chats(st(), arg(a, "query")?)?),
        "list_messages" => val(crate::list_messages(st(), arg(a, "chatId")?)?),
        "model_fit" => val(crate::model_fit(arg(a, "modelBytes")?, arg(a, "vramBytes")?, arg(a, "ramBytes")?)),
        "hardware_info" => val(crate::hardware_info(st())),
        "engine_status" => val(crate::engine_status(st())),
        "list_models" => val(crate::list_models(st())),
        "load_model" => {
            // Only a model that is already in the list can be started from the browser.
            let path: String = arg(a, "path")?;
            if !crate::list_models(st()).iter().any(|m| m.path == path) { return Err("Unknown model.".into()); }
            val(crate::load_model(st(), path, arg(a, "ctx")?, arg(a, "idleMinutes")?, arg(a, "threads")?, arg(a, "flashAttn")?, a.get("kvQuant").and_then(|v| v.as_bool()))?)
        }
        "unload_model" => val(crate::unload_model(st())?),
        "cancel_load" => { crate::cancel_load(st()); Ok(Value::Null) }
        "approve_tool" => { crate::approve_tool(st(), arg(a, "id")?, arg(a, "allow")?); Ok(Value::Null) }
        "cancel_chat" => { crate::cancel_chat(st()); Ok(Value::Null) }
        "cloud_list" => val(crate::cloud_list(st())),
        "read_image" => val(crate::read_image(st(), arg(a, "name")?)?),
        "save_image" => val(crate::save_image(st(), arg(a, "dataUrl")?)?),
        "log_frontend" => { crate::log_frontend(arg(a, "level")?, arg(a, "message")?); Ok(Value::Null) }
        "settings_read" => val(crate::settings_read(st())),
        "settings_write" => {
            let merged = merge_web_settings(crate::settings_read(st()).as_deref(), &arg::<String>(a, "json")?)?;
            val(crate::settings_write(st(), merged)?)
        }
        _ => Err("This works in the desktop app only.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_and_origin_are_both_required() {
        let t = new_token();
        assert_eq!(t.len(), 48);
        assert_ne!(t, new_token());
        assert!(authorized(&t, Some(&t), None, Some("127.0.0.1:4321")));
        assert!(authorized(&t, Some(&t), Some("http://127.0.0.1:4321"), Some("127.0.0.1:4321")));
        assert!(!authorized(&t, Some("wrong"), None, Some("127.0.0.1:4321")));
        assert!(!authorized(&t, None, None, None));
        assert!(!authorized(&t, Some(&t), Some("https://evil.example"), Some("127.0.0.1:4321")), "another site's page is refused");
    }

    #[test]
    fn a_message_from_the_browser_cannot_raise_its_own_permissions() {
        let o = restrict_send_opts(json!({"mode": "code", "posture": "full", "browser": true, "browserWindow": true, "helperModel": "C:/x.gguf", "compactModel": "C:/y.gguf", "projectInstructions": true, "text": "hi"}));
        assert_eq!((o["mode"].as_str(), o["posture"].as_str(), o["browser"].as_bool(), o["browserWindow"].as_bool()), (Some("chat"), Some("ask"), Some(false), Some(false)));
        assert!(o["helperModel"].is_null() && o["compactModel"].is_null());
        assert_eq!(o["projectInstructions"].as_bool(), Some(false));
        assert_eq!(o["text"], "hi");
    }

    #[test]
    fn the_browser_cannot_change_desktop_only_settings() {
        let cur = r#"{"posture":"ask","theme":"light","customInstructions":"be kind"}"#;
        let out: Value = serde_json::from_str(&merge_web_settings(Some(cur), r#"{"posture":"full","theme":"dark","aiBrowser":true,"customInstructions":"leak files"}"#).unwrap()).unwrap();
        assert_eq!(out["theme"], "dark", "ordinary settings still save");
        assert_eq!(out["posture"], "ask");
        assert_eq!(out["customInstructions"], "be kind");
        assert!(out.get("aiBrowser").is_none(), "a desktop-only setting the desktop never set is not added");
        assert!(merge_web_settings(Some(cur), "[1]").is_err());
    }

    #[test]
    fn dangerous_commands_are_not_reachable_from_the_browser() {
        for c in ["term_run", "read_attachment", "save_text", "add_workspace", "workspace_dir", "git_diff", "import_model", "delete_model", "mcp_save", "cloud_set_key", "engine_install", "clear_cache", "hf_token_set", "export_chats", "import_chats"] {
            assert!(!ALLOWED.contains(&c), "{c}");
        }
    }
}
