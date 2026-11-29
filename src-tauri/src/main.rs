#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use snugbolt_core::{
    fit::{estimate_fit, Fit},
    paths,
    prompt::{build_system_prompt, estimate_tokens},
    store::{Chat, Message, Store},
    tools::Mode,
};
use std::sync::Mutex;
use tauri::Manager;

struct AppState {
    store: Mutex<Store>,
    portable: bool,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct AppInfo {
    name: &'static str,
    version: &'static str,
    portable: bool,
    tagline: &'static str,
}

#[tauri::command]
fn app_info(state: tauri::State<AppState>) -> AppInfo {
    AppInfo {
        name: snugbolt_core::APP_NAME,
        version: env!("CARGO_PKG_VERSION"),
        portable: state.portable,
        tagline: snugbolt_core::TAGLINE,
    }
}

#[tauri::command]
fn list_chats(state: tauri::State<AppState>) -> Result<Vec<Chat>, String> {
    state.store.lock().unwrap().list_chats().map_err(err)
}

#[tauri::command]
fn create_chat(state: tauri::State<AppState>, title: String, mode: String) -> Result<Chat, String> {
    state.store.lock().unwrap().create_chat(&title, &mode, now()).map_err(err)
}

#[tauri::command]
fn rename_chat(state: tauri::State<AppState>, id: i64, title: String) -> Result<(), String> {
    state.store.lock().unwrap().rename_chat(id, &title).map_err(err)
}

#[tauri::command]
fn delete_chat(state: tauri::State<AppState>, id: i64) -> Result<(), String> {
    state.store.lock().unwrap().delete_chat(id).map_err(err)
}

#[tauri::command]
fn list_messages(state: tauri::State<AppState>, chat_id: i64) -> Result<Vec<Message>, String> {
    state.store.lock().unwrap().messages(chat_id).map_err(err)
}

#[tauri::command]
fn add_message(state: tauri::State<AppState>, chat_id: i64, role: String, content: String, origin: String) -> Result<Message, String> {
    state.store.lock().unwrap().add_message(chat_id, &role, &content, &origin, now()).map_err(err)
}

#[tauri::command]
fn clear_all_data(state: tauri::State<AppState>) -> Result<(), String> {
    state.store.lock().unwrap().clear_all().map_err(err)
}

#[derive(Serialize)]
struct PromptInfo {
    text: String,
    tokens: usize,
}

#[tauri::command]
fn system_prompt(date: String, mode: String) -> PromptInfo {
    let m = if mode == "code" { Mode::Code } else { Mode::Chat };
    let text = build_system_prompt(&date, m);
    PromptInfo { tokens: estimate_tokens(&text), text }
}

#[tauri::command]
fn model_fit(model_bytes: u64, vram_bytes: u64, ram_bytes: u64) -> Fit {
    estimate_fit(model_bytes, vram_bytes, ram_bytes)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                .unwrap_or_default();
            let os_dir = app.path().app_data_dir()?;
            let data_dir = paths::resolve_data_dir(&exe_dir, &os_dir);
            std::fs::create_dir_all(&data_dir)?;
            let store = Store::open(&data_dir.join("chats.db"))?;
            app.manage(AppState { store: Mutex::new(store), portable: paths::is_portable(&exe_dir) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info, list_chats, create_chat, rename_chat, delete_chat, list_messages,
            add_message, clear_all_data, system_prompt, model_fit
        ])
        .run(tauri::generate_context!())
        .expect("error while running Snugbolt");
}
