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
    pub mcp_cache: Mutex<Option<Vec<ServerConfig>>>,
    /// When a server last failed to start: it is not tried again on every message, only after a pause.
    pub mcp_failed_at: Mutex<HashMap<String, std::time::Instant>>,
    pub web: Mutex<Option<crate::web::WebServer>>,
    /// What the window's close button does: 0 quit the app (the default), 1 hide to the tray, 2 minimise to the taskbar.
    pub close_action: std::sync::atomic::AtomicU8,
    /// The AI browser (started on first use) and whether it shows its own window.
    pub browser: Mutex<Option<snugbolt_runtime::browser::Browser>>,
    pub browser_show: AtomicBool,
    /// When the AI browser was last used: it is closed after a few idle minutes (it holds a few hundred MB of memory).
    pub browser_used: Mutex<std::time::Instant>,
    /// The helper model (sub-agent): a small second engine, started on first use when memory allows.
    pub helper: Mutex<Option<Engine>>,
    /// Temperature guard: pause (ms) per received token, the guard\'s settings and the last reading.
    pub throttle: Arc<std::sync::atomic::AtomicU32>,
    pub thermal_on: AtomicBool,
    pub thermal_gpu: AtomicBool,
    pub thermal_cpu: AtomicBool,
    pub gpu_limit: std::sync::atomic::AtomicU32,
    pub cpu_limit: std::sync::atomic::AtomicU32,
    pub thermal: Mutex<ThermalStatus>,
}

#[derive(Serialize, Clone, Default)]
pub struct ThermalStatus {
    pub gpu_c: Option<u32>,
    pub cpu_c: Option<u32>,
    /// What is over its limit right now ("gpu" / "cpu"), if anything.
    pub hot: Option<snugbolt_runtime::thermal::Hot>,
    /// The pause per token the guard applies (0 = full speed).
    pub delay_ms: u32,
    pub gpu_limit: u32,
    pub cpu_limit: u32,
    pub guard: bool,
}

