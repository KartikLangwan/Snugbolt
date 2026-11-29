#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod host;

use host::{AppState, DownloadEvent, FlagGuard, InstallEvent};
use serde::Serialize;
use snugbolt_core::{
    agent::{run_agent_with, ChatMsg, StreamEvent},
    fit::{estimate_fit, Fit},
    paths,
    permissions::Posture,
    prompt::{build_system_prompt, build_system_prompt_for, estimate_tokens},
    store::{Chat, Message, Store},
    tools::{Mode, ToolFlags},
    workspace::{Entry, Workspace},
};
use snugbolt_runtime::{engine::{Engine, EngineOpts}, hardware::{self, Hardware}, hf, install, llm::ChatClient};
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{ipc::Channel, AppHandle, Manager};

type Res<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String { e.to_string() }
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

// ---------- app + chats ----------
#[derive(Serialize)]
struct AppInfo { name: &'static str, version: &'static str, portable: bool, tagline: &'static str, data_dir: String }

#[tauri::command]
fn app_info(st: tauri::State<AppState>) -> AppInfo {
    AppInfo { name: snugbolt_core::APP_NAME, version: env!("CARGO_PKG_VERSION"), portable: st.portable, tagline: snugbolt_core::TAGLINE, data_dir: st.data_dir.display().to_string() }
}
#[tauri::command]
fn list_chats(st: tauri::State<AppState>) -> Res<Vec<Chat>> { st.store.lock().unwrap().list_chats().map_err(err) }
#[tauri::command]
fn create_chat(st: tauri::State<AppState>, title: String, mode: String) -> Res<Chat> { st.store.lock().unwrap().create_chat(&title, &mode, now()).map_err(err) }
#[tauri::command]
fn rename_chat(st: tauri::State<AppState>, id: i64, title: String) -> Res<()> { st.store.lock().unwrap().rename_chat(id, &title).map_err(err) }
#[tauri::command]
fn delete_chat(st: tauri::State<AppState>, id: i64) -> Res<()> { st.store.lock().unwrap().delete_chat(id).map_err(err) }
#[tauri::command]
fn list_messages(st: tauri::State<AppState>, chat_id: i64) -> Res<Vec<Message>> { st.store.lock().unwrap().messages(chat_id).map_err(err) }
#[tauri::command]
fn pin_chat(st: tauri::State<AppState>, id: i64, pinned: bool) -> Res<()> { st.store.lock().unwrap().set_pinned(id, pinned).map_err(err) }
#[tauri::command(async)]
fn search_chats(st: tauri::State<AppState>, query: String) -> Res<Vec<snugbolt_core::store::SearchHit>> { st.store.lock().unwrap().search(&query, 30).map_err(err) }
#[tauri::command]
fn clear_all_data(st: tauri::State<AppState>) -> Res<()> {
    st.store.lock().unwrap().clear_all().map_err(err)?;
    let _ = std::fs::remove_dir_all(st.images_dir()); // pictures belong to the chats that were just erased
    Ok(())
}

#[derive(Serialize)]
struct PromptInfo { text: String, tokens: usize }
#[tauri::command]
fn system_prompt(date: String, mode: String) -> PromptInfo {
    let text = build_system_prompt(&date, if mode == "code" { Mode::Code } else { Mode::Chat });
    PromptInfo { tokens: estimate_tokens(&text), text }
}
#[tauri::command]
fn model_fit(model_bytes: u64, vram_bytes: u64, ram_bytes: u64) -> Fit { estimate_fit(model_bytes, vram_bytes, ram_bytes) }

// ---------- hardware + engine ----------
#[tauri::command(async)]
fn hardware_info(st: tauri::State<AppState>) -> Hardware {
    st.hardware.lock().unwrap().get_or_insert_with(hardware::detect).clone()
}

#[derive(Serialize)]
struct EngineStatus { installed: bool, version: Option<String>, running: bool, model: Option<String>, loading: bool, load_ms: u128 }

#[tauri::command]
fn engine_status(st: tauri::State<AppState>) -> EngineStatus {
    let mut g = st.engine.lock().unwrap();
    let running = g.as_mut().map(|e| e.is_running()).unwrap_or(false);
    EngineStatus {
        installed: st.find_binary().is_some(),
        version: st.engine_version(),
        running,
        model: if running { g.as_ref().and_then(|e| e.model.file_name().map(|n| n.to_string_lossy().into_owned())) } else { None },
        loading: st.loading.load(Ordering::Relaxed),
        load_ms: g.as_ref().map(|e| e.load_ms).unwrap_or(0),
    }
}

#[tauri::command(async)]
fn engine_install(st: tauri::State<AppState>, backend: String, on_event: Channel<InstallEvent>) -> Res<String> {
    let hw = st.hardware.lock().unwrap().get_or_insert_with(hardware::detect).clone();
    let chosen = match backend.as_str() {
        "cuda" => install::Backend::Cuda,
        "vulkan" => install::Backend::Vulkan,
        "cpu" => install::Backend::Cpu,
        _ => install::choose_backend(hw.gpu_name.is_some(), cfg!(windows)),
    };
    if st.installing.swap(true, Ordering::SeqCst) { return Err("The engine is already being installed.".into()); }
    let _install_guard = FlagGuard(&st.installing);
    st.install_cancel.store(false, Ordering::Relaxed);
    let say = |stage: &str, done: u64, total: u64| { let _ = on_event.send(InstallEvent { stage: stage.into(), done, total }); };
    say("check", 0, 0);
    let (tag, assets) = install::latest_release()?;
    let (main, rt) = install::pick_windows_assets(&assets, chosen).ok_or("No matching llama.cpp build was found for this PC. You can point Snugbolt at your own llama-server in Settings.")?;
    let dest = st.data_dir.join("engine").join(format!("{tag}-{chosen:?}").to_lowercase());
    let tmp = st.data_dir.join("engine").join("download");
    std::fs::create_dir_all(&tmp).map_err(err)?;
    for (label, asset) in std::iter::once(("engine", main)).chain(rt.into_iter().map(|a| ("runtime", a))) {
        let zip = tmp.join(&asset.name);
        install::download_to(&asset.url, &zip, &st.install_cancel, &mut |d, t| say(label, d, t))?;
        say("unpack", 0, 0);
        install::unzip(&zip, &dest)?;
        let _ = std::fs::remove_file(&zip);
    }
    std::fs::write(st.data_dir.join("engine").join("version.txt"), format!("{tag} ({chosen:?})")).map_err(err)?;
    say("done", 1, 1);
    Ok(tag)
}

#[tauri::command]
fn cancel_install(st: tauri::State<AppState>) { st.install_cancel.store(true, Ordering::Relaxed); }

// ---------- local models ----------
#[derive(Serialize)]
struct LocalModel { id: String, path: String, size_bytes: u64, external: bool, vision: bool }

#[tauri::command]
fn list_models(st: tauri::State<AppState>) -> Vec<LocalModel> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(st.models_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().into_owned();
            if fname.to_lowercase().ends_with(".mmproj.gguf") { continue; } // vision projector, shown with its model
            if p.extension().map(|x| x.eq_ignore_ascii_case("gguf")).unwrap_or(false) {
                out.push(LocalModel { id: fname, path: p.display().to_string(), size_bytes: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0), external: false, vision: snugbolt_runtime::engine::mmproj_for(&p).is_some() });
            }
        }
    }
    for p in st.external_models() {
        let pb = PathBuf::from(&p);
        if pb.exists() {
            out.push(LocalModel { id: pb.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(p.clone()), size_bytes: pb.metadata().map(|m| m.len()).unwrap_or(0), vision: snugbolt_runtime::engine::mmproj_for(&pb).is_some(), path: p, external: true });
        }
    }
    out.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()));
    out
}

