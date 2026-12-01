// One API for the UI. Inside Tauri it calls Rust commands; in a plain browser (dev preview and
// screenshots) it falls back to a mock so the whole UI can be developed and tested anywhere.
import { Channel, invoke as tauriInvoke } from "@tauri-apps/api/core";
import type { mock as MockType } from "./mock";

// The browser-preview backend is loaded only outside the desktop app, so it never ships in the app's start-up code.
type AsyncFns<T> = { [K in keyof T]: T[K] extends (...a: infer A) => infer R ? (...a: A) => Promise<Awaited<R>> : never };
const mock = new Proxy({} as AsyncFns<typeof MockType>, {
  get: (_t, k: string) => (...args: unknown[]) => import("./mock").then((m) => (m.mock as unknown as Record<string, (...a: unknown[]) => unknown>)[k](...args)),
});
import type { Attachment } from "./attachments";
import type { CloudProvider, ProviderInfo } from "./cloud";
import type { McpConfig, McpServerInfo } from "./mcp";
import type {
  Bench, ChatSendArgs, DiffLine, DownloadEvent, EngineStatus, Entry, GitStatus, Hardware, HfFile, HfModel, InstallEvent, LocalModel, RecommendResult, SearchHit, SelfTestEvent, StreamEvent, SystemUsage, ThermalStatus, BrowserState, PageInfo, TermEvent,
} from "./types";

/** `project`: the folder a Code session works in ("" for chats and for sessions from before projects). */
export interface Chat { id: number; title: string; mode: string; updated_at: number; pinned?: boolean; project?: string }
export interface Message { id: number; chat_id: number; role: string; content: string; origin: string; created_at: number }
export interface AppInfo { name: string; version: string; portable: boolean; tagline: string; data_dir: string; runtime: "tauri" | "browser" | "web" }
export type Fit = "gpu" | "tight" | "partial" | "too_big";
export interface LoadOpts { ctx: number; idleMinutes: number; threads: number; flashAttn: boolean; kvQuant?: boolean }

export interface WebStatus { running: boolean; port: number; lan: boolean; url: string; lan_url: string | null }
export interface StorageItem { id: string; bytes: number; files: number; cleanable: boolean }
export interface NetEvent { at: number; purpose: string; host: string }
export interface UpdateInfo { current: string; latest: string; newer: boolean; url: string; installer?: string | null; installer_size?: number; notes?: string }

let mockHfToken = false;
export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
/** Opened in a browser through Snugbolt's own browser access (Settings > Browser access). */
export const inWeb = !inTauri && typeof window !== "undefined" && "__SNUGBOLT_WEB__" in window;
/** A real backend is there (desktop app or browser access); otherwise the browser preview uses the mock. */
const live = inTauri || inWeb;

// The access token arrives once in the address (?token=...). It is kept for this tab only and removed from
// the address bar, so it does not end up in history or screenshots.
let webToken = "";
if (inWeb) {
  const u = new URL(location.href);
  const fromUrl = u.searchParams.get("token");
  try {
    if (fromUrl) { sessionStorage.setItem("snugbolt.token", fromUrl); u.searchParams.delete("token"); history.replaceState(null, "", u.pathname + u.search + u.hash); }
    webToken = fromUrl ?? sessionStorage.getItem("snugbolt.token") ?? "";
  } catch { webToken = fromUrl ?? ""; }
}

class WebChannel<T> { constructor(public cb?: (e: T) => void) {} }

function chan<T>(cb?: (e: T) => void): Channel<T> {
  if (inWeb) return new WebChannel<T>(cb) as unknown as Channel<T>;
  const c = new Channel<T>();
  c.onmessage = (e) => cb?.(e);
  return c;
}

