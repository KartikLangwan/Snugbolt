#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod host;
mod web;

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
#[tauri::command(async)]
fn list_chats(st: tauri::State<AppState>) -> Res<Vec<Chat>> { st.store.lock().unwrap().list_chats().map_err(err) }
#[tauri::command(async)]
fn create_chat(st: tauri::State<AppState>, title: String, mode: String, project: Option<String>) -> Res<Chat> {
    // A Code session belongs to one of the user's project folders (checked here, so the page cannot invent one).
    let project = match project.filter(|p| mode == "code" && !p.is_empty()) { Some(p) => { st.check_root(&p)?; p } None => String::new() };
    st.store.lock().unwrap().create_chat_in(&title, &mode, &project, now()).map_err(err)
}
#[tauri::command(async)]
fn rename_chat(st: tauri::State<AppState>, id: i64, title: String) -> Res<()> { st.store.lock().unwrap().rename_chat(id, &title).map_err(err) }
/// Deleting a chat also deletes its pictures and undo records, so nothing of it is left on disk.
#[tauri::command(async)]
fn delete_chat(st: tauri::State<AppState>, id: i64) -> Res<()> {
    let msgs = { let store = st.store.lock().unwrap(); let m = store.messages(id).unwrap_or_default(); store.delete_chat(id).map_err(err)?; m };
    for m in &msgs {
        if m.role == "user" {
            for name in snugbolt_core::agent::split_image_markers(&m.content).1 {
                if safe_image_name(&name) { let _ = std::fs::remove_file(st.images_dir().join(name)); }
            }
        } else if m.role == "tool" {
            if let Ok(card) = serde_json::from_str::<snugbolt_core::agent::ToolCard>(&m.content) {
                if card.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { let _ = std::fs::remove_file(st.undo_dir().join(format!("{}.json", card.id))); }
                if let Some(name) = card.image.as_deref().filter(|n| safe_image_name(n)) { let _ = std::fs::remove_file(st.images_dir().join(name)); }
            }
        }
    }
    Ok(())
}
#[tauri::command(async)]
fn list_messages(st: tauri::State<AppState>, chat_id: i64) -> Res<Vec<Message>> { st.store.lock().unwrap().messages(chat_id).map_err(err) }
#[tauri::command(async)]
fn pin_chat(st: tauri::State<AppState>, id: i64, pinned: bool) -> Res<()> { st.store.lock().unwrap().set_pinned(id, pinned).map_err(err) }
#[tauri::command(async)]
fn search_chats(st: tauri::State<AppState>, query: String) -> Res<Vec<snugbolt_core::store::SearchHit>> { st.store.lock().unwrap().search(&query, 30).map_err(err) }
#[tauri::command(async)]
fn clear_all_data(st: tauri::State<AppState>) -> Res<()> {
    st.store.lock().unwrap().clear_all().map_err(err)?;
    let _ = std::fs::remove_dir_all(st.images_dir()); // pictures belong to the chats that were just erased
    let _ = std::fs::remove_dir_all(st.undo_dir()); // and so do the undo records of Code sessions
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

/// Free memory right now, for the low-memory warning (polled only while a model is loaded).
#[tauri::command(async)]
fn system_status() -> hardware::Usage { hardware::usage() }

#[derive(Serialize)]
struct EngineStatus { installed: bool, version: Option<String>, running: bool, model: Option<String>, loading: bool, load_ms: u128, ctx: u32, installing: bool, broken: bool }

#[tauri::command(async)]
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
        // The window the engine really has (it may be smaller than asked when memory is tight).
        ctx: g.as_ref().map(|e| e.n_ctx).filter(|n| *n > 0).unwrap_or_else(|| st.opts.lock().unwrap().ctx),
        installing: st.installing.load(Ordering::Relaxed),
        broken: st.find_binary().is_none() && install::is_broken(&st.data_dir.join("engine")),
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
    snugbolt_runtime::applog::info(&format!("engine install: backend {chosen:?} (GPU: {})", hw.gpu_name.as_deref().unwrap_or("none detected")));
    let (tag, main, rt, chosen) = install::find_build(chosen).map_err(|e| { snugbolt_runtime::applog::error(&format!("engine install: {e}")); e })?;
    if st.install_cancel.load(Ordering::Relaxed) { return Err("cancelled".into()); }
    snugbolt_runtime::applog::info(&format!("engine install: using {tag} ({chosen:?}): {}", main.name));
    let dest = st.data_dir.join("engine").join(format!("{tag}-{chosen:?}").to_lowercase());
    let tmp = st.data_dir.join("engine").join("download");
    std::fs::create_dir_all(&tmp).map_err(err)?;
    // The running engine holds its files open (Windows): stop it before anything is replaced.
    if st.busy.load(Ordering::SeqCst) { return Err("An answer is being written. Press Stop first, then install the engine.".into()); }
    if st.loading.load(Ordering::SeqCst) { return Err("A model is loading. Wait for it (or cancel it), then install the engine.".into()); }
    if let Some(mut e) = st.engine.lock().unwrap().take() { e.stop(); }
    let _ = std::fs::remove_dir_all(&dest); // a half-unpacked earlier try must not mix with this one
    // One progress bar over all files: the engine zip and (for CUDA) the runtime zip.
    let files: Vec<(&str, install::Asset)> = std::iter::once(("engine", main)).chain(rt.into_iter().map(|a| ("runtime", a))).collect();
    let grand: u64 = files.iter().map(|(_, a)| a.size).sum();
    let mut before = 0u64;
    for (label, asset) in files {
        snugbolt_runtime::applog::info(&format!("engine install: downloading {}", asset.name));
        let zip = tmp.join(&asset.name);
        let size = asset.size;
        install::download_to(&asset.url, &zip, asset.size, &st.install_cancel, &mut |d, t| {
            // Sizes are unknown (0) when GitHub's API was not reachable: then each file reports its own progress.
            if grand > 0 { say(label, (before + d).min(grand), grand) } else { say(label, d, t) }
        }).map_err(|e| {
            if e != "cancelled" { snugbolt_runtime::applog::error(&format!("engine install: {} failed: {e}", asset.name)); }
            if e == "cancelled" { e } else if chosen == install::Backend::Cuda { format!("{e}. If this keeps failing, choose \"Vulkan\" or \"CPU\" in Settings > AI & Models and try again.") } else { e }
        })?;
        install::verify_digest(&zip, asset.digest.as_deref()).map_err(|e| { snugbolt_runtime::applog::error(&format!("engine install: {}: {e}", asset.name)); e })?;
        before += size;
        say("unpack", before.min(grand.max(1)), grand.max(1));
        install::unzip(&zip, &dest).map_err(|e| { snugbolt_runtime::applog::error(&format!("engine install: unpacking {} failed: {e}", asset.name)); format!("Could not unpack {}: {e}", asset.name) })?;
        let _ = std::fs::remove_file(&zip);
    }
    if install::find_server_binary(&dest).is_none() {
        snugbolt_runtime::applog::error("engine install: no llama-server in the downloaded files");
        return Err("The downloaded engine has no llama-server program. Try another engine type in Settings > AI & Models.".into());
    }
    std::fs::write(st.data_dir.join("engine").join("version.txt"), format!("{tag} ({chosen:?})")).map_err(err)?;
    // The new folder becomes current only now that it is complete; then old versions are deleted.
    let dir_name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    install::set_current_and_prune(&st.data_dir.join("engine"), &dir_name).map_err(err)?;
    say("done", 1, 1);
    Ok(tag)
}

#[tauri::command]
fn cancel_install(st: tauri::State<AppState>) { st.install_cancel.store(true, Ordering::Relaxed); }

/// Remove the downloaded engine (models and chats are not touched).
#[tauri::command(async)]
fn engine_uninstall(st: tauri::State<AppState>) -> Res<()> {
    if st.installing.load(Ordering::SeqCst) { return Err("The engine is being installed. Cancel that first.".into()); }
    if st.busy.load(Ordering::SeqCst) { return Err("An answer is being written. Press Stop first.".into()); }
    if let Some(mut e) = st.engine.lock().unwrap().take() { e.stop(); }
    let dir = st.data_dir.join("engine");
    if dir.exists() { std::fs::remove_dir_all(&dir).map_err(|e| format!("Could not remove the engine files (is something using them?): {e}"))?; }
    snugbolt_runtime::applog::info("engine uninstalled");
    Ok(())
}

// ---------- local models ----------
#[derive(Serialize)]
struct LocalModel { id: String, path: String, size_bytes: u64, external: bool, vision: bool, /** "lite" | "mid" | "high" when this file is one of Snugbolt's own tiers. */ tier: Option<String>, /** The chat template has a reasoning-effort setting (low / medium / high). */ effort: bool, /** The chat template has a thinking switch (or the model thinks by itself). */ thinks: bool, /** The model's chat template knows tools (read from its file header); None when unreadable. */ tools: Option<bool> }