#[tauri::command]
fn import_model(st: tauri::State<AppState>, path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    if !p.is_file() || !p.extension().map(|x| x.eq_ignore_ascii_case("gguf")).unwrap_or(false) { return Err("Choose a .gguf model file.".into()); }
    let mut v = st.external_models();
    if !v.contains(&path) { v.push(path); }
    st.save_external_models(&v)
}

#[tauri::command]
fn delete_model(st: tauri::State<AppState>, path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    let mut ext = st.external_models();
    if ext.contains(&path) {
        ext.retain(|x| x != &path);
        return st.save_external_models(&ext); // imported files are only un-listed, never deleted
    }
    if p.parent() != Some(st.models_dir().as_path()) { return Err("That file is not in the Snugbolt models folder.".into()); }
    std::fs::remove_file(p).map_err(err)
}

#[tauri::command(async)]
fn hf_search(query: String, token: Option<String>) -> Res<Vec<hf::HfModel>> { hf::search(&query, token.as_deref()) }
#[tauri::command(async)]
fn hf_files(repo: String, token: Option<String>) -> Res<Vec<hf::HfFile>> { hf::files(&repo, token.as_deref()) }

#[tauri::command(async)]
fn download_model(st: tauri::State<AppState>, repo: String, file: String, save_as: Option<String>, token: Option<String>, on_event: Channel<DownloadEvent>) -> Res<String> {
    let id = format!("{repo}/{}", save_as.as_deref().unwrap_or(&file));
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut d = st.downloads.lock().unwrap();
        if d.contains_key(&id) { return Err("This file is already downloading.".into()); }
        d.insert(id.clone(), cancel.clone());
    }
    let send = |state: &str, done: u64, total: u64, error: Option<String>| { let _ = on_event.send(DownloadEvent { id: id.clone(), done, total, state: state.into(), error }); };
    send("running", 0, 0, None);
    let r = hf::download(&repo, &file, save_as.as_deref(), &st.models_dir(), token.as_deref(), &cancel, &mut |p| send("running", p.done, p.total, None));
    st.downloads.lock().unwrap().remove(&id);
    match r {
        Ok(p) => { send("done", 1, 1, None); Ok(p.display().to_string()) }
        Err(e) if e == "cancelled" => { send("cancelled", 0, 0, None); Err(e) }
        Err(e) => { send("error", 0, 0, Some(e.clone())); Err(e) }
    }
}

#[tauri::command]
fn cancel_download(st: tauri::State<AppState>, id: String) {
    if let Some(c) = st.downloads.lock().unwrap().get(&id) { c.store(true, Ordering::Relaxed); }
}

#[tauri::command(async)]
fn load_model(st: tauri::State<AppState>, path: String, ctx: u32, idle_minutes: u32, threads: u32, flash_attn: bool) -> Res<u64> {
    if st.busy.load(Ordering::SeqCst) { return Err("An answer is being written. Press Stop first, then change the model.".into()); }
    if st.loading.load(Ordering::SeqCst) { return Err("A model is already loading.".into()); }
    let bin = st.find_binary().ok_or("The engine is not installed yet. Open Models and install it first.")?;
    st.loading.store(true, Ordering::Relaxed);
    if let Some(mut old) = st.engine.lock().unwrap().take() { old.stop(); }
    let opts = EngineOpts { ctx: ctx.clamp(512, 131072), threads, flash_attn, idle_minutes };
    let r = Engine::start(&bin, &PathBuf::from(&path), &opts, &st.data_dir.join("logs"), 300);
    st.loading.store(false, Ordering::Relaxed);
    match r {
        Ok(e) => { let ms = e.load_ms as u64; *st.opts.lock().unwrap() = opts; *st.engine.lock().unwrap() = Some(e); Ok(ms) }
        Err(e) => { snugbolt_runtime::applog::error(&format!("model load failed: {e}")); Err(e.to_string()) }
    }
}