/** Desktop: Tauri's IPC. Browser access: the same command names over HTTP (streams as server-sent events). */
/** Desktop-only reads answer with "nothing" in the browser instead of an error. */
const WEB_EMPTY: Record<string, unknown> = { list_workspaces: [], mcp_list: [], check_update: null, net_log: [], hf_token_status: false, workspace_files: [] };

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) return tauriInvoke<T>(cmd, args);
  if (cmd in WEB_EMPTY) return WEB_EMPTY[cmd] as T;
  const stream = args ? (Object.values(args).find((v) => v instanceof WebChannel) as WebChannel<unknown> | undefined) : undefined;
  const body = JSON.stringify({ cmd, args: args ? Object.fromEntries(Object.entries(args).filter(([, v]) => !(v instanceof WebChannel))) : {} });
  const headers = { "Content-Type": "application/json", "X-Snugbolt-Token": webToken };
  if (!stream) {
    // Reads are retried once if the answer does not come (a dropped connection must never hang the app).
    const readOnly = /^(list_|engine_status|app_info|hardware_info|cloud_list|settings_read|read_image|model_fit|search_chats)/.test(cmd);
    const attempt = async () => {
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), readOnly ? 15000 : 120000);
      try { return await fetch("/api/invoke", { method: "POST", headers, body, signal: ctrl.signal }); } finally { clearTimeout(timer); }
    };
    let r: Response;
    try { r = await attempt(); } catch (e) { if (!readOnly) throw new Error("Snugbolt did not answer. Is the desktop app still running?"); r = await attempt(); }
    const j = await r.json().catch(() => ({ ok: false, error: `HTTP ${r.status}` }));
    if (!r.ok && !("ok" in j)) throw new Error(`HTTP ${r.status}`);
    if (!j.ok) throw new Error(j.error ?? `HTTP ${r.status}`);
    return j.data as T;
  }
  const r = await fetch("/api/stream", { method: "POST", headers, body });
  if (!r.ok || !r.body) { const j = await r.json().catch(() => ({})); throw new Error(j.error ?? `HTTP ${r.status}`); }
  const reader = r.body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  let end: { ok: boolean; data?: unknown; error?: string } | null = null;
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true });
    let i: number;
    while ((i = buf.indexOf("\n\n")) >= 0) {
      const block = buf.slice(0, i); buf = buf.slice(i + 2);
      const isEnd = block.startsWith("event: end");
      const data = block.split("\n").filter((l) => l.startsWith("data: ")).map((l) => l.slice(6)).join("\n");
      if (!data) continue;
      const parsed = JSON.parse(data);
      if (isEnd) end = parsed; else stream.cb?.(parsed);
    }
    if (end) { void reader.cancel().catch(() => {}); break; } // finished: do not wait for the connection to close
  }
  if (!end) throw new Error("The connection to Snugbolt was lost.");
  if (!end.ok) throw new Error(end.error ?? "failed");
  return end.data as T;
}