#[tauri::command(async)]
fn list_models(st: tauri::State<AppState>) -> Vec<LocalModel> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(st.models_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().into_owned();
            if fname.to_lowercase().contains("mmproj") { continue; } // vision projector, shown with its model
            if p.extension().map(|x| x.eq_ignore_ascii_case("gguf")).unwrap_or(false) {
                out.push(LocalModel { tier: snugbolt_core::tiers::tier_for_file(&fname).map(|t| t.id.to_string()), id: fname, path: p.display().to_string(), size_bytes: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0), external: false, vision: snugbolt_runtime::engine::mmproj_for(&p).is_some(), effort: snugbolt_runtime::gguf::read_meta(&p).map(|m| m.effort).unwrap_or(false), thinks: snugbolt_runtime::gguf::read_meta(&p).map(|m| m.thinks).unwrap_or(false), tools: snugbolt_runtime::gguf::read_meta(&p).map(|m| m.tools) });
            }
        }
    }
    for p in st.external_models() {
        let pb = PathBuf::from(&p);
        if pb.exists() {
            out.push(LocalModel { id: pb.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(p.clone()), size_bytes: pb.metadata().map(|m| m.len()).unwrap_or(0), tier: snugbolt_core::tiers::tier_for_file(&pb.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).map(|t| t.id.to_string()), vision: snugbolt_runtime::engine::mmproj_for(&pb).is_some(), effort: snugbolt_runtime::gguf::read_meta(&pb).map(|m| m.effort).unwrap_or(false), thinks: snugbolt_runtime::gguf::read_meta(&pb).map(|m| m.thinks).unwrap_or(false), tools: snugbolt_runtime::gguf::read_meta(&pb).map(|m| m.tools), path: p, external: true });
        }
    }
    out.sort_by_key(|a| a.id.to_lowercase());
    out
}

/// Add a model the user already has. `mmproj` is its vision projector (the "image file") when the user chose one; a projector
/// named after the model, or alone next to it, is found by itself. Returns whether the model can see pictures now.
#[tauri::command(async)]
fn import_model(st: tauri::State<AppState>, path: String, mmproj: Option<String>) -> Res<bool> {
    let p = PathBuf::from(&path);
    if !p.is_file() || !p.extension().map(|x| x.eq_ignore_ascii_case("gguf")).unwrap_or(false) { return Err("Choose a .gguf model file.".into()); }
    if snugbolt_runtime::engine::is_mmproj_name(&p) { return Err("That file is an image add-on (mmproj), not a model. Import the model first, then add this file as its image file.".into()); }
    let mut v = st.external_models();
    if !v.contains(&path) { v.push(path.clone()); }
    st.save_external_models(&v)?;
    if let Some(mm) = mmproj { set_model_mmproj_inner(&st, &p, Some(mm))?; }
    Ok(snugbolt_runtime::engine::mmproj_for(&p).is_some())
}

fn set_model_mmproj_inner(st: &AppState, model: &std::path::Path, mmproj: Option<String>) -> Res<()> {
    let mut map = st.mmproj_choices();
    match mmproj {
        Some(mm) => {
            let mp = PathBuf::from(&mm);
            if !mp.is_file() || !mp.extension().map(|x| x.eq_ignore_ascii_case("gguf")).unwrap_or(false) { return Err("Choose the image file (a .gguf file, usually named mmproj-...).".into()); }
            if mp == model { return Err("That is the model itself. Choose its image file (mmproj-...gguf).".into()); }
            map.insert(model.to_path_buf(), mp);
        }
        None => { map.remove(model); }
    }
    st.save_mmproj_choices(&map)
}

/// Give an imported model its image file (or, with `None`, take the chosen one away). Returns whether it can see pictures now.
/// If this model is loaded, the engine must be restarted to use it: the caller reloads it.
#[tauri::command(async)]
fn set_model_mmproj(st: tauri::State<AppState>, path: String, mmproj: Option<String>) -> Res<bool> {
    let p = PathBuf::from(&path);
    if !st.external_models().contains(&path) && p.parent() != Some(st.models_dir().as_path()) { return Err("That model is not in the list.".into()); }
    set_model_mmproj_inner(&st, &p, mmproj)?;
    Ok(snugbolt_runtime::engine::mmproj_for(&p).is_some())
}

#[tauri::command(async)]
fn delete_model(st: tauri::State<AppState>, path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    let mut ext = st.external_models();
    if ext.contains(&path) {
        ext.retain(|x| x != &path);
        let mut map = st.mmproj_choices(); if map.remove(&p).is_some() { let _ = st.save_mmproj_choices(&map); }
        return st.save_external_models(&ext); // imported files are only un-listed, never deleted
    }
    if p.parent() != Some(st.models_dir().as_path()) { return Err("That file is not in the Snugbolt models folder.".into()); }
    if let Some(mm) = snugbolt_runtime::engine::mmproj_for(&p) { let _ = std::fs::remove_file(mm); } // its picture add-on goes too
    std::fs::remove_file(p).map_err(err)
}

/// Opens the folder where downloaded models are stored (created first if it does not exist yet).
#[tauri::command(async)]
fn open_models_folder(app: AppHandle) -> Res<()> {
    use tauri_plugin_opener::OpenerExt;
    let dir = app.state::<AppState>().models_dir();
    std::fs::create_dir_all(&dir).map_err(err)?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|e| format!("Could not open the folder: {e}"))
}

/// "Show in folder": opens the file manager at a model file. Only files the app lists are accepted.
#[tauri::command(async)]
fn reveal_model(st: tauri::State<AppState>, path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    let known = st.external_models().contains(&path) || p.parent() == Some(st.models_dir().as_path());
    if !known || !p.exists() { return Err("That model file was not found.".into()); }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn().map_err(err)?;
    }
    #[cfg(target_os = "macos")]
    { std::process::Command::new("open").arg("-R").arg(&p).spawn().map_err(err)?; }
    #[cfg(all(unix, not(target_os = "macos")))]
    { std::process::Command::new("xdg-open").arg(p.parent().unwrap_or(&p)).spawn().map_err(err)?; }
    Ok(())
}

/// Find a file the agent touched inside one of the project folders (never anywhere else).
fn resolve_in_workspaces(st: &AppState, root: Option<&str>, path: &str) -> Result<PathBuf, String> {
    let roots: Vec<PathBuf> = match root { Some(r) => vec![st.check_root(r)?], None => st.workspaces().iter().filter_map(|w| dunce::canonicalize(w).ok()).collect() };
    if roots.is_empty() { return Err("No project folder is open.".into()); }
    paths::resolve_under(&roots, path).map_err(|m| match m {
        paths::Missing::Gone => "That file no longer exists (it may have been deleted, moved or renamed).".to_string(),
        paths::Missing::Outside => "That file is not inside one of your project folders.".to_string(),
    })
}