#[tauri::command]
fn unload_model(st: tauri::State<AppState>) -> Res<()> {
    if st.busy.load(Ordering::SeqCst) { return Err("An answer is being written. Press Stop first, then unload the model.".into()); }
    if let Some(mut e) = st.engine.lock().unwrap().take() { e.stop(); }
    Ok(())
}

#[derive(Serialize)]
struct RecommendResult { picks: Vec<snugbolt_core::recommend::Pick>, default_repo: Option<String>, hardware: Hardware }

/// Look up the curated models on Hugging Face (in parallel) and pick what fits this PC.
#[tauri::command(async)]
fn recommend_models(st: tauri::State<AppState>, token: Option<String>) -> Res<RecommendResult> {
    use snugbolt_core::recommend::{recommend, File, CANDIDATES};
    let hw = st.hardware.lock().unwrap().get_or_insert_with(hardware::detect).clone();
    let handles: Vec<_> = CANDIDATES.iter().map(|c| {
        let (repo, tok) = (c.repo, token.clone());
        std::thread::spawn(move || hf::files_all(repo, tok.as_deref()))
    }).collect();
    let mut items = Vec::new();
    let mut first_err = None;
    for (c, h) in CANDIDATES.iter().zip(handles) {
        match h.join() {
            Ok(Ok(files)) => items.push((*c, files.into_iter().map(|f| File { name: f.name, size: f.size_bytes }).collect())),
            Ok(Err(e)) => { first_err.get_or_insert(e); }
            Err(_) => {}
        }
    }
    if items.is_empty() { return Err(first_err.unwrap_or_else(|| "Could not look up models.".into())); }
    let r = recommend(items, hw.vram_mb * 1024 * 1024, hw.ram_mb * 1024 * 1024);
    Ok(RecommendResult { picks: r.picks, default_repo: r.default_repo, hardware: hw })
}

#[tauri::command(async)]
fn benchmark_model(st: tauri::State<AppState>) -> Res<snugbolt_runtime::llm::Bench> {
    if st.busy.swap(true, Ordering::SeqCst) { return Err("An answer is being written. Try again when it finishes.".into()); }
    let _g = FlagGuard(&st.busy);
    let base = st.engine.lock().unwrap().as_mut().and_then(|e| if e.is_running() { Some(e.base_url()) } else { None }).ok_or("Load a model first.")?;
    snugbolt_runtime::llm::benchmark(&base)
}

// ---------- workspaces (Code mode) ----------
#[tauri::command]
fn list_workspaces(st: tauri::State<AppState>) -> Vec<String> { st.workspaces() }
#[tauri::command]
fn add_workspace(st: tauri::State<AppState>, path: String) -> Res<Vec<String>> {
    let p = dunce::canonicalize(&path).map_err(|_| "That folder does not exist.".to_string())?;
    if !p.is_dir() { return Err("Choose a folder.".into()); }
    let mut v = st.workspaces();
    let s = p.display().to_string();
    if !v.contains(&s) { v.push(s); }
    st.save_workspaces(&v)?;
    Ok(v)
}
#[tauri::command]
fn remove_workspace(st: tauri::State<AppState>, path: String) -> Res<Vec<String>> {
    let mut v = st.workspaces();
    v.retain(|x| x != &path);
    st.save_workspaces(&v)?;
    Ok(v)
}
#[tauri::command]
fn workspace_dir(root: String, rel: String) -> Res<Vec<Entry>> {
    Workspace::new(vec![PathBuf::from(root)]).list_dir(&rel).map_err(err)
}

// ---------- chat ----------
#[tauri::command]
fn approve_tool(st: tauri::State<AppState>, id: String, allow: bool) {
    if let Some(tx) = st.approvals.lock().unwrap().get(&id) { let _ = tx.send(allow); }
}
#[tauri::command]
fn cancel_chat(st: tauri::State<AppState>) { st.cancel.store(true, Ordering::Relaxed); }

// ---------- cloud providers (secondary; the user's own key, kept in the OS keychain) ----------
#[derive(Serialize)]
struct ProviderInfo { provider: snugbolt_runtime::cloud::Provider, has_key: bool }

fn provider_infos(st: &AppState) -> Vec<ProviderInfo> {
    st.providers().into_iter().map(|p| {
        let has_key = st.secrets.get(&snugbolt_runtime::secrets::provider_key_id(&p.id)).ok().flatten().is_some();
        ProviderInfo { provider: p, has_key }
    }).collect()
}

#[tauri::command]
fn cloud_list(st: tauri::State<AppState>) -> Vec<ProviderInfo> { provider_infos(&st) }

