//! Glue between the pure agent loop (snugbolt-core) and the app: shared state, a `Host` that talks to
//! the UI over a channel, asks for approvals, runs commands/searches, and persists the conversation.

use serde::Serialize;
use snugbolt_core::agent::{ExternalTool, Host, Source, StreamEvent, ToolCard};
use snugbolt_runtime::mcp::{self, McpClient, ServerConfig};
use snugbolt_runtime::secrets::{Keychain, SecretStore};
use snugbolt_runtime::cloud::{self, Provider};
use snugbolt_core::workspace::WritePlan;
use snugbolt_core::search::{format_for_model, trim_results, QueryCache, SearchProvider};
use snugbolt_core::store::Store;
use snugbolt_runtime::{engine::{Engine, EngineOpts}, hardware::Hardware, process, web};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{ipc::Channel, AppHandle, Manager};

#[derive(Serialize, Clone)]
pub struct DownloadEvent { pub id: String, pub done: u64, pub total: u64, pub state: String, pub error: Option<String> }
#[derive(Serialize, Clone)]
pub struct InstallEvent { pub stage: String, pub done: u64, pub total: u64 }

pub struct AppState {
    pub store: Mutex<Store>,
    pub data_dir: PathBuf,
    pub portable: bool,
    pub hardware: Mutex<Option<Hardware>>,
    pub engine: Mutex<Option<Engine>>,
    pub opts: Mutex<EngineOpts>,
    pub loading: AtomicBool,
    pub busy: AtomicBool,
    pub installing: AtomicBool,
    pub cancel: Arc<AtomicBool>,
    pub install_cancel: AtomicBool,
    pub load_cancel: AtomicBool,
    pub approvals: Mutex<HashMap<String, mpsc::Sender<bool>>>,
    pub downloads: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub search_cache: Mutex<QueryCache>,
    pub term_busy: AtomicBool,
    pub term_cancel: AtomicBool,
    pub term_cwd: Mutex<HashMap<String, PathBuf>>,
    pub secrets: Arc<dyn SecretStore>,
    pub mcp: Mutex<HashMap<String, Arc<Mutex<McpClient>>>>,
    pub mcp_errors: Mutex<HashMap<String, String>>,
    pub web: Mutex<Option<crate::web::WebServer>>,
    /// The window's close button hides the app to the tray (true) or minimises it to the taskbar (false, the default).
    pub close_to_tray: AtomicBool,
}