/// Open a file from the Changes panel in its default app, or show it in the file manager. `how`: "open" | "reveal".
/// If the file is gone, "reveal" still opens its folder (when that exists) so the user can look around.
#[tauri::command(async)]
fn open_path(app: AppHandle, root: Option<String>, path: String, how: String) -> Res<()> {
    use tauri_plugin_opener::OpenerExt;
    let st = app.state::<AppState>();
    match resolve_in_workspaces(&st, root.as_deref(), &path) {
        Ok(p) => match how.as_str() {
            "reveal" => app.opener().reveal_item_in_dir(&p).map_err(|e| e.to_string()),
            _ => app.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(|e| format!("No app could open this file: {e}")),
        },
        Err(e) if how == "reveal" => {
            // Fall back to the nearest existing folder inside the project.
            let rel = PathBuf::from(&path);
            let roots: Vec<PathBuf> = match root.as_deref() { Some(r) => st.check_root(r).into_iter().collect(), None => st.workspaces().iter().filter_map(|w| dunce::canonicalize(w).ok()).collect() };
            for r in roots {
                let mut cur = if rel.is_absolute() { rel.clone() } else { r.join(&rel) };
                while cur.pop() {
                    if let Ok(c) = dunce::canonicalize(&cur) { if c.starts_with(&r) { return app.opener().open_path(c.to_string_lossy(), None::<&str>).map_err(|e| e.to_string()); } }
                    if cur.as_os_str().is_empty() { break; }
                }
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

// ---------- Hugging Face token (OS keychain only, never returned to the page) ----------
const HF_TOKEN_ID: &str = "huggingface-token";
fn hf_token(st: &AppState) -> Option<String> { st.secrets.get(HF_TOKEN_ID).ok().flatten() }
#[tauri::command(async)]
fn hf_token_status(st: tauri::State<AppState>) -> bool { hf_token(&st).is_some() }
#[tauri::command(async)]
fn hf_token_set(st: tauri::State<AppState>, token: String) -> Res<()> {
    let t = snugbolt_runtime::secrets::clean_key(&token)?;
    st.secrets.set(HF_TOKEN_ID, &t)
}
#[tauri::command(async)]
fn hf_token_clear(st: tauri::State<AppState>) -> Res<()> { st.secrets.delete(HF_TOKEN_ID) }

#[tauri::command(async)]
fn hf_search(st: tauri::State<AppState>, query: String) -> Res<Vec<hf::HfModel>> { hf::search(&query, hf_token(&st).as_deref()) }
#[tauri::command(async)]
fn hf_files(st: tauri::State<AppState>, repo: String) -> Res<Vec<hf::HfFile>> { hf::files(&repo, hf_token(&st).as_deref()) }

#[tauri::command(async)]
fn download_model(st: tauri::State<AppState>, repo: String, file: String, save_as: Option<String>, on_event: Channel<DownloadEvent>) -> Res<String> {
    let token = hf_token(&st);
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
fn load_model(st: tauri::State<AppState>, path: String, ctx: u32, idle_minutes: u32, threads: u32, flash_attn: bool, kv_quant: Option<bool>) -> Res<u64> {
    if st.busy.load(Ordering::SeqCst) { return Err("An answer is being written. Press Stop first, then change the model.".into()); }
    let bin = st.find_binary().ok_or("The engine is not installed yet. Open Models and install it first.")?;
    if st.loading.swap(true, Ordering::SeqCst) { return Err("A model is already loading.".into()); }
    let _g = FlagGuard(&st.loading);
    st.load_cancel.store(false, Ordering::SeqCst);
    if let Some(mut old) = st.engine.lock().unwrap().take() { old.stop(); }
    let opts = EngineOpts { ctx: ctx.clamp(512, 131072), threads, flash_attn, idle_minutes, kv_quant: kv_quant.unwrap_or(false) };
    let r = Engine::start_cancellable(&bin, &PathBuf::from(&path), &opts, &st.data_dir.join("logs"), 300, &st.load_cancel);
    match r {
        Ok(e) => { let ms = e.load_ms as u64; *st.opts.lock().unwrap() = opts; *st.engine.lock().unwrap() = Some(e); Ok(ms) }
        Err(snugbolt_runtime::engine::EngineError::Cancelled) => Err("cancelled".into()),
        Err(e) => { snugbolt_runtime::applog::error(&format!("model load failed: {e}")); Err(e.to_string()) }
    }
}

#[tauri::command]
fn cancel_load(st: tauri::State<AppState>) { st.load_cancel.store(true, Ordering::SeqCst); }

#[tauri::command(async)]
fn unload_model(st: tauri::State<AppState>) -> Res<()> {
    if st.busy.load(Ordering::SeqCst) { return Err("An answer is being written. Press Stop first, then unload the model.".into()); }
    if let Some(mut e) = st.engine.lock().unwrap().take() { e.stop(); }
    if let Some(mut h) = st.helper.lock().unwrap().take() { h.stop(); } // the helper goes with it
    Ok(())
}

#[derive(Serialize)]
struct RecommendResult { picks: Vec<snugbolt_core::recommend::Pick>, default_repo: Option<String>, standard: Vec<Option<String>>, uncensored: Vec<Option<String>>, hardware: Hardware }

/// Look up the curated models on Hugging Face (in parallel) and pick what fits this PC.
#[tauri::command(async)]
fn recommend_models(st: tauri::State<AppState>) -> Res<RecommendResult> {
    let token = hf_token(&st);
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
    Ok(RecommendResult { picks: r.picks, default_repo: r.default_repo, standard: r.standard, uncensored: r.uncensored, hardware: hw })
}

#[tauri::command(async)]
fn benchmark_model(st: tauri::State<AppState>) -> Res<snugbolt_runtime::llm::Bench> {
    if st.busy.swap(true, Ordering::SeqCst) { return Err("An answer is being written. Try again when it finishes.".into()); }
    let _g = FlagGuard(&st.busy);
    let base = st.engine.lock().unwrap().as_mut().and_then(|e| if e.is_running() { Some(e.base_url()) } else { None }).ok_or("Load a model first.")?;
    snugbolt_runtime::llm::benchmark(&base)
}

#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SelfTestEvent { Progress { done: usize, total: usize }, Done { report: snugbolt_core::selftest::Report } }

/// Run the 30-question self-test against the loaded model. Only the first decision per question is judged
/// and no tool is run. Stop works like for a chat answer.
#[tauri::command(async)]
fn self_test(st: tauri::State<AppState>, quick: Option<bool>, on_event: Channel<SelfTestEvent>) -> Res<()> {
    use snugbolt_core::{agent::Llm, selftest::{judge, summarize, CaseResult, CASES, QUICK}, tools::openai_tools_for};
    let cases: Vec<&snugbolt_core::selftest::Case> = if quick.unwrap_or(false) { QUICK.iter().map(|&i| &CASES[i]).collect() } else { CASES.iter().collect() };
    if st.busy.swap(true, Ordering::SeqCst) { return Err("An answer is being written. Try again when it finishes.".into()); }
    let _g = FlagGuard(&st.busy);
    st.cancel.store(false, Ordering::SeqCst);
    let base = st.engine.lock().unwrap().as_mut().and_then(|e| if e.is_running() { Some(e.base_url()) } else { None }).ok_or("Load a model first.")?;
    let flags = ToolFlags { recoveries: 0, ..ToolFlags::default() };
    let tools = openai_tools_for(Mode::Chat, flags);
    let sys = build_system_prompt_for(&chrono_free_date(), Mode::Chat, flags);
    let mut client = ChatClient::local(base, st.cancel.clone());
    client.temperature = 0.0;
    client.thinking = Some(false);
    client.max_tokens = Some(if quick.unwrap_or(false) { 120 } else { 200 });
    let mut results = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        if st.cancel.load(Ordering::Relaxed) { return Err("cancelled".into()); }
        let _ = on_event.send(SelfTestEvent::Progress { done: i, total: cases.len() });
        let msgs = [ChatMsg::new("system", &sys), ChatMsg::new("user", case.prompt)];
        let t0 = std::time::Instant::now();
        let r = client.complete(&msgs, Some(&tools), &mut |_| {});
        let ms = t0.elapsed().as_millis() as u64;
        results.push(match r {
            Ok(reply) => {
                // Same as in a chat: a call written as text counts too.
                let text_calls = if reply.tool_calls.is_empty() { snugbolt_core::tools::parse_text_tool_calls(&reply.content).0 } else { vec![] };
                let first = reply.tool_calls.first().map(|c| (c.name.as_str(), &c.args)).or_else(|| text_calls.first().map(|(n, a)| (n.as_str(), a)));
                judge(case, first, ms)
            }
            Err(e) => CaseResult { error: Some(snugbolt_runtime::llm::friendly(&e)), ..judge(case, None, ms) },
        });
    }
    if st.cancel.load(Ordering::Relaxed) { return Err("cancelled".into()); }
    let _ = on_event.send(SelfTestEvent::Done { report: summarize(results) });
    Ok(())
}

/// Today's date as YYYY-MM-DD without a date library (civil-from-days, Howard Hinnant's algorithm).
fn chrono_free_date() -> String { date_from_unix(now()) }

fn date_from_unix(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

// ---------- workspaces (Code mode) ----------
#[tauri::command(async)]
fn list_workspaces(st: tauri::State<AppState>) -> Vec<String> { st.workspaces() }
#[tauri::command(async)]
fn add_workspace(st: tauri::State<AppState>, path: String) -> Res<Vec<String>> {
    let p = dunce::canonicalize(&path).map_err(|_| "That folder does not exist.".to_string())?;
    if !p.is_dir() { return Err("Choose a folder.".into()); }
    let mut v = st.workspaces();
    let s = p.display().to_string();
    if !v.contains(&s) { v.push(s); }
    st.save_workspaces(&v)?;
    Ok(v)
}
#[tauri::command(async)]
fn remove_workspace(st: tauri::State<AppState>, path: String) -> Res<Vec<String>> {
    let mut v = st.workspaces();
    v.retain(|x| x != &path);
    st.save_workspaces(&v)?;
    Ok(v)
}
#[tauri::command(async)]
fn workspace_dir(st: tauri::State<AppState>, root: String, rel: String) -> Res<Vec<Entry>> {
    let root = st.check_root(&root)?;
    Workspace::new(vec![root]).list_dir(&rel).map_err(err)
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
struct ProviderInfo { provider: snugbolt_runtime::cloud::Provider, has_key: bool, needs_key: bool, lan: bool }

fn provider_infos(st: &AppState) -> Vec<ProviderInfo> {
    st.providers().into_iter().map(|p| {
        let has_key = st.secrets.get(&snugbolt_runtime::secrets::provider_key_id(&p.id)).ok().flatten().is_some();
        // A server on the user's own network (Ollama, LM Studio, llama-server) usually has no key.
        let lan = snugbolt_runtime::cloud::is_lan(&p.base_url);
        ProviderInfo { provider: p, has_key, needs_key: !lan, lan }
    }).collect()
}

#[tauri::command(async)]
fn cloud_list(st: tauri::State<AppState>) -> Vec<ProviderInfo> { provider_infos(&st) }

#[tauri::command(async)]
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
#[tauri::command(async)]
fn cloud_set_key(st: tauri::State<AppState>, id: String, key: String) -> Res<()> {
    if !st.providers().iter().any(|p| p.id == id) { return Err("Unknown provider.".into()); }
    let k = snugbolt_runtime::secrets::clean_key(&key)?;
    st.secrets.set(&snugbolt_runtime::secrets::provider_key_id(&id), &k)
}

#[tauri::command(async)]
fn cloud_clear_key(st: tauri::State<AppState>, id: String) -> Res<()> { st.secrets.delete(&snugbolt_runtime::secrets::provider_key_id(&id)) }

#[tauri::command(async)]
fn cloud_fetch_models(st: tauri::State<AppState>, id: String) -> Res<Vec<String>> {
    let p = st.providers().into_iter().find(|p| p.id == id).ok_or("Unknown provider.")?;
    let key = st.secrets.get(&snugbolt_runtime::secrets::provider_key_id(&id))?;
    if key.is_none() && !snugbolt_runtime::cloud::is_lan(&p.base_url) { return Err("Add this provider's API key first.".into()); }
    snugbolt_runtime::cloud::fetch_models(&p.base_url, key.as_deref())
}

// ---------- MCP servers ----------
#[derive(Serialize)]
struct McpServerInfo { config: snugbolt_runtime::mcp::ServerConfig, running: bool, error: Option<String>, tools: Vec<McpToolInfo> }
#[derive(Serialize)]
struct McpToolInfo { name: String, description: String }

fn mcp_info(st: &AppState) -> Vec<McpServerInfo> {
    let running = st.mcp.lock().unwrap();
    let errors = st.mcp_errors.lock().unwrap();
    // The UI never gets the stored values (keys): only a marker that means "saved".
    snugbolt_runtime::mcp::mask_secrets(st.mcp_configs()).into_iter().map(|config| {
        let cl = running.get(&config.name);
        // A server that is in the middle of a tool call holds its lock; show it as running without waiting for it.
        let tools = cl.and_then(|c| c.try_lock().ok().map(|c| c.tools.iter().map(|t| McpToolInfo { name: t.name.clone(), description: t.description.chars().take(160).collect() }).collect())).unwrap_or_default();
        McpServerInfo { running: cl.is_some(), error: errors.get(&config.name).cloned(), tools, config }
    }).collect()
}

#[tauri::command(async)]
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
    st.mcp_failed_at.lock().unwrap().clear(); // the user changed the list: try every server again now
    st.mcp_sync();
    Ok(mcp_info(&st))
}

#[tauri::command(async)]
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
#[tauri::command(async)]
fn save_image(st: tauri::State<AppState>, data_url: String) -> Res<String> { store_picture(&st.images_dir(), &data_url) }

/// Store a picture (a data URL) in the chat pictures folder and return its file name.
pub fn store_picture(dir: &std::path::Path, data_url: &str) -> Res<String> {
    use base64::Engine as _;
    let (head, b64) = data_url.split_once(',').ok_or("not a picture")?;
    let ext = if head.starts_with("data:image/jpeg") { "jpg" } else if head.starts_with("data:image/png") { "png" } else if head.starts_with("data:image/webp") { "webp" } else { return Err("Only JPEG, PNG and WebP pictures are supported.".into()) };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| "The picture could not be read.".to_string())?;
    if bytes.len() > MAX_IMAGE_BYTES { return Err("That picture is too large.".into()); }
    std::fs::create_dir_all(dir).map_err(err)?;
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let name = format!("p{:x}-{}-{}.{ext}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0), bytes.len(), SEQ.fetch_add(1, Ordering::Relaxed));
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

#[tauri::command(async)]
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
    /// "low" | "medium" | "high": for a model whose template has a reasoning-effort setting (None or "auto" = the model's own default).
    #[serde(default)]
    effort: Option<String>,
    /// Sampling choices (per model, from Settings): top_p, top_k, min_p, repeat penalty, and a cap on the answer length. Local engine only.
    #[serde(default)]
    top_p: Option<f32>,
    #[serde(default)]
    top_k: Option<u32>,
    #[serde(default)]
    min_p: Option<f32>,
    #[serde(default)]
    repeat_penalty: Option<f32>,
    #[serde(default)]
    max_tokens: Option<u32>,
    /// A short note for this model only (added to its start-up prompt).
    #[serde(default)]
    model_note: Option<String>,
    #[serde(default = "yes")]
    interpreter: bool,
    /// The AI browser (Settings > Connections): its tools are offered to the model.
    #[serde(default)]
    browser: bool,
    /// Helper model (sub-agent): the model file it runs on. None = the helper is off.
    #[serde(default)]
    helper_model: Option<String>,
    /// Show the browser in its own window instead of only in the side panel.
    #[serde(default)]
    browser_window: bool,
    /// Automatic re-prompts / retries per answer (None = 3, 0 = off).
    #[serde(default)]
    max_retries: Option<u32>,
    /// A small model (file path) that writes compaction summaries instead of the main model ("" / none = the main model).
    #[serde(default)]
    compact_model: Option<String>,
    #[serde(default)]
    custom_instructions: Option<String>,
    /// Send this answer to a cloud provider instead of the local engine (only when the user chose so).
    #[serde(default)]
    cloud: Option<CloudSel>,
    /// Set by browser access (never read from the request): no MCP servers for this message.
    #[serde(skip)]
    no_external: bool,
}

#[derive(serde::Deserialize, Clone)]
struct CloudSel { provider: String, model: String }

fn yes() -> bool { true }

/// The stored history the model should see: the newest summary (if any) and the messages after the part it covers.
fn history_view(all: &[snugbolt_core::store::Message]) -> (Option<String>, Vec<snugbolt_core::store::Message>) {
    use snugbolt_core::compact::Summary;
    let last = all.iter().rev().filter(|m| m.role == "summary").find_map(|m| Summary::parse(&m.content));
    match last {
        Some(s) => (Some(s.text.clone()), all.iter().filter(|m| m.role != "summary" && m.id > s.upto).cloned().collect()),
        None => (None, all.iter().filter(|m| m.role != "summary").cloned().collect()),
    }
}

/// Compaction: when the history would fill most of the room in the window (or always, for /compact), the older part is
/// summarised by a model and stored as a "summary" row; the newest messages stay word for word. Returns how many stored
/// messages the summary now covers (0 = nothing to do).
#[allow(clippy::too_many_arguments)] // all plain settings of one compaction run
fn compact_chat_history(st: &AppState, chat_id: i64, code: bool, room: usize, model_ctx: usize, force: bool, base: &str, compact_model: Option<&str>) -> Result<(usize, String), String> {
    use snugbolt_core::compact::{needed, tokens, transcript, Summary};
    let all = st.store.lock().unwrap().messages(chat_id).map_err(err)?;
    let (earlier, rows) = history_view(&all);
    let to_msgs = |r: &[snugbolt_core::store::Message]| snugbolt_core::agent::history_from_stored(&r.iter().map(|h| (h.role.clone(), h.content.clone())).collect::<Vec<_>>(), code);
    let hist = tokens(&to_msgs(&rows)) + earlier.as_ref().map(|e| e.len() / 4).unwrap_or(0);
    if !force && !needed(hist, room) { return Ok((0, String::new())); }
    // Everything goes into the summary and the main model starts over from it (the owner's choice: a clean context).
    // Automatic compaction keeps only the message being answered now; /compact summarises everything.
    let cut = if force { rows.len() } else { rows.iter().rposition(|r| r.role == "user").unwrap_or(rows.len()) };
    if cut == 0 { return Ok((0, String::new())); }
    let max_chars = (model_ctx.saturating_sub(900) * 3).clamp(2000, 24_000);
    let old_part = to_msgs(&rows[..cut]);
    // The model writes the summary; if it fails or comes back unusable, one is built from the messages (the goal is never lost).
    let text = match st.summarize(base, compact_model, &transcript(earlier.as_deref(), &old_part, 600, max_chars)) {
        Ok(t) => t,
        Err(e) if e.contains("empty or repeated") => snugbolt_core::compact::extractive(earlier.as_deref(), &old_part),
        Err(e) => return Err(e),
    };
    let upto = rows[cut - 1].id;
    st.store.lock().unwrap().add_message(chat_id, "summary", &Summary { upto, text: text.clone() }.to_json(), "local", now()).map_err(err)?;
    Ok((cut, text))
}

/// /compact: summarise the chat now (all but the last exchange).
#[tauri::command(async)]
fn compact_chat(st: tauri::State<AppState>, chat_id: i64, mode: String, compact_model: Option<String>) -> Res<(usize, String)> {
    if st.busy.load(Ordering::SeqCst) { return Err("Wait until the answer is finished, then compact.".into()); }
    let base = st.engine.lock().unwrap().as_mut().and_then(|e| if e.is_running() { Some(e.base_url()) } else { None }).ok_or("Load a model first: it writes the summary.")?;
    let ctx = st.engine.lock().unwrap().as_ref().map(|e| e.n_ctx as usize).filter(|n| *n > 0).unwrap_or(8192);
    let n = compact_chat_history(&st, chat_id, mode == "code", ctx.saturating_sub(1600), if compact_model.as_deref().map(|m| !m.is_empty()).unwrap_or(false) { 8192 } else { ctx }, true, &base, compact_model.as_deref())?;
    if n.0 == 0 { return Err("This chat is still short: there is nothing to compact yet.".into()); }
    Ok(n)
}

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
    let posture = match opts.posture.as_str() { "plan" => Posture::Plan, "accept_edits" => Posture::AcceptEdits, "full" => Posture::Full, "locked" => Posture::Locked, _ => Posture::Ask };
    // Code mode works in the session's own project folder only.
    let code_roots: Vec<PathBuf> = if m == Mode::Code {
        match st.session_roots(opts.chat_id) { Ok(r) => r, Err(e) => { let _ = on_event.send(StreamEvent::Error { message: e }); return Ok(()); } }
    } else { Vec::new() };

    // A new message is kept even if no model can answer it yet (nothing is deleted for it).
    if !opts.regenerate && opts.edit_from.is_none() {
        let saved = st.store.lock().unwrap().add_message(opts.chat_id, "user", &opts.text, "local", now()).map_err(err)?;
        let _ = on_event.send(StreamEvent::Saved { id: saved.id });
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
        let lan = snugbolt_runtime::cloud::is_lan(&p.base_url);
        let key = match st.secrets.get(&snugbolt_runtime::secrets::provider_key_id(&p.id)) {
            Ok(Some(k)) => k,
            Ok(None) if lan => String::new(), // Ollama and friends on the user's own network need no key
            Ok(None) => { let _ = on_event.send(StreamEvent::Error { message: format!("No API key saved for {}. Add it in Settings > Cloud.", p.name) }); return Ok(()); }
            Err(e) => { let _ = on_event.send(StreamEvent::Error { message: e }); return Ok(()); }
        };
        cloud_client = Some((ChatClient::cloud(&p.base_url, key, sel.model.clone(), st.cancel.clone()), if lan { format!("lan:{}", p.name) } else { p.name }));
    } else {
        let b = st.engine.lock().unwrap().as_mut().and_then(|e| if e.is_running() { Some(e.base_url()) } else { None });
        let Some(b) = b else {
            let _ = on_event.send(StreamEvent::Error { message: "No model is loaded. Pick a model at the bottom of the chat (or open Models to download one).".into() });
            return Ok(());
        };
        base = b;
    }
    let is_cloud = cloud_client.is_some();
    // Retry and Edit delete messages: only now, with a model ready to answer. They used to delete the old answer first and
    // then fail with "no model is loaded", losing it.
    if opts.regenerate || opts.edit_from.is_some() {
        let store = st.store.lock().unwrap();
        if opts.regenerate { store.delete_after_last_user(opts.chat_id).map_err(err)?; }
        else {
            if let Some(from) = opts.edit_from { store.delete_from(opts.chat_id, from).map_err(err)?; }
            let saved = store.add_message(opts.chat_id, "user", &opts.text, "local", now()).map_err(err)?;
            let _ = on_event.send(StreamEvent::Saved { id: saved.id });
        }
    }

    // History: user/assistant text only, newest kept, trimmed to ~60% of the context window.
    // Servers on the user's network (Ollama) often run with a small context window (Ollama's default is
    // 4096 tokens), so history is trimmed for 8k there; cloud models have large windows.
    let on_lan = cloud_client.as_ref().map(|(_, n)| n.starts_with("lan:")).unwrap_or(false);
    let real_ctx = st.engine.lock().unwrap().as_ref().map(|e| e.n_ctx).filter(|n| *n > 0);
    let ctx = if on_lan { 8_192 } else if is_cloud { 64_000 } else { real_ctx.unwrap_or_else(|| st.opts.lock().unwrap().ctx) as usize };
    // Auto-compact (local engine): near the end of the window the older part becomes a summary, instead of being dropped.
    let sys_guess = 500 + opts.custom_instructions.as_deref().map(|c| c.len() / 4).unwrap_or(0) + if m == Mode::Code { 300 } else { 0 };
    let room = ctx.saturating_sub(sys_guess + 1200);
    if !is_cloud {
        let cm = opts.compact_model.as_deref().filter(|c| !c.is_empty());
        match compact_chat_history(&st, opts.chat_id, m == Mode::Code, room, if cm.is_some() { 8192 } else { ctx }, false, &base, cm) {
            Ok((0, _)) => {}
            Ok((n, text)) => { let _ = on_event.send(StreamEvent::Notice { text: format!("compacted:{n}\n{text}") }); }
            Err(e) => { let _ = on_event.send(StreamEvent::Notice { text: format!("compact-failed:{e}") }); }
        }
    }
    let history = st.store.lock().unwrap().messages(opts.chat_id).map_err(err)?;
    let (summary, history) = history_view(&history);
    let rows: Vec<(String, String)> = history.iter().map(|h| (h.role.clone(), h.content.clone())).collect();
    // The last answer used the browser: a follow-up ("now click Login") may need it again.
    let browser_recent = {
        let last_user = rows.iter().rposition(|r| r.0 == "user").unwrap_or(0);
        let prev_user = rows[..last_user].iter().rposition(|r| r.0 == "user").unwrap_or(0);
        rows[prev_user..last_user].iter().any(|r| r.0 == "tool" && r.1.contains("\"name\":\"browser_"))
    };
    let mut msgs: Vec<ChatMsg> = snugbolt_core::agent::history_from_stored(&rows, m == Mode::Code);
    if let Some(sum) = &summary {
        // Chat templates want user and assistant turns to alternate: the summary goes in front of the first user message.
        let sm = snugbolt_core::compact::summary_message(sum);
        match msgs.first_mut() { Some(f) if f.role == "user" => f.content = format!("{}\n\n{}", sm.content, f.content), _ => msgs.insert(0, sm) }
    }
    // Pictures: only the newest few are sent (each costs context); older ones become a short note.
    let engine_sees = is_cloud || st.engine.lock().unwrap().as_ref().map(|e| snugbolt_runtime::engine::mmproj_for(&e.model).is_some()).unwrap_or(false);
    let mut pics_left = MAX_PICTURES_SENT;
    let mut image_cost = 0usize;
    let newest_user = msgs.iter().rposition(|m| m.role == "user");
    for (idx, m) in msgs.iter_mut().enumerate().rev() {
        if m.role != "user" { continue; }
        let (text, names) = snugbolt_core::agent::split_image_markers(&m.content);
        if names.is_empty() { continue; }
        let mut note = String::new();
        for n in names.iter().rev() {
            if !engine_sees {
                // Only the message being sent now must be seen. Older pictures in the chat become a note,
                // so one picture does not make the whole chat unusable with a text-only model.
                if Some(idx) == newest_user {
                    let _ = on_event.send(StreamEvent::Error { message: "This model cannot see pictures. Pick a vision model (the eye icon in Models), or remove the picture from the message.".into() });
                    return Ok(());
                }
                note.push_str("[an earlier picture is not included]\n");
                continue;
            }
            if pics_left == 0 { note.push_str("[an earlier picture is not included]\n"); continue; }
            match load_image_data_url(&st.images_dir(), n) {
                Ok(u) => { m.images.insert(0, u); pics_left -= 1; image_cost += IMAGE_TOKENS; }
                Err(_) => note.push_str("[a picture is no longer available]\n"),
            }
        }
        m.content = format!("{note}{text}").trim().to_string();
    }
    if !opts.no_external && posture != Posture::Locked && st.mcp_configs().iter().any(|c| c.enabled) { st.mcp_sync(); }
    // A picture in the new message is answered from the picture: no web search or browser for that message (small vision
    // models otherwise go looking for "the picture" online instead of looking at it).
    let pic = image_cost > 0;
    // The AI browser only when this message asks for it (a screenshot, clicking, logging in...) or the chat is in the middle of
    // browser work; everything else is answered with web_search / fetch_page. Saves prompt and keeps small models on track.
    let browser_now = opts.browser && !pic && (snugbolt_core::tools::wants_browser(&opts.text) || browser_recent);
    let flags = ToolFlags { web: opts.web && !pic, interpreter: opts.interpreter, browser: browser_now, helper: opts.helper_model.is_some(), recoveries: opts.max_retries.unwrap_or(3) as usize, ctx_tokens: ctx };
    // The real model name goes into the prompt, so "which model are you?" gets a true answer.
    let model_name = match &opts.cloud {
        Some(sel) => sel.model.clone(),
        None => st.engine.lock().unwrap().as_ref().and_then(|e| e.model.file_stem().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default(),
    };
    let mut sys = snugbolt_core::prompt::build_system_prompt_full(&opts.date, m, flags, &model_name);
    // A picture is in the message: the answer comes from looking at it (small models otherwise search the web for "what colour is this").
    if image_cost > 0 { sys.push_str("\nThe user sent a picture: answer from what you see in it; do not search the web for it."); }
    if let Some(note) = opts.model_note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        sys.push_str(&format!("\nNotes for you (the user's settings for this model):\n{}", note.chars().take(400).collect::<String>()));
    }
    if posture == Posture::Locked && m == Mode::Code {
        sys.push_str(snugbolt_core::prompt::SANDBOX_PROMPT_LINE);
    }
    if let Some(ci) = opts.custom_instructions.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        sys.push_str(&format!("\nThe user's own instructions:\n{}", ci.chars().take(2500).collect::<String>()));
    }
    if m == Mode::Code && opts.project_instructions {
        let ws0 = Workspace::new(code_roots.clone());
        if let Some((name, text)) = ws0.project_instructions(1500) { sys.push_str(&format!("\nProject notes from {name} (follow them):\n{text}")); }
    }
    // Safety net only (compaction above normally keeps the history well inside the window).
    let mut budget = ctx.saturating_sub(estimate_tokens(&sys) + 1200 + image_cost);
    let mut keep = 0usize;
    for h in msgs.iter().rev() { let t = estimate_tokens(&h.content); if t > budget && keep > 0 { break; } budget = budget.saturating_sub(t); keep += 1; }
    let mut start = msgs.len() - keep;
    // Templates expect the conversation to open with the user, so a cut never starts on an assistant turn.
    while start < msgs.len().saturating_sub(1) && msgs[start].role != "user" { start += 1; }
    let mut convo = vec![ChatMsg::new("system", &sys)];
    convo.extend(msgs.drain(start..));

    let ws = if m == Mode::Code { Workspace::new(code_roots) } else { Workspace::default() };
    let (mut client, origin) = match cloud_client.take() { Some((c, name)) if name.starts_with("lan:") => (c, name), Some((c, name)) => (c, format!("cloud:{name}")), None => (ChatClient::local(base, st.cancel.clone()), "local".to_string()) };
    // Code mode needs exact tool arguments and file edits: a calmer temperature there means fewer invented names and typos.
    client.temperature = if m == Mode::Code { opts.temperature.clamp(0.0, 0.4) } else { opts.temperature.clamp(0.0, 2.0) };
    if !is_cloud { client.throttle = Some(st.throttle.clone()); } // the temperature guard may slow the local model down
    if !is_cloud { client.thinking = match opts.think.as_deref() { Some("on") => Some(true), Some("off") => Some(false), _ => None }; }
    // Sampling choices and the answer-length cap: local engine only, kept inside what it accepts.
    if !is_cloud {
        client.sampling = snugbolt_runtime::llm::Sampling::clamped(opts.top_p, opts.top_k, opts.min_p, opts.repeat_penalty);
        client.max_tokens = opts.max_tokens.map(|n| n.clamp(16, 65536));
    }
    // Reasoning effort only for a loaded model whose template has the setting; any other model runs as before.
    if !is_cloud {
        let has_effort = st.engine.lock().unwrap().as_ref().and_then(|e| snugbolt_runtime::gguf::read_meta(&e.model)).map(|m| m.effort).unwrap_or(false);
        if has_effort { client.effort = opts.effort.clone().filter(|e| matches!(e.as_str(), "low" | "medium" | "high")); }
    }
    let mut host = host::TauriHost::new(app.clone(), opts.chat_id, on_event.clone(), ws.roots().first().cloned(), opts.web, opts.search_engine.clone(), std::time::Duration::from_secs(opts.cmd_timeout_secs.unwrap_or(120).clamp(5, 1800)));
    host.origin = origin;
    host.browser_on = opts.browser;
    host.mcp_on = !opts.no_external && posture != Posture::Locked;
    host.helper_model = opts.helper_model.as_ref().map(PathBuf::from).filter(|p| p.is_file() && (p.parent() == Some(st.models_dir().as_path()) || st.external_models().iter().any(|e| std::path::Path::new(e) == p.as_path())));
    host.vision = engine_sees;
    st.browser_show.store(opts.browser_window, Ordering::Relaxed);

    let t0 = std::time::Instant::now();
    let result = run_agent_with(&mut client, &mut host, &ws, m, posture, if m == Mode::Code { opts.max_steps.unwrap_or(m.max_steps()).clamp(2, 100) } else { m.max_steps() }, flags, &mut convo);
    host.flush_segment();
    match result {
        Ok(out) => {
            let ms = t0.elapsed().as_millis() as u64;
            // Speed = tokens / time spent writing them (prompt reading and tool runs are not counted).
            let gen = if out.gen_ms > 0 { out.gen_ms } else { ms };
            let tps = if gen > 0 { out.tokens as f32 / (gen as f32 / 1000.0) } else { 0.0 };
            let _ = on_event.send(StreamEvent::Done { tokens: out.tokens, tps, ms, truncated: out.truncated && !out.cancelled, context: out.context_tokens });
        }
        Err(e) => { snugbolt_runtime::applog::error(&format!("chat failed: {e}")); let _ = on_event.send(StreamEvent::Error { message: snugbolt_runtime::llm::friendly(&e) }); }
    }
    Ok(())
}

// ---------- backup: export / import every chat as one JSON file ----------
#[tauri::command(async)]
fn export_chats(st: tauri::State<AppState>, path: String) -> Res<usize> {
    let p = PathBuf::from(&path);
    if !p.extension().map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) { return Err("Choose a .json file name.".into()); }
    let store = st.store.lock().unwrap();
    let chats = store.list_chats().map_err(err)?;
    let mut out = Vec::new();
    for c in &chats {
        let msgs: Vec<_> = store.messages(c.id).map_err(err)?.into_iter().map(|m| serde_json::json!({"role": m.role, "content": m.content, "origin": m.origin, "created_at": m.created_at})).collect();
        out.push(serde_json::json!({"title": c.title, "mode": c.mode, "pinned": c.pinned, "updated_at": c.updated_at, "messages": msgs}));
    }
    drop(store);
    let doc = serde_json::json!({"app": "snugbolt", "format": 1, "exported_at": now(), "chats": out});
    std::fs::write(&p, serde_json::to_string_pretty(&doc).map_err(err)?).map_err(err)?;
    Ok(chats.len())
}

/// Adds the chats from a backup as new chats (nothing existing is replaced). Returns how many were added.
#[tauri::command(async)]
fn import_chats(st: tauri::State<AppState>, path: String) -> Res<usize> {
    let meta = std::fs::metadata(&path).map_err(|_| "Cannot open that file.".to_string())?;
    if meta.len() > 500_000_000 { return Err("That file is too large to be a Snugbolt backup.".into()); }
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|_| "Cannot read that file.".to_string())?).map_err(|_| "That file is not a Snugbolt backup.".to_string())?;
    if v["app"] != "snugbolt" { return Err("That file is not a Snugbolt backup.".into()); }
    let chats = v["chats"].as_array().ok_or("That file is not a Snugbolt backup.")?;
    let mut store = st.store.lock().unwrap();
    let mut n = 0;
    const ROLES: &[&str] = &["user", "assistant", "tool", "think", "sources"];
    for c in chats {
        let title: String = c["title"].as_str().unwrap_or("Imported chat").chars().take(200).collect();
        let mode = if c["mode"] == "code" { "code" } else { "chat" };
        let msgs: Vec<(String, String, String, i64)> = c["messages"].as_array().map(|a| a.iter().filter_map(|m| {
            let role = m["role"].as_str().filter(|r| ROLES.contains(r))?;
            Some((role.to_string(), m["content"].as_str()?.to_string(), m["origin"].as_str().unwrap_or("local").chars().take(80).collect(), m["created_at"].as_i64().unwrap_or(0)))
        }).collect()).unwrap_or_default();
        store.import_chat(&title, mode, c["pinned"].as_bool().unwrap_or(false), c["updated_at"].as_i64().unwrap_or_else(now), &msgs).map_err(err)?;
        n += 1;
    }
    Ok(n)
}