#[tauri::command]
fn cloud_save(st: tauri::State<AppState>, providers: Vec<snugbolt_runtime::cloud::Provider>) -> Res<Vec<ProviderInfo>> {
    let mut seen = std::collections::HashSet::new();
    let mut clean = Vec::new();
    for mut p in providers {
        p.models.retain(|m| !m.trim().is_empty());
        p.models.iter_mut().for_each(|m| *m = m.trim().to_string());
        snugbolt_runtime::cloud::validate(&p)?;
        if !seen.insert(p.id.clone()) { return Err(format!("Two providers share the name \"{}\".", p.id)); }
        clean.push(p);
    }
    // A removed provider takes its key with it.
    for old in st.providers() {
        if !clean.iter().any(|p| p.id == old.id) { let _ = st.secrets.delete(&snugbolt_runtime::secrets::provider_key_id(&old.id)); }
    }
    st.save_providers(&clean).map_err(err)?;
    Ok(provider_infos(&st))
}

/// Store the key in the keychain. It is never returned to the page and never written anywhere else.
#[tauri::command]
fn cloud_set_key(st: tauri::State<AppState>, id: String, key: String) -> Res<()> {
    if !st.providers().iter().any(|p| p.id == id) { return Err("Unknown provider.".into()); }
    let k = snugbolt_runtime::secrets::clean_key(&key)?;
    st.secrets.set(&snugbolt_runtime::secrets::provider_key_id(&id), &k)
}

#[tauri::command]
fn cloud_clear_key(st: tauri::State<AppState>, id: String) -> Res<()> { st.secrets.delete(&snugbolt_runtime::secrets::provider_key_id(&id)) }

#[tauri::command(async)]
fn cloud_fetch_models(st: tauri::State<AppState>, id: String) -> Res<Vec<String>> {
    let p = st.providers().into_iter().find(|p| p.id == id).ok_or("Unknown provider.")?;
    let key = st.secrets.get(&snugbolt_runtime::secrets::provider_key_id(&id))?.ok_or("Add this provider's API key first.")?;
    snugbolt_runtime::cloud::fetch_models(&p.base_url, &key)
}

// ---------- MCP servers ----------
#[derive(Serialize)]
struct McpServerInfo { config: snugbolt_runtime::mcp::ServerConfig, running: bool, error: Option<String>, tools: Vec<McpToolInfo> }
#[derive(Serialize)]
struct McpToolInfo { name: String, description: String }

fn mcp_info(st: &AppState) -> Vec<McpServerInfo> {
    let running = st.mcp.lock().unwrap();
    let errors = st.mcp_errors.lock().unwrap();
    st.mcp_configs().into_iter().map(|config| {
        let cl = running.get(&config.name);
        let tools = cl.map(|c| c.lock().unwrap().tools.iter().map(|t| McpToolInfo { name: t.name.clone(), description: t.description.chars().take(160).collect() }).collect()).unwrap_or_default();
        McpServerInfo { running: cl.is_some(), error: errors.get(&config.name).cloned(), tools, config }
    }).collect()
}

#[tauri::command]
fn mcp_list(st: tauri::State<AppState>) -> Vec<McpServerInfo> { mcp_info(&st) }

/// Save the list, then start/stop servers to match. Returns the new state (errors are shown per server).
#[tauri::command(async)]
fn mcp_save(st: tauri::State<AppState>, servers: Vec<snugbolt_runtime::mcp::ServerConfig>) -> Res<Vec<McpServerInfo>> {
    let mut seen = std::collections::HashSet::new();
    for c in &servers {
        snugbolt_runtime::mcp::validate_config(c)?;
        if !seen.insert(snugbolt_runtime::mcp::sanitize(&c.name).to_lowercase()) { return Err(format!("Two servers are called \"{}\". Names must be different.", c.name)); }
    }
    st.save_mcp_configs(&servers).map_err(err)?;
    st.mcp_sync();
    Ok(mcp_info(&st))
}

#[tauri::command]
fn mcp_import(text: String) -> Res<Vec<snugbolt_runtime::mcp::ServerConfig>> { snugbolt_runtime::mcp::import_json(&text) }

// ---------- pictures ----------
const MAX_PICTURES_SENT: usize = 4;
/// Rough context cost of one downscaled picture.
const IMAGE_TOKENS: usize = 700;
const MAX_IMAGE_BYTES: usize = 3_000_000;

fn safe_image_name(n: &str) -> bool {
    !n.is_empty() && n.len() < 80 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_') && !n.starts_with('.') && (n.ends_with(".jpg") || n.ends_with(".png") || n.ends_with(".webp"))
}