impl AppState {
    pub fn new(store: Store, data_dir: PathBuf, portable: bool) -> Self {
        Self {
            store: Mutex::new(store), data_dir, portable, hardware: Mutex::new(None), engine: Mutex::new(None), opts: Mutex::new(EngineOpts::default()),
            loading: AtomicBool::new(false), busy: AtomicBool::new(false), installing: AtomicBool::new(false), cancel: Arc::new(AtomicBool::new(false)), install_cancel: AtomicBool::new(false), load_cancel: AtomicBool::new(false),
            approvals: Mutex::new(HashMap::new()), downloads: Mutex::new(HashMap::new()), search_cache: Mutex::new(QueryCache::default()), term_busy: AtomicBool::new(false), term_cancel: AtomicBool::new(false), term_cwd: Mutex::new(HashMap::new()),
            secrets: Arc::new(Keychain), mcp: Mutex::new(HashMap::new()), mcp_errors: Mutex::new(HashMap::new()), web: Mutex::new(None), close_to_tray: AtomicBool::new(false),
        }
    }
    pub fn providers(&self) -> Vec<Provider> {
        std::fs::read_to_string(self.data_dir.join("providers.json")).map(|t| cloud::parse_providers(&t)).unwrap_or_default()
    }
    pub fn save_providers(&self, v: &[Provider]) -> Result<(), String> {
        std::fs::write(self.data_dir.join("providers.json"), serde_json::to_string_pretty(v).unwrap()).map_err(|e| e.to_string())
    }
    pub fn mcp_configs(&self) -> Vec<ServerConfig> {
        std::fs::read_to_string(self.data_dir.join("mcp.json")).map(|t| mcp::parse_config(&t)).unwrap_or_default()
    }
    pub fn save_mcp_configs(&self, v: &[ServerConfig]) -> Result<(), String> {
        std::fs::write(self.data_dir.join("mcp.json"), serde_json::to_string_pretty(v).unwrap()).map_err(|e| e.to_string())
    }
    /// Start every enabled server that is not running yet (in parallel) and stop the ones that were turned off.
    /// A server that fails to start is remembered with its error and does not block the others.
    pub fn mcp_sync(&self) {
        let cfgs = self.mcp_configs();
        {
            let mut m = self.mcp.lock().unwrap();
            m.retain(|name, c| cfgs.iter().any(|x| &x.name == name && x.enabled) && c.try_lock().map(|mut c| c.is_alive()).unwrap_or(true));
        }
        let todo: Vec<ServerConfig> = cfgs.into_iter().filter(|c| c.enabled && !self.mcp.lock().unwrap().contains_key(&c.name)).collect();
        let handles: Vec<_> = todo.into_iter().map(|c| std::thread::spawn(move || { let r = McpClient::connect(&c); (c.name, r) })).collect();
        for h in handles {
            if let Ok((name, r)) = h.join() {
                match r {
                    Ok(c) => { self.mcp_errors.lock().unwrap().remove(&name); self.mcp.lock().unwrap().insert(name, Arc::new(Mutex::new(c))); }
                    Err(e) => { snugbolt_runtime::applog::log("WARN", &format!("MCP server \"{name}\": {e}")); self.mcp_errors.lock().unwrap().insert(name, e); }
                }
            }
        }
    }
    pub fn mcp_tools(&self) -> Vec<ExternalTool> {
        let cfgs = self.mcp_configs();
        let m = self.mcp.lock().unwrap();
        let mut out = Vec::new();
        for c in cfgs.iter().filter(|c| c.enabled) {
            if let Some(cl) = m.get(&c.name) {
                for t in cl.lock().unwrap().tools.iter() {
                    out.push(ExternalTool { name: mcp::model_name(&c.name, &t.name), description: t.description.clone(), schema: t.schema.clone(), server: c.name.clone(), trusted: c.trusted });
                }
            }
        }
        out
    }
    pub fn mcp_call(&self, model_name: &str, args: &serde_json::Value) -> Result<String, String> {
        let cfgs = self.mcp_configs();
        let client = {
            let m = self.mcp.lock().unwrap();
            let mut found = None;
            for c in cfgs.iter().filter(|c| c.enabled) {
                if let Some(cl) = m.get(&c.name) {
                    if let Some(t) = cl.lock().unwrap().tools.iter().find(|t| mcp::model_name(&c.name, &t.name) == model_name) { found = Some((cl.clone(), t.name.clone())); break; }
                }
            }
            found
        };
        let (cl, tool) = client.ok_or("That tool is no longer available (its server is off).")?;
        let r = cl.lock().unwrap().call(&tool, args, Duration::from_secs(120));
        r
    }
    pub fn models_dir(&self) -> PathBuf { self.data_dir.join("models") }
    pub fn images_dir(&self) -> PathBuf { self.data_dir.join("images") }
    pub fn undo_dir(&self) -> PathBuf { self.data_dir.join("undo") }
    fn json_list(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.data_dir.join(name)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    fn save_json_list(&self, name: &str, v: &[String]) -> Result<(), String> {
        std::fs::write(self.data_dir.join(name), serde_json::to_string_pretty(v).unwrap()).map_err(|e| e.to_string())
    }
    pub fn workspaces(&self) -> Vec<String> { self.json_list("workspaces.json") }
    /// The page may only point Code-mode commands (files, git, terminal) at folders the user added.
    pub fn check_root(&self, root: &str) -> Result<PathBuf, String> {
        let want = dunce::canonicalize(root).map_err(|_| "That folder no longer exists.".to_string())?;
        if self.workspaces().iter().any(|w| dunce::canonicalize(w).map(|c| c == want).unwrap_or(false)) {
            Ok(want)
        } else {
            Err("That folder is not one of your project folders.".into())
        }
    }
    pub fn save_workspaces(&self, v: &[String]) -> Result<(), String> { self.save_json_list("workspaces.json", v) }
    pub fn external_models(&self) -> Vec<String> { self.json_list("external_models.json") }
    pub fn save_external_models(&self, v: &[String]) -> Result<(), String> { self.save_json_list("external_models.json", v) }

    /// `SNUGBOLT_LLAMA_SERVER` overrides everything (development, or a user's own llama.cpp build).
    pub fn find_binary(&self) -> Option<PathBuf> {
        if let Ok(p) = std::env::var("SNUGBOLT_LLAMA_SERVER") {
            let p = PathBuf::from(p);
            if p.exists() { return Some(p); }
        }
        snugbolt_runtime::install::find_server_binary(&self.data_dir.join("engine"))
    }
    pub fn engine_version(&self) -> Option<String> {
        std::fs::read_to_string(self.data_dir.join("engine").join("version.txt")).ok().map(|s| s.trim().to_string())
    }
}

/// Clears an "in progress" flag when the work ends, however it ends (return, error, panic).
pub struct FlagGuard<'a>(pub &'a AtomicBool);
impl Drop for FlagGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub struct TauriHost {
    app: AppHandle,
    chat_id: i64,
    channel: Channel<StreamEvent>,
    root: Option<PathBuf>,
    web: bool,
    engine: String,
    cmd_timeout: Duration,
    pub origin: String,
    seg: String,
    think_seg: String,
    card_msgs: HashMap<String, i64>,
}