// ---------- storage: what takes space, and cleaning caches (never models or chats) ----------
fn dir_size(p: &std::path::Path) -> (u64, usize) {
    let mut total = (0u64, 0usize);
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_symlink() { continue; }
            if path.is_dir() { let (b, n) = dir_size(&path); total.0 += b; total.1 += n; }
            else if let Ok(m) = e.metadata() { total.0 += m.len(); total.1 += 1; }
        }
    }
    total
}

#[derive(Serialize)]
struct StorageItem { id: &'static str, bytes: u64, files: usize, cleanable: bool }

/// Pictures no chat refers to any more (left over from deleted messages or older versions).
fn orphan_pictures(st: &AppState) -> Vec<PathBuf> {
    let used: std::collections::HashSet<String> = {
        let store = st.store.lock().unwrap();
        let chats = store.list_chats().unwrap_or_default();
        chats.iter().flat_map(|c| store.messages(c.id).unwrap_or_default()).flat_map(|m| match m.role.as_str() {
            "user" => snugbolt_core::agent::split_image_markers(&m.content).1,
            // Browser screenshots shown on tool cards.
            "tool" => serde_json::from_str::<snugbolt_core::agent::ToolCard>(&m.content).ok().and_then(|c| c.image).into_iter().collect(),
            _ => Vec::new(),
        }).collect()
    };
    std::fs::read_dir(st.images_dir()).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && !used.contains(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).collect()).unwrap_or_default()
}