fn load_image_data_url(dir: &std::path::Path, name: &str) -> Result<String, String> {
    use base64::Engine as _;
    if !safe_image_name(name) { return Err("bad picture name".into()); }
    let bytes = std::fs::read(dir.join(name)).map_err(|_| "picture not found".to_string())?;
    let mime = if name.ends_with(".png") { "image/png" } else if name.ends_with(".webp") { "image/webp" } else { "image/jpeg" };
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Store a picture chosen in the UI (already downscaled there) and return its file name.
#[tauri::command]
fn save_image(st: tauri::State<AppState>, data_url: String) -> Res<String> {
    use base64::Engine as _;
    let (head, b64) = data_url.split_once(',').ok_or("not a picture")?;
    let ext = if head.starts_with("data:image/jpeg") { "jpg" } else if head.starts_with("data:image/png") { "png" } else if head.starts_with("data:image/webp") { "webp" } else { return Err("Only JPEG, PNG and WebP pictures are supported.".into()) };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| "The picture could not be read.".to_string())?;
    if bytes.len() > MAX_IMAGE_BYTES { return Err("That picture is too large.".into()); }
    let dir = st.images_dir();
    std::fs::create_dir_all(&dir).map_err(err)?;
    let name = format!("p{:x}-{}.{ext}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0), bytes.len());
    std::fs::write(dir.join(&name), bytes).map_err(err)?;
    Ok(name)
}

/// A picture dropped onto the window: read the file so the page can shrink it before it is stored.
#[tauri::command(async)]
fn read_image_path(path: String) -> Res<String> {
    use base64::Engine as _;
    let p = PathBuf::from(&path);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mime = match ext.as_str() { "jpg" | "jpeg" => "image/jpeg", "png" => "image/png", "webp" => "image/webp", "gif" => "image/gif", "bmp" => "image/bmp", _ => return Err("Not a picture file.".into()) };
    let meta = std::fs::metadata(&p).map_err(|_| "Cannot open that picture.".to_string())?;
    if meta.len() > 25_000_000 { return Err("That picture is too large.".into()); }
    let bytes = std::fs::read(&p).map_err(|_| "Cannot open that picture.".to_string())?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

#[tauri::command]
fn read_image(st: tauri::State<AppState>, name: String) -> Res<String> { load_image_data_url(&st.images_dir(), &name) }

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendOpts {
    chat_id: i64,
    mode: String,
    text: String,
    posture: String,
    date: String,
    temperature: f32,
    web: bool,
    search_engine: String,
    /// Re-run the last user message: drop the old answer instead of adding a new user message.
    #[serde(default)]
    regenerate: bool,
    /// Edit and resend: delete this message and everything after it, then send the new text.
    #[serde(default)]
    edit_from: Option<i64>,
    #[serde(default)]
    max_steps: Option<usize>,
    #[serde(default)]
    cmd_timeout_secs: Option<u64>,
    #[serde(default)]
    project_instructions: bool,
    /// "auto" | "on" | "off" for reasoning models.
    #[serde(default)]
    think: Option<String>,
    #[serde(default = "yes")]
    interpreter: bool,
    #[serde(default)]
    custom_instructions: Option<String>,
    /// Send this answer to a cloud provider instead of the local engine (only when the user chose so).
    #[serde(default)]
    cloud: Option<CloudSel>,
}

#[derive(serde::Deserialize, Clone)]
struct CloudSel { provider: String, model: String }

fn yes() -> bool { true }

#[tauri::command(async)]
fn chat_send(app: AppHandle, opts: SendOpts, on_event: Channel<StreamEvent>) -> Res<()> {
    let st = app.state::<AppState>();
    // One answer at a time: there is one engine slot, and mixed output would be worse than waiting.
    if st.busy.swap(true, Ordering::SeqCst) {
        let _ = on_event.send(StreamEvent::Error { message: "Another answer is still being written. Wait for it, or press Stop.".into() });
        return Ok(());
    }
    let _guard = FlagGuard(&st.busy);
    st.cancel.store(false, Ordering::Relaxed);
    let m = if opts.mode == "code" { Mode::Code } else { Mode::Chat };
    let posture = match opts.posture.as_str() { "plan" => Posture::Plan, "accept_edits" => Posture::AcceptEdits, "full" => Posture::Full, _ => Posture::Ask };

    {
        let store = st.store.lock().unwrap();
        if opts.regenerate { store.delete_after_last_user(opts.chat_id).map_err(err)?; }
        else {
            if let Some(from) = opts.edit_from { store.delete_from(opts.chat_id, from).map_err(err)?; }
            let saved = store.add_message(opts.chat_id, "user", &opts.text, "local", now()).map_err(err)?;
            let _ = on_event.send(StreamEvent::Saved { id: saved.id });
        }
    }
    // Local engine unless the user explicitly chose a cloud model for this message. There is no automatic
    // switch between the two: a failure is shown, never silently retried somewhere else.
    let mut cloud_client: Option<(ChatClient, String)> = None;
    let mut base = String::new();
    if let Some(sel) = &opts.cloud {
        let Some(p) = st.providers().into_iter().find(|p| p.id == sel.provider) else {
            let _ = on_event.send(StreamEvent::Error { message: "That cloud provider was removed. Pick a model again.".into() });
            return Ok(());
        };
        let key = match st.secrets.get(&snugbolt_runtime::secrets::provider_key_id(&p.id)) {
            Ok(Some(k)) => k,
            Ok(None) => { let _ = on_event.send(StreamEvent::Error { message: format!("No API key saved for {}. Add it in Settings > Cloud.", p.name) }); return Ok(()); }
            Err(e) => { let _ = on_event.send(StreamEvent::Error { message: e }); return Ok(()); }
        };
        cloud_client = Some((ChatClient::cloud(&p.base_url, key, sel.model.clone(), st.cancel.clone()), p.name));
    } else {
        let b = st.engine.lock().unwrap().as_mut().and_then(|e| if e.is_running() { Some(e.base_url()) } else { None });
        let Some(b) = b else {
            let _ = on_event.send(StreamEvent::Error { message: "No model is loaded. Pick a model at the bottom of the chat (or open Models to download one).".into() });
            return Ok(());
        };
        base = b;
    }
    let is_cloud = cloud_client.is_some();

    // History: user/assistant text only, newest kept, trimmed to ~60% of the context window.
    let ctx = if is_cloud { 64_000 } else { st.opts.lock().unwrap().ctx as usize };
    let history = st.store.lock().unwrap().messages(opts.chat_id).map_err(err)?;
    let mut msgs: Vec<ChatMsg> = history.iter().filter(|h| h.role == "user" || h.role == "assistant").map(|h| ChatMsg::new(&h.role, &h.content)).collect();
    // Pictures: only the newest few are sent (each costs context); older ones become a short note.
    let engine_sees = is_cloud || st.engine.lock().unwrap().as_ref().map(|e| snugbolt_runtime::engine::mmproj_for(&e.model).is_some()).unwrap_or(false);
    let mut pics_left = MAX_PICTURES_SENT;
    let mut image_cost = 0usize;
    for m in msgs.iter_mut().rev() {
        if m.role != "user" { continue; }
        let (text, names) = snugbolt_core::agent::split_image_markers(&m.content);
        if names.is_empty() { continue; }
        let mut note = String::new();
        for n in names.iter().rev() {
            if pics_left == 0 { note.push_str("[an earlier picture is not included]\n"); continue; }
            if !engine_sees {
                let _ = on_event.send(StreamEvent::Error { message: "This model cannot see pictures. Pick a vision model (the eye icon in Models), or remove the picture from the message.".into() });
                return Ok(());
            }
            match load_image_data_url(&st.images_dir(), n) {
                Ok(u) => { m.images.insert(0, u); pics_left -= 1; image_cost += IMAGE_TOKENS; }
                Err(_) => note.push_str("[a picture is no longer available]\n"),
            }
        }
        m.content = format!("{note}{text}").trim().to_string();
    }
    let _ = image_cost;
    if st.mcp_configs().iter().any(|c| c.enabled) { st.mcp_sync(); }
    let flags = ToolFlags { web: opts.web, interpreter: opts.interpreter };
    let mut sys = build_system_prompt_for(&opts.date, m, flags);
    if let Some(ci) = opts.custom_instructions.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        sys.push_str(&format!("\nThe user's own instructions:\n{}", ci.chars().take(2500).collect::<String>()));
    }
    if m == Mode::Code && opts.project_instructions {
        let ws0 = Workspace::new(st.workspaces().into_iter().map(PathBuf::from).collect());
        if let Some((name, text)) = ws0.project_instructions(1500) { sys.push_str(&format!("\nProject notes from {name} (follow them):\n{text}")); }
    }
    let mut budget = (ctx * 6 / 10).saturating_sub(estimate_tokens(&sys) + 400 + image_cost);
    let mut keep = 0usize;
    for h in msgs.iter().rev() { let t = estimate_tokens(&h.content); if t > budget && keep > 0 { break; } budget = budget.saturating_sub(t); keep += 1; }
    let start = msgs.len() - keep;
    let mut convo = vec![ChatMsg::new("system", &sys)];
    convo.extend(msgs.drain(start..));

    let ws = if m == Mode::Code { Workspace::new(st.workspaces().into_iter().map(PathBuf::from).collect()) } else { Workspace::default() };
    let (mut client, origin) = match cloud_client.take() { Some((c, name)) => (c, format!("cloud:{name}")), None => (ChatClient::local(base, st.cancel.clone()), "local".to_string()) };
    client.temperature = opts.temperature.clamp(0.0, 2.0);
    if !is_cloud { client.thinking = match opts.think.as_deref() { Some("on") => Some(true), Some("off") => Some(false), _ => None }; }
    let mut host = host::TauriHost::new(app.clone(), opts.chat_id, on_event.clone(), ws.roots().first().cloned(), opts.web, opts.search_engine.clone(), std::time::Duration::from_secs(opts.cmd_timeout_secs.unwrap_or(120).clamp(5, 1800)));
    host.origin = origin;

    let t0 = std::time::Instant::now();
    let result = run_agent_with(&mut client, &mut host, &ws, m, posture, opts.max_steps.unwrap_or(m.max_steps()), flags, &mut convo);
    host.flush_segment();
    match result {
        Ok(out) => {
            let ms = t0.elapsed().as_millis() as u64;
            let tps = if ms > 0 { out.tokens as f32 / (ms as f32 / 1000.0) } else { 0.0 };
            let _ = on_event.send(StreamEvent::Done { tokens: out.tokens, tps, ms });
        }
        Err(e) => { snugbolt_runtime::applog::error(&format!("chat failed: {e}")); let _ = on_event.send(StreamEvent::Error { message: snugbolt_runtime::llm::friendly(&e) }); }
    }
    Ok(())
}

// ---------- diagnostics ----------
#[tauri::command]
fn read_log(st: tauri::State<AppState>, kind: String, lines: Option<usize>) -> String {
    let n = lines.unwrap_or(200).min(2000);
    match kind.as_str() {
        "engine" => snugbolt_runtime::applog::tail_of(&std::fs::read_to_string(st.data_dir.join("logs").join("llama-server.log")).unwrap_or_default(), n),
        _ => snugbolt_runtime::applog::tail(n),
    }
}

#[tauri::command]
fn log_frontend(level: String, message: String) {
    snugbolt_runtime::applog::log(if level == "error" { "UI-ERROR" } else { "UI" }, &message);
}

/// A text report to paste into a bug report. Contains versions, hardware and recent log lines, never chats.
#[tauri::command(async)]
fn diagnostics(st: tauri::State<AppState>) -> String {
    let hw = st.hardware.lock().unwrap().get_or_insert_with(hardware::detect).clone();
    let (running, model) = { let mut g = st.engine.lock().unwrap(); let r = g.as_mut().map(|e| e.is_running()).unwrap_or(false); (r, g.as_ref().and_then(|e| e.model.file_name().map(|n| n.to_string_lossy().into_owned()))) };
    let engine_log = std::fs::read_to_string(st.data_dir.join("logs").join("llama-server.log")).unwrap_or_default();
    format!(
        "Snugbolt diagnostics\n====================\nVersion: {}\nSystem: {} {}\nInstall type: {}\nCPU: {} ({} threads)\nRAM: {} MB\nGPU: {} ({} MB VRAM)\nEngine installed: {} ({})\nEngine running: {}  Model: {}\n\n--- app log (last 40 lines) ---\n{}\n\n--- engine log (last 40 lines) ---\n{}\n",
        env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH, if st.portable { "portable" } else { "installed" },
        hw.cpu_name, hw.cpu_threads, hw.ram_mb, hw.gpu_name.clone().unwrap_or_else(|| "none detected".into()), hw.vram_mb,
        st.find_binary().is_some(), st.engine_version().unwrap_or_else(|| "unknown version".into()), running, model.unwrap_or_else(|| "none".into()),
        snugbolt_runtime::applog::tail(40), snugbolt_runtime::applog::tail_of(&engine_log, 40),
    )
}

#[tauri::command]
fn net_log() -> Vec<snugbolt_runtime::netlog::NetEvent> { snugbolt_runtime::netlog::recent() }
#[tauri::command]
fn clear_net_log() { snugbolt_runtime::netlog::clear(); }

#[tauri::command(async)]
fn check_update() -> Res<Option<snugbolt_runtime::update::UpdateInfo>> { snugbolt_runtime::update::check(env!("CARGO_PKG_VERSION")) }

// ---------- documents + export ----------
#[derive(Serialize)]
struct Attachment { name: String, text: String, truncated: bool, chars: usize }

const ATTACH_MAX_CHARS: usize = 24_000;

/// Read a text-like document so it can be attached to a message.
#[tauri::command(async)]
fn read_attachment(path: String) -> Res<Attachment> {
    let p = PathBuf::from(&path);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "doc" | "xls" | "ppt") {
        return Err(format!("{name}: old Office formats (.doc, .xls, .ppt) are not supported. Save it as .docx, .xlsx or .pptx (or PDF) and attach that."));
    }
    if snugbolt_runtime::docs::is_document(&ext) {
        let all = snugbolt_runtime::docs::extract_text(&p).map_err(|e| format!("{name}: {e}"))?;
        let truncated = all.chars().count() > ATTACH_MAX_CHARS;
        let text: String = all.chars().take(ATTACH_MAX_CHARS).collect();
        return Ok(Attachment { name, chars: text.chars().count(), text, truncated });
    }
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") {
        return Err(format!("{name}: use \"Attach pictures\" for images."));
    }
    if matches!(ext.as_str(), "zip" | "exe" | "dll" | "gguf" | "mp3" | "mp4") {
        return Err(format!("{name}: only text documents can be attached."));
    }
    let mut f = std::fs::File::open(&p).map_err(|_| format!("Cannot open {name}."))?;
    let mut buf = Vec::new();
    std::io::Read::take(&mut f, 400_000).read_to_end(&mut buf).map_err(err)?;
    if buf.is_empty() { return Err(format!("{name} is empty.")); }
    if buf[..buf.len().min(8192)].contains(&0) { return Err(format!("{name} looks like a binary file, not text.")); }
    let all = String::from_utf8_lossy(&buf).into_owned();
    let truncated = all.chars().count() > ATTACH_MAX_CHARS;
    let text: String = all.chars().take(ATTACH_MAX_CHARS).collect();
    Ok(Attachment { name, chars: text.chars().count(), text, truncated })
}