impl AppState {
    pub fn new(store: Store, data_dir: PathBuf, portable: bool) -> Self {
        // Image files the user chose for imported models are known to the engine from the start.
        if let Some(m) = std::fs::read_to_string(data_dir.join("mmproj.json")).ok().and_then(|s| serde_json::from_str(&s).ok()) { snugbolt_runtime::engine::set_chosen_mmproj(m); }
        Self {
            store: Mutex::new(store), data_dir, portable, hardware: Mutex::new(None), engine: Mutex::new(None), opts: Mutex::new(EngineOpts::default()),
            loading: AtomicBool::new(false), busy: AtomicBool::new(false), installing: AtomicBool::new(false), cancel: Arc::new(AtomicBool::new(false)), install_cancel: AtomicBool::new(false), load_cancel: AtomicBool::new(false),
            approvals: Mutex::new(HashMap::new()), downloads: Mutex::new(HashMap::new()), search_cache: Mutex::new(QueryCache::default()), term_busy: AtomicBool::new(false), term_cancel: AtomicBool::new(false), term_cwd: Mutex::new(HashMap::new()),
            secrets: Arc::new(Keychain), mcp: Mutex::new(HashMap::new()), mcp_errors: Mutex::new(HashMap::new()), mcp_cache: Mutex::new(None), mcp_failed_at: Mutex::new(HashMap::new()), web: Mutex::new(None), close_action: std::sync::atomic::AtomicU8::new(0), browser: Mutex::new(None), browser_show: AtomicBool::new(false), browser_used: Mutex::new(std::time::Instant::now()), helper: Mutex::new(None),
            throttle: Arc::new(std::sync::atomic::AtomicU32::new(0)), thermal_on: AtomicBool::new(true), thermal_gpu: AtomicBool::new(true), thermal_cpu: AtomicBool::new(true), gpu_limit: std::sync::atomic::AtomicU32::new(snugbolt_runtime::thermal::DEFAULT_GPU_LIMIT), cpu_limit: std::sync::atomic::AtomicU32::new(snugbolt_runtime::thermal::DEFAULT_CPU_LIMIT), thermal: Mutex::new(ThermalStatus::default()),
        }
    }
    pub fn providers(&self) -> Vec<Provider> {
        std::fs::read_to_string(self.data_dir.join("providers.json")).map(|t| cloud::parse_providers(&t)).unwrap_or_default()
    }
    pub fn save_providers(&self, v: &[Provider]) -> Result<(), String> {
        std::fs::write(self.data_dir.join("providers.json"), serde_json::to_string_pretty(v).unwrap()).map_err(|e| e.to_string())
    }
    /// The list as stored in `mcp.json` (secret values replaced by a marker).
    fn mcp_configs_stored(&self) -> Vec<ServerConfig> {
        std::fs::read_to_string(self.data_dir.join("mcp.json")).map(|t| mcp::parse_config(&t)).unwrap_or_default()
    }
    /// The servers with their real environment values and headers (from the OS keychain). Cached until the next save.
    pub fn mcp_configs(&self) -> Vec<ServerConfig> {
        if let Some(c) = self.mcp_cache.lock().unwrap().as_ref() { return c.clone(); }
        let stored = self.mcp_configs_stored();
        // A file from an older version holds keys in plain text: move them into the keychain now.
        if mcp::has_plain_secrets(&stored) {
            if let Err(e) = self.save_mcp_configs(&stored) {
                // Used as they are for this run (cached, so this is not retried and logged on every message); the next start tries again.
                snugbolt_runtime::applog::log("WARN", &format!("MCP keys could not be moved to the keychain: {e}"));
                *self.mcp_cache.lock().unwrap() = Some(stored.clone());
                return stored;
            }
            return self.mcp_configs();
        }
        let real = mcp::load_secrets(stored, self.secrets.as_ref());
        *self.mcp_cache.lock().unwrap() = Some(real.clone());
        real
    }
    /// Save the list: environment values and headers go to the OS keychain, the file keeps only their names.
    pub fn save_mcp_configs(&self, v: &[ServerConfig]) -> Result<(), String> {
        let old = self.mcp_configs_stored();
        let stored = mcp::store_secrets(v, &old, self.secrets.as_ref())?;
        *self.mcp_cache.lock().unwrap() = None;
        std::fs::write(self.data_dir.join("mcp.json"), serde_json::to_string_pretty(&stored).unwrap()).map_err(|e| e.to_string())
    }
    /// Start every enabled server that is not running yet (in parallel) and stop the ones that were turned off.
    /// A server that fails to start is remembered with its error and does not block the others.
    pub fn mcp_sync(&self) {
        let cfgs = self.mcp_configs();
        {
            let mut m = self.mcp.lock().unwrap();
            m.retain(|name, c| cfgs.iter().any(|x| &x.name == name && x.enabled) && c.try_lock().map(|mut c| c.is_alive()).unwrap_or(true));
        }
        // A server that failed recently is not started again on every message (that made each send wait for it).
        let recent = |n: &str| self.mcp_failed_at.lock().unwrap().get(n).map(|t| t.elapsed() < Duration::from_secs(60)).unwrap_or(false);
        let todo: Vec<ServerConfig> = cfgs.into_iter().filter(|c| c.enabled && !self.mcp.lock().unwrap().contains_key(&c.name) && !recent(&c.name)).collect();
        let handles: Vec<_> = todo.into_iter().map(|c| std::thread::spawn(move || { let r = McpClient::connect(&c); (c.name, r) })).collect();
        for h in handles {
            if let Ok((name, r)) = h.join() {
                match r {
                    Ok(c) => { self.mcp_errors.lock().unwrap().remove(&name); self.mcp_failed_at.lock().unwrap().remove(&name); self.mcp.lock().unwrap().insert(name, Arc::new(Mutex::new(c))); }
                    Err(e) => { snugbolt_runtime::applog::log("WARN", &format!("MCP server \"{name}\": {e}")); self.mcp_failed_at.lock().unwrap().insert(name.clone(), std::time::Instant::now()); self.mcp_errors.lock().unwrap().insert(name, e); }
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
    pub fn browser_profile(&self) -> PathBuf { self.data_dir.join("browser-profile") }
    /// Run something with the AI browser, starting it first if it is not running (Edge or Chrome, empty profile).
    pub fn with_browser<R>(&self, f: impl FnOnce(&mut snugbolt_runtime::browser::Browser) -> Result<R, String>) -> Result<R, String> {
        use snugbolt_runtime::browser::{find_executable, Browser};
        let mut g = self.browser.lock().unwrap();
        *self.browser_used.lock().unwrap() = std::time::Instant::now();
        if g.as_mut().map(|b| !b.is_running()).unwrap_or(true) {
            let exe = find_executable().ok_or("No Microsoft Edge or Google Chrome was found on this PC. Install one of them to use the AI browser.")?;
            *g = None;
            *g = Some(Browser::start(&exe, &self.browser_profile(), !self.browser_show.load(Ordering::Relaxed))?);
        }
        f(g.as_mut().expect("started above"))
    }
    /// Write a conversation summary (compaction). `base` is the main engine; with `compact_model` a small model is started
    /// just for this and stopped right after, so the main model's memory and speed are not touched.
    pub fn summarize(&self, base: &str, compact_model: Option<&str>, transcript: &str) -> Result<String, String> {
        use snugbolt_core::agent::{ChatMsg, Llm};
        use snugbolt_core::compact::{tidy, usable, SUMMARY_ASK, SUMMARY_SYSTEM};
        let mut tmp: Option<Engine> = None;
        let url = match compact_model.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => {
                let model = std::path::Path::new(m);
                if !model.is_file() { return Err("The model chosen for summaries was not found. Pick another one in Settings > AI & Models.".into()); }
                let bin = self.find_binary().ok_or("The engine is not installed.")?;
                let e = Engine::start(&bin, model, &EngineOpts { ctx: 8192, threads: 0, flash_attn: true, idle_minutes: 0, kv_quant: true }, &self.data_dir.join("logs").join("compact"), 180).map_err(|e| e.to_string())?;
                let u = e.base_url(); tmp = Some(e); u
            }
            None => base.to_string(),
        };
        let mut c = snugbolt_runtime::llm::ChatClient::local(url, self.cancel.clone());
        c.temperature = 0.2; c.thinking = Some(false); c.max_tokens = Some(500);
        let r = c.complete(&[ChatMsg::new("system", SUMMARY_SYSTEM), ChatMsg::new("user", &format!("{transcript}\n\n{SUMMARY_ASK}"))], None, &mut |_| {});
        if let Some(mut e) = tmp { e.stop(); }
        let text = tidy(&r?.content);
        if usable(&text) { Ok(text) } else { Err("The summary came back empty or repeated, so the conversation was not compacted.".into()) }
    }

    /// The second (helper) engine for `model`, started if needed. Refuses when there is not enough free memory.
    pub fn ensure_helper(&self, model: &std::path::Path) -> Result<String, String> {
        let mut g = self.helper.lock().unwrap();
        if let Some(e) = g.as_mut() { if e.is_running() && e.model == model { return Ok(e.base_url()); } }
        if let Some(mut old) = g.take() { old.stop(); }
        let bin = self.find_binary().ok_or("The engine is not installed.")?;
        let size = std::fs::metadata(model).map(|m| m.len()).map_err(|_| "The helper model file was not found.".to_string())?;
        let free = snugbolt_runtime::hardware::usage().ram_free_mb * 1024 * 1024;
        if free < size + 1_500 * 1024 * 1024 { return Err(format!("Not enough free memory to run the helper model next to the main one ({} MB free, about {} MB needed). Pick a smaller helper in Settings.", free / 1_048_576, (size + 1_500 * 1024 * 1024) / 1_048_576)); }
        let e = Engine::start(&bin, model, &EngineOpts { ctx: 8192, threads: 0, flash_attn: true, idle_minutes: 0, kv_quant: true }, &self.data_dir.join("logs").join("helper"), 300).map_err(|e| e.to_string())?;
        let url = e.base_url();
        *g = Some(e);
        Ok(url)
    }
    /// One step of the temperature guard (called every few seconds while a model is loaded).
    pub fn thermal_step(&self) {
        use snugbolt_runtime::thermal;
        let (gl, cl) = (self.gpu_limit.load(Ordering::Relaxed), self.cpu_limit.load(Ordering::Relaxed));
        let guard = self.thermal_on.load(Ordering::Relaxed);
        let t = thermal::read();
        let cur = self.throttle.load(Ordering::Relaxed);
        // A part switched off in Settings is still shown, but never slows the model down.
        let used = thermal::Temps { gpu_c: if self.thermal_gpu.load(Ordering::Relaxed) { t.gpu_c } else { None }, cpu_c: if self.thermal_cpu.load(Ordering::Relaxed) { t.cpu_c } else { None } };
        let (delay, hot) = if guard { thermal::control(cur, &used, gl, cl) } else { (0, None) };
        self.throttle.store(delay, Ordering::Relaxed);
        *self.thermal.lock().unwrap() = ThermalStatus { gpu_c: t.gpu_c, cpu_c: t.cpu_c, hot, delay_ms: delay, gpu_limit: gl, cpu_limit: cl, guard };
    }
    /// Close the AI browser when nothing used it for `idle` (it starts again by itself on the next browser step).
    /// `try_lock`: a browser step in progress holds the lock, and is never interrupted.
    pub fn close_idle_browser(&self, idle: Duration) {
        if self.busy.load(Ordering::SeqCst) || self.browser_used.lock().unwrap().elapsed() < idle { return; }
        if let Ok(mut g) = self.browser.try_lock() {
            if let Some(mut b) = g.take() { b.stop(); snugbolt_runtime::applog::info("AI browser closed after being idle"); }
        }
    }
    /// Stop everything this app started: the engine, the helper engine and the AI browser (no processes are left behind).
    pub fn stop_all(&self) {
        if let Some(mut e) = self.engine.lock().unwrap().take() { e.stop(); }
        if let Some(mut h) = self.helper.lock().unwrap().take() { h.stop(); }
        if let Some(mut b) = self.browser.lock().unwrap().take() { b.stop(); }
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
    /// The folders a Code session may touch: its own project, or (for a session from before projects) every added folder.
    pub fn session_roots(&self, chat_id: i64) -> Result<Vec<PathBuf>, String> {
        let project = self.store.lock().unwrap().chat_project(chat_id).unwrap_or_default();
        if project.is_empty() { return Ok(self.workspaces().into_iter().map(PathBuf::from).collect()); }
        self.check_root(&project).map(|p| vec![p]).map_err(|_| format!(
            "This session works in {project}, which is no longer in your projects or no longer exists. Add the folder again, or start a new session in another project."))
    }
    pub fn external_models(&self) -> Vec<String> { self.json_list("external_models.json") }
    /// Image files (vision projectors) the user chose for imported models: model path -> projector path.
    pub fn mmproj_choices(&self) -> std::collections::BTreeMap<PathBuf, PathBuf> {
        std::fs::read_to_string(self.data_dir.join("mmproj.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save_mmproj_choices(&self, m: &std::collections::BTreeMap<PathBuf, PathBuf>) -> Result<(), String> {
        std::fs::write(self.data_dir.join("mmproj.json"), serde_json::to_string_pretty(m).unwrap()).map_err(|e| e.to_string())?;
        snugbolt_runtime::engine::set_chosen_mmproj(m.clone());
        Ok(())
    }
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
    /// The AI browser is on for this request, and the model can see pictures (so screenshots are sent as pictures).
    pub browser_on: bool,
    pub vision: bool,
    /// The model file the helper (sub-agent) runs on, when the helper is on.
    pub helper_model: Option<PathBuf>,
    pending_image: Option<String>,
    /// A screenshot stored for the user, put on the tool card of the step that took it.
    card_image: Option<String>,
    /// MCP servers may be used for this request (off for messages from browser access).
    pub mcp_on: bool,
    /// Sandbox mode: commands run with home, temp and caches inside the project folder.
    confined: bool,
}

impl TauriHost {
    /// Search with the chosen engine (the other one if it fails), cached for 10 minutes.
    fn search_results(&mut self, query: &str) -> Result<Vec<snugbolt_core::search::SearchResult>, String> {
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
        Ok(results)
    }

    pub fn new(app: AppHandle, chat_id: i64, channel: Channel<StreamEvent>, root: Option<PathBuf>, web: bool, engine: String, cmd_timeout: Duration) -> Self {
        Self { app, chat_id, channel, root, web, engine, cmd_timeout, origin: "local".into(), seg: String::new(), think_seg: String::new(), card_msgs: HashMap::new(), browser_on: false, vision: false, helper_model: None, pending_image: None, card_image: None, mcp_on: true, confined: false }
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

/// What the helper model sees: read-only work, nothing is shown in the chat, nothing is changed or run.
struct MiniHost { cancel: Arc<AtomicBool> }
impl Host for MiniHost {
    fn emit(&mut self, _ev: &StreamEvent) {}
    fn approve(&mut self, _card: &ToolCard) -> bool { false }
    fn cancelled(&self) -> bool { self.cancel.load(Ordering::Relaxed) }
    fn run_command(&mut self, _c: &str) -> Result<String, String> { Err("The helper cannot run commands.".into()) }
    fn web_search(&mut self, _q: &str) -> Result<String, String> { Err("The helper has no web access.".into()) }
    fn fetch_page(&mut self, _u: &str) -> Result<String, String> { Err("The helper has no web access.".into()) }
}

impl Host for TauriHost {
    fn external_tools(&mut self) -> Vec<ExternalTool> { if self.mcp_on { self.app.state::<AppState>().mcp_tools() } else { Vec::new() } }
    fn call_external(&mut self, name: &str, args: &serde_json::Value) -> Result<String, String> {
        if !self.mcp_on { return Err("External tools are not available here.".into()); }
        self.app.state::<AppState>().mcp_call(name, args)
    }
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
        let env = if self.confined { snugbolt_core::confine::sandbox_env(&cwd) } else { Vec::new() };
        process::run_shell_env(command, &cwd, self.cmd_timeout, &env)
    }
    fn set_confined(&mut self, on: bool) { self.confined = on; }

    fn run_code(&mut self, code: &str) -> Result<String, String> {
        // In a separate process (this app started in sandbox mode), so runaway code is killed instead of left running.
        match std::env::current_exe() {
            Ok(exe) => snugbolt_runtime::sandbox::run_js_isolated(&exe, code, Duration::from_secs(10)),
            Err(_) => Err("could not start the sandbox".into()),
        }
    }


    fn web_search(&mut self, query: &str) -> Result<String, String> {
        let results = self.search_results(query)?;
        if results.is_empty() { return Ok("No results found.".into()); }
        self.emit(&StreamEvent::Sources { items: results.iter().map(|r| Source { title: r.title.clone(), url: r.url.clone() }).collect() });
        Ok(format_for_model(&results))
    }

    fn fetch_page(&mut self, url: &str) -> Result<String, String> {
        if !self.web { return Err("Web access is turned off in Settings.".into()); }
        web::fetch_page_text(url, 6000)
    }

    fn browser(&mut self, action: &str, args: &[String]) -> Result<String, String> {
        if !self.browser_on { return Err("The AI browser is turned off in Settings > Connections.".into()); }
        self.card_image = None; // a picture belongs only to the step that took it
        let st = self.app.state::<AppState>();
        let r = match action {
            "browser_open" => st.with_browser(|b| { b.navigate(&args[0])?; b.read() }),
            "browser_read" => st.with_browser(|b| b.read()),
            "browser_tab" => st.with_browser(|b| {
                let a = args[0].trim();
                let (verb, rest) = a.split_once(char::is_whitespace).map(|(v, r)| (v.to_lowercase(), r.trim().to_string())).unwrap_or((a.to_lowercase(), String::new()));
                let n = || rest.trim_start_matches('#').parse::<usize>().ok().filter(|n| *n >= 1).map(|n| n - 1).ok_or_else(|| "Give the tab number, for example 'switch 2' (see 'list').".to_string());
                match verb.as_str() {
                    "new" | "open" => { b.new_tab(Some(&rest).filter(|r| !r.is_empty()).map(|r| r.as_str()), false)?; Ok(format!("Opened a new tab.\n{}\n\n{}", b.tabs_text()?, if rest.is_empty() { String::new() } else { b.read()? })) }
                    "switch" | "go" | "show" => { b.switch_tab(n()?)?; Ok(format!("Switched.\n{}\n\n{}", b.tabs_text()?, b.read()?)) }
                    "close" => { b.close_tab(n()?)?; Ok(format!("Closed.\n{}", b.tabs_text()?)) }
                    _ => Ok(format!("Open tabs:\n{}", b.tabs_text()?)),
                }
            }),
            "browser_scroll" => st.with_browser(|b| b.scroll_page(&args[0])),
            "browser_press" => st.with_browser(|b| { b.press(args[0].trim())?; let i = b.info()?; Ok(format!("Pressed {}. Now on: {} ({})", args[0].trim(), i.title, i.url)) }),
            "browser_click" => st.with_browser(|b| { let r = b.click(&args[0])?; Ok(format!("{r}\n{}", b.read().unwrap_or_default())) }),
            "browser_type" => st.with_browser(|b| { let r = b.type_text(&args[0], &args[1])?; Ok(format!("{r}\n{}", b.read().unwrap_or_default())) }),
            "browser_screenshot" => {
                // A screenshot of an empty tab helps nobody: say what to do instead.
                let (blank, shot, text) = st.with_browser(|b| {
                    let i = b.info()?;
                    if i.url == "about:blank" || i.url.is_empty() { return Ok((true, String::new(), String::new())); }
                    Ok((false, b.screenshot_settled()?, b.read()?))
                })?;
                if blank { return Err("No page is open in the browser yet. Call browser_open with the address first, then take the screenshot.".into()); }
                // The user sees every screenshot in the chat (as in Claude), whatever model is answering.
                match crate::store_picture(&st.images_dir(), &shot) { Ok(name) => self.card_image = Some(name), Err(e) => snugbolt_runtime::applog::log("WARN", &format!("screenshot not stored: {e}")) }
                if self.vision {
                    self.pending_image = Some(shot);
                    Ok("The screenshot is shown to the user in the chat and follows as a picture in the next message. The page text is also here:\n".to_string() + &text.chars().take(1500).collect::<String>())
                } else {
                    Ok(format!("The screenshot is shown to the user in the chat. This model cannot see pictures, so here is the page as text:\n{text}"))
                }
            }
            other => Err(format!("unknown browser action: {other}")),
        };
        // With no browser panel, the user follows the AI through a small picture of the page after each action it takes
        // (shown on the step's card; never sent to the model). An explicit screenshot already carries its own picture.
        if r.is_ok() && self.card_image.is_none() && matches!(action, "browser_open" | "browser_click" | "browser_type" | "browser_press" | "browser_scroll" | "browser_tab") {
            if let Ok(shot) = st.with_browser(|b| { let i = b.info()?; if i.url == "about:blank" { Err(String::new()) } else { b.screenshot() } }) {
                if let Ok(name) = crate::store_picture(&st.images_dir(), &shot) { self.card_image = Some(name); }
            }
        }
        r
    }

    fn helper(&mut self, task: &str) -> Result<String, String> {
        use snugbolt_core::{agent::{run_agent_with, ChatMsg}, permissions::Posture, tools::{Mode, ToolFlags}, workspace::Workspace};
        let model = self.helper_model.clone().ok_or("No helper model is chosen in Settings > AI & Models.")?;
        let st = self.app.state::<AppState>();
        let base = st.ensure_helper(&model)?;
        let ws = match &self.root { Some(r) => Workspace::new(vec![r.clone()]), None => Workspace::default() };
        let mode = if ws.roots().is_empty() { Mode::Chat } else { Mode::Code };
        let mut client = snugbolt_runtime::llm::ChatClient::local(base, st.cancel.clone());
        client.temperature = 0.2;
        client.thinking = Some(false);
        client.max_tokens = Some(500);
        let mut mini = MiniHost { cancel: st.cancel.clone() };
        let mut msgs = vec![
            ChatMsg::new("system", "You are a helper for another AI. Do only the task you are given. Use your tools to read files if you need to (you cannot change anything). Reply with at most 8 short lines of facts, no preamble."),
            ChatMsg::new("user", task),
        ];
        let flags = ToolFlags { web: false, interpreter: false, browser: false, helper: false, recoveries: 1, ctx_tokens: 8192 };
        let out = run_agent_with(&mut client, &mut mini, &ws, mode, Posture::Plan, 6, flags, &mut msgs)?;
        let text: String = out.final_text.trim().chars().take(1500).collect();
        Ok(if text.is_empty() { "(the helper had nothing to report)".into() } else { format!("Helper report (from a small model, check anything important):\n{text}") })
    }

    fn take_browser_image(&mut self) -> Option<String> { self.pending_image.take() }
    fn take_card_image(&mut self) -> Option<String> { self.card_image.take() }
}