fn partial_downloads(st: &AppState) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(st.models_dir()).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "part" || x == "partial" || x == "tmp").unwrap_or(false)).collect()).unwrap_or_default();
    let dl = st.data_dir.join("engine").join("download");
    if dl.exists() { v.push(dl); }
    v
}

#[tauri::command(async)]
fn storage_info(st: tauri::State<AppState>) -> Vec<StorageItem> {
    let (mb, mn) = dir_size(&st.models_dir());
    let (eb, en) = dir_size(&st.data_dir.join("engine"));
    let (ib, inn) = dir_size(&st.images_dir());
    let (ub, un) = dir_size(&st.undo_dir());
    let (lb, ln) = dir_size(&st.data_dir.join("logs"));
    let db = ["chats.db", "chats.db-wal", "chats.db-shm"].iter().filter_map(|f| std::fs::metadata(st.data_dir.join(f)).ok()).map(|m| m.len()).sum();
    let orphans = orphan_pictures(&st);
    let ob = orphans.iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum();
    let parts = partial_downloads(&st);
    let pb = parts.iter().map(|p| if p.is_dir() { dir_size(p).0 } else { p.metadata().map(|m| m.len()).unwrap_or(0) }).sum();
    vec![
        StorageItem { id: "models", bytes: mb, files: mn, cleanable: false },
        StorageItem { id: "engine", bytes: eb, files: en, cleanable: false },
        StorageItem { id: "chats", bytes: db, files: 1, cleanable: false },
        StorageItem { id: "pictures", bytes: ib, files: inn, cleanable: false },
        StorageItem { id: "orphans", bytes: ob, files: orphans.len(), cleanable: true },
        StorageItem { id: "partial", bytes: pb, files: parts.len(), cleanable: true },
        StorageItem { id: "undo", bytes: ub, files: un, cleanable: true },
        StorageItem { id: "logs", bytes: lb, files: ln, cleanable: true },
    ]
}