/// Save text chosen through the native Save dialog (chat export). Only plain text formats.
#[tauri::command]
fn save_text(path: String, content: String) -> Res<()> {
    let p = PathBuf::from(&path);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "md" | "txt" | "json") { return Err("Choose a .md, .txt or .json file name.".into()); }
    if p.parent().map(|d| !d.is_dir()).unwrap_or(true) { return Err("That folder does not exist.".into()); }
    std::fs::write(&p, content).map_err(err)
}

// ---------- Code mode: terminal, git, undo, file search ----------
#[derive(Serialize, Clone)]
struct TermEvent { kind: String, text: String, code: Option<i32> }

/// Run one command for the Terminal tab and stream its output. One at a time.
#[tauri::command(async)]
fn term_run(st: tauri::State<AppState>, root: String, command: String, timeout_secs: Option<u64>, on_event: Channel<TermEvent>) -> Res<()> {
    use snugbolt_core::permissions::{classify_command, CmdClass};
    use snugbolt_runtime::process::{run_shell_stream, Exit};
    let send = |kind: &str, text: &str, code: Option<i32>| { let _ = on_event.send(TermEvent { kind: kind.into(), text: text.into(), code }); };
    if st.term_busy.swap(true, Ordering::SeqCst) { send("err", "A command is already running. Stop it first.", None); send("exit", "", Some(1)); return Ok(()); }
    let _g = FlagGuard(&st.term_busy);
    st.term_cancel.store(false, Ordering::Relaxed);

    let root_path = PathBuf::from(&root);
    if !root_path.is_dir() { send("err", "That folder no longer exists.", None); send("exit", "", Some(1)); return Ok(()); }
    let cwd = st.term_cwd.lock().unwrap().get(&root).cloned().filter(|p| p.is_dir()).unwrap_or_else(|| root_path.clone());
    let cmd = command.trim();

    // `cd` is handled here, because each command runs in its own process.
    if cmd == "cd" || cmd.starts_with("cd ") {
        let target = cmd.strip_prefix("cd").unwrap_or("").trim().trim_matches('"');
        let next = if target.is_empty() { root_path.clone() } else { let t = PathBuf::from(target); if t.is_absolute() { t } else { cwd.join(t) } };
        match dunce::canonicalize(&next) {
            Ok(p) if p.is_dir() => { st.term_cwd.lock().unwrap().insert(root.clone(), p.clone()); send("cwd", &p.display().to_string(), None); send("exit", "", Some(0)); }
            _ => { send("err", &format!("cd: no such folder: {target}"), None); send("exit", "", Some(1)); }
        }
        return Ok(());
    }
    if classify_command(cmd) == CmdClass::Blocked { send("err", "This command is blocked for safety and will not run.", None); send("exit", "", Some(1)); return Ok(()); }

    let timeout = std::time::Duration::from_secs(timeout_secs.unwrap_or(600).clamp(5, 3600));
    match run_shell_stream(cmd, &cwd, timeout, &st.term_cancel, &mut |is_err, line| send(if is_err { "err" } else { "out" }, line, None)) {
        Ok(Exit::Code(c)) => send("exit", "", Some(c)),
        Ok(Exit::Cancelled) => { send("err", "Stopped.", None); send("exit", "", Some(130)); }
        Ok(Exit::TimedOut) => { send("err", &format!("Timed out after {}s and was stopped.", timeout.as_secs()), None); send("exit", "", Some(124)); }
        Err(e) => { send("err", &e, None); send("exit", "", Some(1)); }
    }
    Ok(())
}