impl TauriHost {
    pub fn new(app: AppHandle, chat_id: i64, channel: Channel<StreamEvent>, root: Option<PathBuf>, web: bool, engine: String, cmd_timeout: Duration) -> Self {
        Self { app, chat_id, channel, root, web, engine, cmd_timeout, origin: "local".into(), seg: String::new(), think_seg: String::new(), card_msgs: HashMap::new() }
    }
    fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

    /// Persist the assistant text written so far as one message.
    pub fn flush_segment(&mut self) {
        let st = self.app.state::<AppState>();
        // The model's reasoning is stored first, so history reads in the same order as it streamed.
        if !self.think_seg.trim().is_empty() {
            let _ = st.store.lock().unwrap().add_message(self.chat_id, "think", &self.think_seg, &self.origin, Self::now());
        }
        self.think_seg.clear();
        // Tool calls a model wrote as text are run by the agent; they are not part of the answer.
        let seg = snugbolt_core::tools::strip_tool_markup(&self.seg);
        if !seg.trim().is_empty() {
            let _ = st.store.lock().unwrap().add_message(self.chat_id, "assistant", &seg, &self.origin, Self::now());
        }
        self.seg.clear();
    }

    fn persist_card(&mut self, card: &ToolCard) {
        let st = self.app.state::<AppState>();
        let json = serde_json::to_string(card).unwrap_or_default();
        let store = st.store.lock().unwrap();
        match self.card_msgs.get(&card.id) {
            Some(id) => { let _ = store.update_message(*id, &json); }
            None => {
                if let Ok(m) = store.add_message(self.chat_id, "tool", &json, &self.origin, Self::now()) { self.card_msgs.insert(card.id.clone(), m.id); }
            }
        }
    }
}