/// Clean one cache (or "all" of them). Models, chats and their pictures are never touched here.
#[tauri::command(async)]
fn clear_cache(st: tauri::State<AppState>, which: String) -> Res<u64> {
    let mut freed = 0u64;
    let all = which == "all";
    let mut rm = |p: &std::path::Path| {
        let size = if p.is_dir() { dir_size(p).0 } else { p.metadata().map(|m| m.len()).unwrap_or(0) };
        let ok = if p.is_dir() { std::fs::remove_dir_all(p).is_ok() } else { std::fs::remove_file(p).is_ok() };
        if ok { freed += size; }
    };
    if all || which == "orphans" { for p in orphan_pictures(&st) { rm(&p); } }
    if all || which == "partial" {
        let downloading = !st.downloads.lock().unwrap().is_empty() || st.installing.load(Ordering::SeqCst);
        if downloading && !all { return Err("A download is running. Clean this when it has finished.".into()); }
        if !downloading { for p in partial_downloads(&st) { rm(&p); } }
    }
    if all || which == "undo" { rm(&st.undo_dir()); }
    if all || which == "logs" {
        // The engine's own log is in use while a model runs; the rest goes.
        if let Ok(rd) = std::fs::read_dir(st.data_dir.join("logs")) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.ends_with(".pid") || (n == "llama-server.log" && st.engine.lock().unwrap().is_some()) { continue; }
                rm(&e.path());
            }
        }
    }
    if all || which == "search" { *st.search_cache.lock().unwrap() = Default::default(); snugbolt_runtime::netlog::clear(); }
    snugbolt_runtime::applog::info(&format!("cleaned cache \"{which}\": {freed} bytes"));
    Ok(freed)
}