export const backend = {
  async appInfo(): Promise<AppInfo> {
    if (!live) return mock.appInfo();
    return { ...(await invoke<Omit<AppInfo, "runtime">>("app_info")), runtime: inWeb ? "web" : "tauri" };
  },
  listChats: (): Promise<Chat[]> => (live ? invoke("list_chats") : mock.listChats()),
  createChat: (title: string, mode: string, project?: string): Promise<Chat> => (live ? invoke("create_chat", { title, mode, project: project || null }) : mock.createChat(title, mode, project)),
  renameChat: (id: number, title: string): Promise<void> => (live ? invoke("rename_chat", { id, title }) : mock.renameChat(id, title)),
  deleteChat: (id: number): Promise<void> => (live ? invoke("delete_chat", { id }) : mock.deleteChat(id)),
  pinChat: (id: number, pinned: boolean): Promise<void> => (live ? invoke("pin_chat", { id, pinned }) : mock.pinChat(id, pinned)),
  searchChats: (query: string): Promise<SearchHit[]> => (live ? invoke("search_chats", { query }) : mock.searchChats(query)),
  listMessages: (chatId: number): Promise<Message[]> => (live ? invoke("list_messages", { chatId }) : mock.listMessages(chatId)),
  clearAll: (): Promise<void> => (live ? invoke("clear_all_data") : mock.clearAll()),
  modelFit: (modelBytes: number, vramBytes: number, ramBytes: number): Promise<Fit> =>
    live ? invoke("model_fit", { modelBytes, vramBytes, ramBytes }) : Promise.resolve(estimateFitMirror(modelBytes, vramBytes, ramBytes)),

  systemStatus: (): Promise<SystemUsage> => (live ? invoke("system_status") : Promise.resolve({ ram_free_mb: (window as unknown as { __freeMb?: number }).__freeMb ?? 9000, ram_total_mb: 16384, vram_free_mb: 4000 })),
  hardware: (): Promise<Hardware> => (live ? invoke("hardware_info") : mock.hardware()),
  engineStatus: (): Promise<EngineStatus> => (live ? invoke("engine_status") : mock.engineStatus()),
  engineInstall: (backendName: string, on: (e: InstallEvent) => void): Promise<string> =>
    live ? invoke("engine_install", { backend: backendName, onEvent: chan(on) }) : mock.engineInstall(on),
  cancelInstall: (): Promise<void> => (live ? invoke("cancel_install") : Promise.resolve()),
  engineUninstall: (): Promise<void> => (live ? invoke("engine_uninstall") : mock.engineUninstall()),
  /** Open a file of the project in its default app ("open") or show it in the file manager ("reveal"). */
  openPath: (path: string, how: "open" | "reveal", root?: string): Promise<void> => (live ? invoke("open_path", { root: root ?? null, path, how }) : (window as unknown as { __openFail?: string }).__openFail ? Promise.reject(new Error((window as unknown as { __openFail?: string }).__openFail)) : Promise.resolve()), // browser preview: the test hook makes it fail
  openModelsFolder: (): Promise<void> => (live ? invoke("open_models_folder") : Promise.resolve()),
  revealModel: (path: string): Promise<void> => (live ? invoke("reveal_model", { path }) : Promise.resolve()),

  listModels: (): Promise<LocalModel[]> => (live ? invoke("list_models") : mock.listModels()),
  importModel: (path: string): Promise<void> => (live ? invoke("import_model", { path }) : mock.importModel(path)),
  deleteModel: (path: string): Promise<void> => (live ? invoke("delete_model", { path }) : mock.deleteModel(path)),
  hfSearch: (query: string): Promise<HfModel[]> => (live ? invoke("hf_search", { query }) : mock.hfSearch(query)),
  hfFiles: (repo: string): Promise<HfFile[]> => (live ? invoke("hf_files", { repo }) : mock.hfFiles(repo)),
  downloadModel: (repo: string, file: string, on: (e: DownloadEvent) => void, saveAs?: string): Promise<string> =>
    live ? invoke("download_model", { repo, file, saveAs: saveAs ?? null, onEvent: chan(on) }) : mock.downloadModel(repo, file, on, saveAs),
  recommendModels: (): Promise<RecommendResult> => (live ? invoke("recommend_models") : mock.recommendModels()),
  /** The Hugging Face token lives in the OS keychain; the page can only set, clear or ask whether one exists. */
  hfTokenStatus: (): Promise<boolean> => (live ? invoke("hf_token_status") : Promise.resolve(mockHfToken)),
  hfTokenSet: (token: string): Promise<void> => (live ? invoke("hf_token_set", { token }) : (mockHfToken = true, Promise.resolve())),
  hfTokenClear: (): Promise<void> => (live ? invoke("hf_token_clear") : (mockHfToken = false, Promise.resolve())),
  selfTest: (on: (e: SelfTestEvent) => void, quick = false): Promise<void> => (live ? invoke("self_test", { quick, onEvent: chan(on) }) : mock.selfTest(on, quick)),
  benchmark: (): Promise<Bench> => (live ? invoke("benchmark_model") : mock.benchmark()),
  cancelDownload: (id: string): Promise<void> => (live ? invoke("cancel_download", { id }) : mock.cancelDownload(id)),
  loadModel: (path: string, o: LoadOpts): Promise<number> =>
    live ? invoke("load_model", { path, ctx: o.ctx, idleMinutes: o.idleMinutes, threads: o.threads, flashAttn: o.flashAttn, kvQuant: !!o.kvQuant }) : mock.loadModel(path),
  cancelLoad: (): Promise<void> => (live ? invoke("cancel_load") : Promise.resolve()),
  unloadModel: (): Promise<void> => (live ? invoke("unload_model") : mock.unloadModel()),

  listWorkspaces: (): Promise<string[]> => (live ? invoke("list_workspaces") : mock.listWorkspaces()),
  addWorkspace: (path: string): Promise<string[]> => (live ? invoke("add_workspace", { path }) : mock.addWorkspace(path)),
  removeWorkspace: (path: string): Promise<string[]> => (live ? invoke("remove_workspace", { path }) : mock.removeWorkspace(path)),
  workspaceDir: (root: string, rel: string): Promise<Entry[]> => (live ? invoke("workspace_dir", { root, rel }) : mock.workspaceDir(rel)),

  approveTool: (id: string, allow: boolean): Promise<void> => (live ? invoke("approve_tool", { id, allow }) : mock.approveTool(id, allow)),
  cancelChat: (): Promise<void> => (live ? invoke("cancel_chat") : mock.cancelChat()),
  chatSend(a: ChatSendArgs, on: (e: StreamEvent) => void): Promise<void> {
    if (!live) return mock.chatSend(a, on);
    return invoke("chat_send", { opts: { chatId: a.chatId, mode: a.mode, text: a.text, posture: a.posture, date: a.date, temperature: a.temperature, web: a.web, searchEngine: a.searchEngine, regenerate: !!a.regenerate, editFrom: a.editFrom ?? null, maxSteps: a.maxSteps, cmdTimeoutSecs: a.cmdTimeoutSecs, projectInstructions: !!a.projectInstructions, think: a.think ?? "auto", interpreter: a.interpreter !== false, browser: !!a.browser, helperModel: a.helperModel ?? null, browserWindow: !!a.browserWindow, maxRetries: a.maxRetries ?? 3, customInstructions: a.customInstructions ?? "", cloud: a.cloud ?? null, compactModel: a.compactModel || null }, onEvent: chan(on) });
  },

  termRun: (root: string, command: string, timeoutSecs: number, on: (e: TermEvent) => void): Promise<void> =>
    live ? invoke("term_run", { root, command, timeoutSecs, onEvent: chan(on) }) : mock.termRun(root, command, on),
  termCancel: (): Promise<void> => (live ? invoke("term_cancel") : mock.termCancel()),
  termCwd: (root: string): Promise<string> => (live ? invoke("term_cwd", { root }) : Promise.resolve(root)),
  gitStatus: (root: string): Promise<GitStatus> => (live ? invoke("git_status", { root }) : mock.gitStatus()),
  gitDiff: (root: string, path: string, untracked: boolean): Promise<DiffLine[]> => (live ? invoke("git_diff", { root, path, untracked }) : mock.gitDiff(path)),
  workspaceFiles: (query: string, root?: string): Promise<string[]> => (live ? invoke("workspace_files", { query, root: root || null }) : mock.workspaceFiles(query)),
  undoEdit: (chatId: number, cardId: string): Promise<void> => (live ? invoke("undo_edit", { chatId, cardId }) : mock.undoEdit(cardId)),

  webStart: (port: number, lan: boolean): Promise<WebStatus> => (inTauri ? invoke("web_start", { port, lan }) : Promise.reject(new Error("Browser access is set up in the desktop app."))),
  webStop: (): Promise<void> => (inTauri ? invoke("web_stop") : Promise.resolve()),
  webStatus: (): Promise<WebStatus> => (inTauri ? invoke("web_status") : Promise.resolve({ running: false, port: 0, lan: false, url: "", lan_url: null })),
  settingsRead: (): Promise<string | null> => invoke("settings_read"),
  settingsWrite: (json: string): Promise<void> => invoke("settings_write", { json }),
  storageInfo: (): Promise<StorageItem[]> => (live ? invoke("storage_info") : mock.storageInfo()),
  clearCache: (which: string): Promise<number> => (live ? invoke("clear_cache", { which }) : mock.clearCache(which)),
  readLog: (kind: "engine" | "app", lines = 200): Promise<string> => (live ? invoke("read_log", { kind, lines }) : mock.readLog(kind)),
  logFrontend: (level: "info" | "error", message: string): Promise<void> => (live ? invoke("log_frontend", { level, message }) : Promise.resolve()),
  diagnostics: (): Promise<string> => (live ? invoke("diagnostics") : mock.diagnostics()),
  netLog: (): Promise<NetEvent[]> => (live ? invoke("net_log") : mock.netLog()),
  clearNetLog: (): Promise<void> => (live ? invoke("clear_net_log") : mock.clearNetLog()),
  updateInstall: (url: string, size: number, on: (e: InstallEvent) => void): Promise<void> => invoke("update_install", { url, size, onEvent: chan(on) }),
  setCloseToTray: (on: boolean): Promise<void> => (inTauri ? invoke("set_close_to_tray", { on }) : Promise.resolve()),
  setTrayStatus: (text: string): Promise<void> => (inTauri ? invoke("set_tray_status", { text }) : Promise.resolve()),
  quitApp: (): Promise<void> => (inTauri ? invoke("quit_app") : Promise.resolve()),
  thermalStatus: (): Promise<ThermalStatus> => (live ? invoke("thermal_status") : Promise.resolve(mockThermal())),
  setThermal: (on: boolean, gpuOn: boolean, cpuOn: boolean, gpuLimit: number, cpuLimit: number): Promise<void> => (live ? invoke("set_thermal", { on, gpuOn, cpuOn, gpuLimit, cpuLimit }) : Promise.resolve()),
  browserState: (): Promise<BrowserState> => (live ? invoke("browser_state") : mock.browserState()),
  browserShot: (): Promise<string | null> => (live ? invoke("browser_shot") : mock.browserShot()),
  /** The panel's size, so the page is laid out for it. */
  browserView: (width: number, height: number): Promise<void> => (live ? invoke("browser_view", { width: Math.round(width), height: Math.round(height) }) : Promise.resolve()),
  /** The user clicked, scrolled or typed on the page picture. */
  browserInput: (a: { kind: "click" | "scroll" | "key"; x?: number; y?: number; dy?: number; key?: string; text?: string }): Promise<void> => (live ? invoke("browser_input", { kind: a.kind, x: a.x ?? null, y: a.y ?? null, dy: a.dy ?? null, key: a.key ?? null, text: a.text ?? null }) : mock.browserInput(a)),
  browserGo: (url: string, showWindow?: boolean): Promise<PageInfo> => (live ? invoke("browser_go", { url, showWindow: showWindow ?? null }) : mock.browserGo(url)),
  browserBack: (): Promise<PageInfo> => (live ? invoke("browser_back") : mock.browserGo("https://example.com")),
  browserReload: (): Promise<PageInfo> => (live ? invoke("browser_reload") : mock.browserGo("https://example.com")),
  /** View > Full screen. The browser preview uses the page's own full screen. */
  toggleFullscreen: async (): Promise<boolean> => {
    if (live) return invoke("toggle_fullscreen");
    if (document.fullscreenElement) { await document.exitFullscreen().catch(() => {}); return false; }
    await document.documentElement.requestFullscreen?.().catch(() => {}); return !!document.fullscreenElement;
  },
  /** /compact: summarise the older part of a chat now. Returns how many stored messages the summary covers. */
  compactChat: (chatId: number, mode: string, compactModel?: string): Promise<[number, string]> => (live ? invoke("compact_chat", { chatId, mode, compactModel: compactModel || null }) : mock.compactChat(chatId)),
  browserClose: (): Promise<void> => (live ? invoke("browser_close") : mock.browserClose()),
  /** Tabs from the panel: a new tab (optionally with an address), switch to one, close one (0-based). */
  browserTab: (action: "new" | "switch" | "close", index?: number, url?: string): Promise<void> => (live ? invoke("browser_tab", { action, index: index ?? null, url: url ?? null }) : mock.browserTab(action, index, url)),
  browserExternal: (): Promise<void> => (live ? invoke("browser_external") : Promise.resolve()),
  browserClearData: (): Promise<void> => (live ? invoke("browser_clear_data") : Promise.resolve()),
  launchedAtLogin: (): Promise<boolean> => (inTauri ? invoke("launched_at_login") : Promise.resolve(false)),
  autostartSet: (on: boolean): Promise<void> => (inTauri ? invoke("autostart_set", { on }) : Promise.resolve()),
  checkUpdate: (): Promise<UpdateInfo | null> => (live ? invoke("check_update") : mock.checkUpdate()),
  cloudList: (): Promise<ProviderInfo[]> => (live ? invoke("cloud_list") : mock.cloudList()),
  cloudSave: (providers: CloudProvider[]): Promise<ProviderInfo[]> => (live ? invoke("cloud_save", { providers }) : mock.cloudSave(providers)),
  cloudSetKey: (id: string, key: string): Promise<void> => (live ? invoke("cloud_set_key", { id, key }) : mock.cloudSetKey(id, key)),
  cloudClearKey: (id: string): Promise<void> => (live ? invoke("cloud_clear_key", { id }) : mock.cloudClearKey(id)),
  cloudFetchModels: (id: string): Promise<string[]> => (live ? invoke("cloud_fetch_models", { id }) : mock.cloudFetchModels(id)),
  mcpList: (): Promise<McpServerInfo[]> => (live ? invoke("mcp_list") : mock.mcpList()),
  mcpSave: (servers: McpConfig[]): Promise<McpServerInfo[]> => (live ? invoke("mcp_save", { servers }) : mock.mcpSave(servers)),
  mcpImport: (text: string): Promise<McpConfig[]> => (live ? invoke("mcp_import", { text }) : mock.mcpImport(text)),
  saveImage: (dataUrl: string): Promise<string> => (live ? invoke("save_image", { dataUrl }) : mock.saveImage(dataUrl)),
  readImage: (name: string): Promise<string> => (live ? invoke("read_image", { name }) : mock.readImage(name)),
  /** A picture dropped onto the window arrives as a path; Rust reads it so the page can shrink it. */
  readImagePath: (path: string): Promise<string> => (live ? invoke("read_image_path", { path }) : Promise.reject(new Error("not available"))),
  readAttachment: (path: string): Promise<Attachment> => (live ? invoke("read_attachment", { path }) : mock.readAttachment(path)),
  async pickFiles(): Promise<string[]> {
    if (inWeb) return [];
    if (!inTauri) return mock.pickFiles();
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ multiple: true, filters: [{ name: "Documents", extensions: ["pdf", "docx", "pptx", "xlsx", "txt", "md", "markdown", "csv", "tsv", "json", "jsonl", "log", "xml", "yaml", "yml", "toml", "ini", "html", "css", "js", "ts", "tsx", "jsx", "py", "rs", "go", "java", "c", "cpp", "h", "cs", "rb", "php", "sh", "ps1", "sql"] }, { name: "All files", extensions: ["*"] }] });
    return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
  },
  async saveText(defaultName: string, content: string): Promise<boolean> {
    if (!inTauri) {
      const url = URL.createObjectURL(new Blob([content], { type: "text/markdown" }));
      const a = document.createElement("a");
      a.href = url; a.download = defaultName; a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      return true;
    }
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({ defaultPath: defaultName, filters: [{ name: "Markdown", extensions: ["md"] }, { name: "Text", extensions: ["txt"] }] });
    if (!path) return false;
    await invoke("save_text", { path, content });
    return true;
  },

  /** Save every chat to one JSON file the user picks. Returns how many chats, or null if cancelled. */
  async exportChats(): Promise<number | null> {
    const name = `snugbolt-chats-${new Date().toISOString().slice(0, 10)}.json`;
    if (!inTauri) {
      const chats = await mock.listChats();
      const url = URL.createObjectURL(new Blob([JSON.stringify({ app: "snugbolt", format: 1, chats })], { type: "application/json" }));
      const a = document.createElement("a"); a.href = url; a.download = name; a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      return chats.length;
    }
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({ defaultPath: name, filters: [{ name: "Snugbolt backup", extensions: ["json"] }] });
    return path ? invoke<number>("export_chats", { path }) : null;
  },
  /** Add the chats from a backup file as new chats. Returns how many, or null if cancelled. */
  async importChats(): Promise<number | null> {
    if (!inTauri) return Promise.reject(new Error("Import works in the desktop app."));
    const { open } = await import("@tauri-apps/plugin-dialog");
    const path = await open({ multiple: false, filters: [{ name: "Snugbolt backup", extensions: ["json"] }] });
    return typeof path === "string" ? invoke<number>("import_chats", { path }) : null;
  },

  async pickFolder(): Promise<string | null> {
    if (inWeb) return null;
    if (!inTauri) return mock.pickFolder();
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ directory: true, multiple: false });
    return typeof r === "string" ? r : null;
  },
  async pickGguf(): Promise<string | null> {
    // Browser preview only (never in the desktop app): the browser tests choose the file through this hook.
    if (!inTauri) return (window as unknown as { __pickGguf?: string }).__pickGguf ?? null;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ multiple: false, filters: [{ name: "GGUF model", extensions: ["gguf"] }] });
    return typeof r === "string" ? r : null;
  },
};

/** Browser preview only: a fake reading; the browser tests set `window.__gpuTemp` to see the warning. */
function mockThermal(): ThermalStatus {
  const t = (window as unknown as { __gpuTemp?: number }).__gpuTemp ?? 62;
  return { gpu_c: t, cpu_c: 58, hot: t > 80 ? "gpu" : null, delay_ms: t > 80 ? 60 : 0, gpu_limit: 80, cpu_limit: 90, guard: true };
}

/** Mirror of snugbolt_core::fit::estimate_fit for browser preview only. Parity is unit-tested. */
export function estimateFitMirror(model: number, vram: number, ram: number): Fit {
  const MB = 1024 * 1024;
  const need = model + 700 * MB;
  const usable = Math.floor(vram / 10) * 9;
  if (vram > 0 && need <= Math.floor((usable * 9) / 10)) return "gpu";
  if (vram > 0 && need <= usable) return "tight";
  if (need <= Math.floor(ram / 10) * 7) return "partial";
  return "too_big";
}