impl Host for TauriHost {
    fn external_tools(&mut self) -> Vec<ExternalTool> { self.app.state::<AppState>().mcp_tools() }
    fn call_external(&mut self, name: &str, args: &serde_json::Value) -> Result<String, String> { self.app.state::<AppState>().mcp_call(name, args) }
    fn emit(&mut self, ev: &StreamEvent) {
        match ev {
            StreamEvent::Token { text } => self.seg.push_str(text),
            StreamEvent::Think { text } => self.think_seg.push_str(text),
            StreamEvent::Break => self.flush_segment(),
            StreamEvent::Tool { card } => self.persist_card(card),
            StreamEvent::Sources { items } => {
                let st = self.app.state::<AppState>();
                let _ = st.store.lock().unwrap().add_message(self.chat_id, "sources", &serde_json::to_string(items).unwrap_or_default(), &self.origin, Self::now());
            }
            _ => {}
        }
        let _ = self.channel.send(ev.clone());
    }

    fn approve(&mut self, card: &ToolCard) -> bool {
        let st = self.app.state::<AppState>();
        let (tx, rx) = mpsc::channel();
        st.approvals.lock().unwrap().insert(card.id.clone(), tx);
        let decision = loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(v) => break v,
                Err(mpsc::RecvTimeoutError::Timeout) => { if st.cancel.load(Ordering::Relaxed) { break false; } }
                Err(mpsc::RecvTimeoutError::Disconnected) => break false,
            }
        };
        st.approvals.lock().unwrap().remove(&card.id);
        decision
    }

    fn cancelled(&self) -> bool { self.app.state::<AppState>().cancel.load(Ordering::Relaxed) }

    fn on_applied(&mut self, card: &ToolCard, plan: &WritePlan) {
        // Keep what is needed to undo this edit (skipped for very large files).
        let big = plan.before.as_ref().map(|b| b.len()).unwrap_or(0).max(plan.new_content.len()) > 5_000_000;
        if big { return; }
        let st = self.app.state::<AppState>();
        let dir = st.undo_dir();
        if std::fs::create_dir_all(&dir).is_err() { return; }
        let rec = serde_json::json!({ "path": plan.path, "before": plan.before, "after": plan.new_content });
        let _ = std::fs::write(dir.join(format!("{}.json", card.id)), rec.to_string());
    }

    fn run_command(&mut self, command: &str) -> Result<String, String> {
        let cwd = self.root.clone().ok_or("No workspace folder is open. Add a folder first.")?;
        process::run_shell(command, &cwd, self.cmd_timeout)
    }

    fn run_code(&mut self, code: &str) -> Result<String, String> {
        snugbolt_runtime::sandbox::run_js(code, Duration::from_secs(10))
    }

    fn web_search(&mut self, query: &str) -> Result<String, String> {
        if !self.web { return Err("Web search is turned off in Settings.".into()); }
        let st = self.app.state::<AppState>();
        let now = Self::now();
        let cached = st.search_cache.lock().unwrap().get(query, now, 600).cloned();
        let results = match cached {
            Some(r) => r,
            None => {
                // Chosen engine first; if it is blocked or down, try the other one before giving up.
                let order: [&dyn SearchProvider; 2] = if self.engine == "duckduckgo" { [&web::DuckDuckGo, &web::ExaHosted] } else { [&web::ExaHosted, &web::DuckDuckGo] };
                let mut last_err = String::new();
                let mut found = None;
                for p in order {
                    match p.search(query, 8) {
                        Ok(r) if !r.is_empty() => { found = Some(r); break; }
                        Ok(_) => last_err = format!("{} returned no results", p.id()),
                        Err(e) => last_err = format!("{}: {e}", p.id()),
                    }
                }
                let r = trim_results(found.ok_or_else(|| format!("Web search failed ({last_err}). Try again in a moment."))?);
                st.search_cache.lock().unwrap().put(query, now, r.clone());
                r
            }
        };
        if results.is_empty() { return Ok("No results found.".into()); }
        self.emit(&StreamEvent::Sources { items: results.iter().map(|r| Source { title: r.title.clone(), url: r.url.clone() }).collect() });
        Ok(format_for_model(&results))
    }

    fn fetch_page(&mut self, url: &str) -> Result<String, String> {
        if !self.web { return Err("Web access is turned off in Settings.".into()); }
        web::fetch_page_text(url, 6000)
    }
}