// ---------- browser access (off unless the user turns it on) ----------
#[derive(Serialize)]
struct WebStatus { running: bool, port: u16, lan: bool, url: String, lan_url: Option<String> }

/// This PC's address on the home network (no packet is sent: a UDP socket only picks the route).
fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.0.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

fn web_status_of(st: &AppState) -> WebStatus {
    match st.web.lock().unwrap().as_ref() {
        Some(w) => WebStatus { running: true, port: w.port, lan: w.lan, url: format!("http://127.0.0.1:{}/?token={}", w.port, w.token), lan_url: if w.lan { lan_ip().map(|ip| format!("http://{ip}:{}/?token={}", w.port, w.token)) } else { None } },
        None => WebStatus { running: false, port: 0, lan: false, url: String::new(), lan_url: None },
    }
}

#[tauri::command(async)]
fn web_start(app: AppHandle, port: u16, lan: bool) -> Res<WebStatus> {
    let st = app.state::<AppState>();
    // Asking again with the same settings changes nothing (the page may ask twice on start).
    if st.web.lock().unwrap().as_ref().map(|w| w.port == port && w.lan == lan).unwrap_or(false) { return Ok(web_status_of(&st)); }
    if let Some(old) = st.web.lock().unwrap().take() { old.stop(); }
    if port < 1024 { return Err("Choose a port from 1024 to 65535.".into()); }
    let server = web::start(app.clone(), port, lan)?;
    *st.web.lock().unwrap() = Some(server);
    Ok(web_status_of(&st))
}

#[tauri::command(async)]
fn web_stop(st: tauri::State<AppState>) { if let Some(w) = st.web.lock().unwrap().take() { w.stop(); } }

#[tauri::command(async)]
fn web_status(st: tauri::State<AppState>) -> WebStatus { web_status_of(&st) }

// ---------- settings file (in the data folder, so a portable copy keeps them) ----------
#[tauri::command(async)]
fn settings_read(st: tauri::State<AppState>) -> Option<String> {
    std::fs::read_to_string(st.data_dir.join("settings.json")).ok().filter(|t| serde_json::from_str::<serde_json::Value>(t).map(|v| v.is_object()).unwrap_or(false))
}
#[tauri::command(async)]
fn settings_write(st: tauri::State<AppState>, json: String) -> Res<()> {
    let v: serde_json::Value = serde_json::from_str(&json).map_err(err)?;
    if !v.is_object() || json.len() > 2_000_000 { return Err("invalid settings".into()); }
    // Write to a temporary file first so a crash mid-write never leaves broken settings.
    let tmp = st.data_dir.join("settings.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&v).map_err(err)?).map_err(err)?;
    std::fs::rename(&tmp, st.data_dir.join("settings.json")).map_err(err)
}

// ---------- diagnostics ----------
#[tauri::command(async)]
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

/// "Update now": download the new installer from GitHub, start it, and close the app so it can replace files.
#[tauri::command(async)]
fn update_install(app: AppHandle, url: String, size: u64, on_event: Channel<InstallEvent>) -> Res<()> {
    let st = app.state::<AppState>();
    if st.portable { return Err("This is the portable version: download the new zip from the release page.".into()); }
    if !url.starts_with("https://github.com/KartikLangwan/") || !url.to_lowercase().ends_with(".exe") { return Err("Unexpected update address.".into()); }
    // Ask GitHub again here (not the page): the installer must be the one the latest release lists, with its checksum.
    let info = snugbolt_runtime::update::check(env!("CARGO_PKG_VERSION"))?.ok_or("No update was found.")?;
    if info.installer.as_deref() != Some(url.as_str()) { return Err("Unexpected update address.".into()); }
    let size = if info.installer_size > 0 { info.installer_size } else { size };
    let dir = st.data_dir.join("updates");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let dest = dir.join(url.rsplit('/').next().unwrap_or("Snugbolt-setup.exe"));
    let never = std::sync::atomic::AtomicBool::new(false);
    install::download_to(&url, &dest, size, &never, &mut |d, t| { let _ = on_event.send(InstallEvent { stage: "engine".into(), done: d, total: t }); })?;
    install::verify_digest(&dest, info.installer_digest.as_deref())?;
    snugbolt_runtime::applog::info(&format!("starting the update installer {}", dest.display()));
    std::process::Command::new(&dest).spawn().map_err(|e| format!("Could not start the installer: {e}"))?;
    if let Some(mut e) = st.engine.lock().unwrap().take() { e.stop(); }
    app.exit(0);
    Ok(())
}

/// Start with Windows (HKCU Run key, current user only, no admin rights). Other systems: nothing to do.
#[tauri::command(async)]
fn autostart_set(on: bool) -> Res<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let exe = std::env::current_exe().map_err(err)?;
        let mut cmd = std::process::Command::new("reg");
        if on { cmd.args(["add", key, "/v", "Snugbolt", "/t", "REG_SZ", "/d", &format!("\"{}\" --autostart", exe.display()), "/f"]); }
        else { cmd.args(["delete", key, "/v", "Snugbolt", "/f"]); }
        let out = cmd.creation_flags(0x0800_0000).output().map_err(err)?;
        if on && !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
    }
    #[cfg(not(windows))]
    let _ = on;
    Ok(())
}

// ---------- AI browser (side panel) ----------
#[derive(Serialize)]
struct BrowserState { available: bool, running: bool, url: String, title: String, tabs: Vec<snugbolt_runtime::browser::TabInfo>, action: Option<snugbolt_runtime::browser::BrowserAction> }

#[tauri::command(async)]
fn browser_state(st: tauri::State<AppState>) -> BrowserState {
    let available = snugbolt_runtime::browser::find_executable().is_some();
    let mut g = st.browser.lock().unwrap();
    let live = g.as_mut().map(|b| b.is_running()).unwrap_or(false);
    match g.as_mut() {
        Some(b) if live => { let tabs = b.tabs().unwrap_or_default(); let i = b.info().ok(); BrowserState { available, running: true, url: i.as_ref().map(|i| i.url.clone()).unwrap_or_default(), title: i.map(|i| i.title).unwrap_or_default(), tabs, action: b.last_action() } }
        _ => BrowserState { available, running: false, url: String::new(), title: String::new(), tabs: Vec::new(), action: None },
    }
}





/// Forget everything the AI browser stored (cookies, cache, history).
#[tauri::command(async)]
fn browser_clear_data(st: tauri::State<AppState>) -> Res<()> {
    if let Some(mut b) = st.browser.lock().unwrap().take() { b.stop(); }
    snugbolt_runtime::browser::Browser::clear_profile(&st.browser_profile()).map_err(err)
}