#[tauri::command]
fn term_cancel(st: tauri::State<AppState>) { st.term_cancel.store(true, Ordering::Relaxed); }

#[tauri::command]
fn term_cwd(st: tauri::State<AppState>, root: String) -> String {
    st.term_cwd.lock().unwrap().get(&root).map(|p| p.display().to_string()).unwrap_or(root)
}

#[tauri::command(async)]
fn git_status(root: String) -> snugbolt_runtime::git::GitStatus { snugbolt_runtime::git::status(std::path::Path::new(&root)) }

#[tauri::command(async)]
fn git_diff(root: String, path: String, untracked: bool) -> Res<Vec<snugbolt_core::workspace::DiffLine>> { snugbolt_runtime::git::diff(std::path::Path::new(&root), &path, untracked) }

#[tauri::command]
fn workspace_files(root: String, query: String) -> Vec<String> { Workspace::new(vec![PathBuf::from(root)]).find_files(&query, 12) }

/// Undo an applied edit from its saved record, then mark the stored tool card as undone.
#[tauri::command]
fn undo_edit(st: tauri::State<AppState>, chat_id: i64, card_id: String) -> Res<()> {
    if !card_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { return Err("invalid edit id".into()); }
    let file = st.undo_dir().join(format!("{card_id}.json"));
    let rec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).map_err(|_| "Nothing to undo: the undo record is missing.".to_string())?).map_err(err)?;
    let path = PathBuf::from(rec["path"].as_str().ok_or("bad undo record")?);
    let before: Option<String> = rec["before"].as_str().map(String::from);
    let after = rec["after"].as_str().ok_or("bad undo record")?.to_string();
    let ws = Workspace::new(st.workspaces().into_iter().map(PathBuf::from).collect());
    ws.undo(&path, &before, &after).map_err(err)?;
    let _ = std::fs::remove_file(&file);
    // Mark the persisted card as undone so the history stays truthful.
    let store = st.store.lock().unwrap();
    if let Ok(msgs) = store.messages(chat_id) {
        for m in msgs.iter().filter(|m| m.role == "tool") {
            if let Ok(mut card) = serde_json::from_str::<snugbolt_core::agent::ToolCard>(&m.content) {
                if card.id == card_id { card.status = snugbolt_core::agent::CardStatus::Undone; let _ = store.update_message(m.id, &serde_json::to_string(&card).unwrap_or_default()); }
            }
        }
    }
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
            let os_dir = app.path().app_data_dir()?;
            let data_dir = paths::resolve_data_dir(&exe_dir, &os_dir);
            std::fs::create_dir_all(&data_dir)?;
            snugbolt_runtime::applog::init(&data_dir.join("logs"));
            snugbolt_runtime::applog::install_panic_hook();
            snugbolt_runtime::applog::info(&format!("Snugbolt {} started ({} {})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH));
            if snugbolt_runtime::engine::kill_stale(&data_dir.join("logs")) { snugbolt_runtime::applog::info("stopped an engine left over from a previous run"); }
            let store = Store::open(&data_dir.join("chats.db"))?;
            app.manage(AppState::new(store, data_dir, paths::is_portable(&exe_dir)));
            Ok(())
        })
        .on_window_event(|w, ev| {
            // Stop the engine process when the app closes, so no llama-server is left behind.
            if let tauri::WindowEvent::Destroyed = ev {
                if let Some(st) = w.try_state::<AppState>() {
                    if let Some(mut e) = st.engine.lock().unwrap().take() { e.stop(); }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_info, list_chats, create_chat, rename_chat, delete_chat, pin_chat, search_chats, list_messages, clear_all_data, system_prompt, model_fit,
            hardware_info, engine_status, engine_install, cancel_install,
            recommend_models, benchmark_model, list_models, import_model, delete_model, hf_search, hf_files, download_model, cancel_download, load_model, unload_model,
            list_workspaces, add_workspace, remove_workspace, workspace_dir,
            approve_tool, cancel_chat, chat_send, term_run, term_cancel, term_cwd, git_status, git_diff, workspace_files, undo_edit, cloud_list, cloud_save, cloud_set_key, cloud_clear_key, cloud_fetch_models, mcp_list, mcp_save, mcp_import, save_image, read_image, read_image_path, read_attachment, save_text, read_log, log_frontend, diagnostics, net_log, clear_net_log, check_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running Snugbolt");
}