/// Temperature guard settings (from Settings > Hardware): on/off and the limits in degrees.
#[tauri::command]
fn set_thermal(st: tauri::State<AppState>, on: bool, gpu_on: bool, cpu_on: bool, gpu_limit: u32, cpu_limit: u32) {
    st.thermal_on.store(on, Ordering::Relaxed);
    st.thermal_gpu.store(gpu_on, Ordering::Relaxed);
    st.thermal_cpu.store(cpu_on, Ordering::Relaxed);
    st.gpu_limit.store(gpu_limit.clamp(60, 95), Ordering::Relaxed);
    st.cpu_limit.store(cpu_limit.clamp(60, 100), Ordering::Relaxed);
    if !on { st.throttle.store(0, Ordering::Relaxed); }
}

/// The last temperatures and what the guard is doing (updated every few seconds while a model is loaded).
#[tauri::command]
fn thermal_status(st: tauri::State<AppState>) -> host::ThermalStatus { st.thermal.lock().unwrap().clone() }

/// Close button behaviour: minimise to the taskbar (default: Windows then shows its normal hover preview) or hide to the tray.
#[tauri::command]
fn set_close_action(st: tauri::State<AppState>, action: String) { st.close_action.store(match action.as_str() { "tray" => 1, "minimize" => 2, _ => 0 }, Ordering::Relaxed); }

/// The text shown when the pointer rests on the tray icon (engine and model status), set by the page.
#[tauri::command]
fn set_tray_status(app: AppHandle, text: String) {
    if let Some(tray) = app.tray_by_id("main") { let _ = tray.set_tooltip(Some(text.chars().take(120).collect::<String>())); }
}

/// Really quit: stops the engine, then exits (also reachable from the tray menu).
#[tauri::command]
fn quit_app(app: AppHandle) {
    if let Some(st) = app.try_state::<AppState>() { st.stop_all(); }
    app.exit(0);
}

/// View > Full screen (F11). Returns whether the window is now full screen.
#[tauri::command]
fn toggle_fullscreen(app: AppHandle) -> Res<bool> {
    let w = app.get_webview_window("main").ok_or("no window")?;
    let on = !w.is_fullscreen().map_err(err)?;
    w.set_fullscreen(on).map_err(err)?;
    Ok(on)
}

#[tauri::command]
fn launched_at_login() -> bool { std::env::args().any(|a| a == "--autostart") }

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
#[tauri::command(async)]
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

    let root_path = match st.check_root(&root) { Ok(p) => p, Err(e) => { send("err", &e, None); send("exit", "", Some(1)); return Ok(()); } };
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

#[tauri::command(async)]
fn term_cwd(st: tauri::State<AppState>, root: String) -> String {
    st.term_cwd.lock().unwrap().get(&root).map(|p| p.display().to_string()).unwrap_or(root)
}

#[tauri::command(async)]
fn git_status(st: tauri::State<AppState>, root: String) -> Res<snugbolt_runtime::git::GitStatus> { Ok(snugbolt_runtime::git::status(&st.check_root(&root)?)) }

#[tauri::command(async)]
fn git_diff(st: tauri::State<AppState>, root: String, path: String, untracked: bool) -> Res<Vec<snugbolt_core::workspace::DiffLine>> {
    let root = st.check_root(&root)?;
    // The file must be inside the project folder (no `..`, no absolute paths, no symlink escapes).
    let real = Workspace::new(vec![root.clone()]).resolve(&path).map_err(err)?;
    let rel = real.strip_prefix(&root).map_err(err)?.to_string_lossy().replace('\\', "/");
    snugbolt_runtime::git::diff(&root, &rel, untracked)
}

/// `@file` suggestions across every project folder (paths are relative to their folder).
#[tauri::command(async)]
fn workspace_files(st: tauri::State<AppState>, query: String, root: Option<String>) -> Vec<String> {
    let roots: Vec<PathBuf> = match root.as_deref().filter(|r| !r.is_empty()) { Some(r) => st.check_root(r).into_iter().collect(), None => st.workspaces().into_iter().map(PathBuf::from).collect() };
    Workspace::new(roots).find_files(&query, 12)
}

/// Undo an applied edit from its saved record, then mark the stored tool card as undone.
#[tauri::command(async)]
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

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") { let _ = w.show(); let _ = w.unminimize(); let _ = w.set_focus(); }
}

fn main() {
    // The code sandbox runs in a copy of this program started with this flag: no window, no Tauri, just the script.
    if std::env::args().nth(1).as_deref() == Some(snugbolt_runtime::sandbox::CHILD_FLAG) { snugbolt_runtime::sandbox::child_main(); }
    tauri::Builder::default()
        // Opening Snugbolt again (Start menu, shortcut) shows the running window instead of a second copy.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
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
            install::prune_old(&data_dir.join("engine")); // engine versions that were still in use at the last update
            let store = Store::open(&data_dir.join("chats.db"))?;
            app.manage(AppState::new(store, data_dir, paths::is_portable(&exe_dir)));
            // Temperature guard: every few seconds while a model is loaded (nothing runs, nothing is read otherwise).
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    let st = handle.state::<AppState>();
                    let running = st.engine.lock().unwrap().as_mut().map(|e| e.is_running()).unwrap_or(false);
                    if running { st.thermal_step(); } else if st.throttle.swap(0, Ordering::Relaxed) > 0 || st.thermal.lock().unwrap().hot.is_some() { *st.thermal.lock().unwrap() = Default::default(); }
                    st.close_idle_browser(std::time::Duration::from_secs(5 * 60));
                });
            }
            // System tray: closing the window hides it here; click the icon (or Open) to bring it back.
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
                let open = MenuItem::with_id(app, "open", "Open Snugbolt", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&open, &quit])?;
                let mut tb = TrayIconBuilder::with_id("main").tooltip("Snugbolt").menu(&menu).show_menu_on_left_click(false)
                    .on_menu_event(|app, ev| match ev.id().as_ref() {
                        "open" => show_main(app),
                        "quit" => {
                            if let Some(st) = app.try_state::<AppState>() { st.stop_all(); }
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, ev| {
                        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev { show_main(tray.app_handle()); }
                    });
                if let Some(icon) = app.default_window_icon() { tb = tb.icon(icon.clone()); }
                tb.build(app)?;
            }
            // Started with Windows: start hidden in the tray until the user opens it.
            if std::env::args().any(|x| x == "--autostart") {
                if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); }
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            // The close button does what Settings says: quit (default), hide to the tray, or minimise. Quit in the tray menu and Ctrl+Q always exit.
            if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
                if w.label() == "main" {
                    let st = w.try_state::<AppState>();
                    let action = st.as_ref().map(|st| st.close_action.load(Ordering::Relaxed)).unwrap_or(0);
                    match action {
                        1 => { api.prevent_close(); let _ = w.hide(); }
                        2 => { api.prevent_close(); let _ = w.minimize(); }
                        _ => {
                            // Quit. If an answer, an install or a download is running, the page asks first (it calls quit_app on "yes").
                            let working = st.as_ref().map(|st| st.busy.load(Ordering::SeqCst) || st.installing.load(Ordering::SeqCst) || !st.downloads.lock().unwrap().is_empty()).unwrap_or(false);
                            api.prevent_close();
                            if working { use tauri::Emitter; let _ = w.emit("snugbolt:confirm-quit", ()); }
                            else { if let Some(st) = st { st.stop_all(); } w.app_handle().exit(0); }
                        }
                    }
                    return;
                }
            }
            // Stop the engine process when the app closes, so no llama-server is left behind.
            if let tauri::WindowEvent::Destroyed = ev {
                if let Some(st) = w.try_state::<AppState>() { st.stop_all(); }
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_info, list_chats, create_chat, rename_chat, delete_chat, pin_chat, search_chats, list_messages, clear_all_data, system_prompt, model_fit,
            hardware_info, system_status, open_path, open_models_folder, engine_status, engine_install, cancel_install, engine_uninstall, reveal_model,
            recommend_models, benchmark_model, self_test, list_models, import_model, set_model_mmproj, delete_model, hf_search, hf_files, hf_token_status, hf_token_set, hf_token_clear, download_model, cancel_download, load_model, cancel_load, unload_model,
            list_workspaces, add_workspace, remove_workspace, workspace_dir,
            approve_tool, cancel_chat, chat_send, term_run, term_cancel, term_cwd, git_status, git_diff, workspace_files, undo_edit, cloud_list, cloud_save, cloud_set_key, cloud_clear_key, cloud_fetch_models, mcp_list, mcp_save, mcp_import, save_image, read_image, read_image_path, read_attachment, save_text, web_start, web_stop, web_status, storage_info, clear_cache, export_chats, import_chats, settings_read, settings_write, read_log, log_frontend, diagnostics, net_log, clear_net_log, check_update, update_install, autostart_set, set_close_action, set_tray_status, set_thermal, thermal_status, browser_state, compact_chat, browser_clear_data, quit_app, toggle_fullscreen, launched_at_login
        ])
        .run(tauri::generate_context!())
        .expect("error while running Snugbolt");
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_without_a_date_library() {
        assert_eq!(super::date_from_unix(0), "1970-01-01");
        assert_eq!(super::date_from_unix(951_782_400), "2000-02-29");
        assert_eq!(super::date_from_unix(1_795_910_400), "2026-11-29");
    }
}
