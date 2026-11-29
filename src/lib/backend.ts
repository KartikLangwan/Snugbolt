// One API for the UI. Inside Tauri it calls Rust commands; in a plain browser (dev preview and
// screenshots) it falls back to a mock so the whole UI can be developed and tested anywhere.
import { Channel, invoke } from "@tauri-apps/api/core";
import { mock } from "./mock";
import type { Attachment } from "./attachments";
import type { CloudProvider, ProviderInfo } from "./cloud";
import type { McpConfig, McpServerInfo } from "./mcp";
import type {
  Bench, ChatSendArgs, DiffLine, DownloadEvent, EngineStatus, Entry, GitStatus, Hardware, HfFile, HfModel, InstallEvent, LocalModel, RecommendResult, SearchHit, StreamEvent, TermEvent,
} from "./types";

export interface Chat { id: number; title: string; mode: string; updated_at: number; pinned?: boolean }
export interface Message { id: number; chat_id: number; role: string; content: string; origin: string; created_at: number }
export interface AppInfo { name: string; version: string; portable: boolean; tagline: string; data_dir: string; runtime: "tauri" | "browser" }
export type Fit = "gpu" | "tight" | "partial" | "too_big";
export interface LoadOpts { ctx: number; idleMinutes: number; threads: number; flashAttn: boolean }

export interface NetEvent { at: number; purpose: string; host: string }
export interface UpdateInfo { current: string; latest: string; newer: boolean; url: string }

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function chan<T>(cb?: (e: T) => void): Channel<T> {
  const c = new Channel<T>();
  c.onmessage = (e) => cb?.(e);
  return c;
}

export const backend = {
  async appInfo(): Promise<AppInfo> {
    if (!inTauri) return mock.appInfo();
    return { ...(await invoke<Omit<AppInfo, "runtime">>("app_info")), runtime: "tauri" };
  },
  listChats: (): Promise<Chat[]> => (inTauri ? invoke("list_chats") : mock.listChats()),
  createChat: (title: string, mode: string): Promise<Chat> => (inTauri ? invoke("create_chat", { title, mode }) : mock.createChat(title, mode)),
  renameChat: (id: number, title: string): Promise<void> => (inTauri ? invoke("rename_chat", { id, title }) : mock.renameChat(id, title)),
  deleteChat: (id: number): Promise<void> => (inTauri ? invoke("delete_chat", { id }) : mock.deleteChat(id)),
  pinChat: (id: number, pinned: boolean): Promise<void> => (inTauri ? invoke("pin_chat", { id, pinned }) : mock.pinChat(id, pinned)),
  searchChats: (query: string): Promise<SearchHit[]> => (inTauri ? invoke("search_chats", { query }) : mock.searchChats(query)),
  listMessages: (chatId: number): Promise<Message[]> => (inTauri ? invoke("list_messages", { chatId }) : mock.listMessages(chatId)),
  clearAll: (): Promise<void> => (inTauri ? invoke("clear_all_data") : mock.clearAll()),
  modelFit: (modelBytes: number, vramBytes: number, ramBytes: number): Promise<Fit> =>
    inTauri ? invoke("model_fit", { modelBytes, vramBytes, ramBytes }) : Promise.resolve(estimateFitMirror(modelBytes, vramBytes, ramBytes)),

  hardware: (): Promise<Hardware> => (inTauri ? invoke("hardware_info") : mock.hardware()),
  engineStatus: (): Promise<EngineStatus> => (inTauri ? invoke("engine_status") : mock.engineStatus()),
  engineInstall: (backendName: string, on: (e: InstallEvent) => void): Promise<string> =>
    inTauri ? invoke("engine_install", { backend: backendName, onEvent: chan(on) }) : mock.engineInstall(on),
  cancelInstall: (): Promise<void> => (inTauri ? invoke("cancel_install") : Promise.resolve()),

  listModels: (): Promise<LocalModel[]> => (inTauri ? invoke("list_models") : mock.listModels()),
  importModel: (path: string): Promise<void> => (inTauri ? invoke("import_model", { path }) : mock.importModel(path)),
  deleteModel: (path: string): Promise<void> => (inTauri ? invoke("delete_model", { path }) : mock.deleteModel(path)),
  hfSearch: (query: string, token?: string): Promise<HfModel[]> => (inTauri ? invoke("hf_search", { query, token: token || null }) : mock.hfSearch(query)),
  hfFiles: (repo: string, token?: string): Promise<HfFile[]> => (inTauri ? invoke("hf_files", { repo, token: token || null }) : mock.hfFiles(repo)),
  downloadModel: (repo: string, file: string, token: string | undefined, on: (e: DownloadEvent) => void, saveAs?: string): Promise<string> =>
    inTauri ? invoke("download_model", { repo, file, saveAs: saveAs ?? null, token: token || null, onEvent: chan(on) }) : mock.downloadModel(repo, file, on, saveAs),
  recommendModels: (token?: string): Promise<RecommendResult> => (inTauri ? invoke("recommend_models", { token: token || null }) : mock.recommendModels()),
  benchmark: (): Promise<Bench> => (inTauri ? invoke("benchmark_model") : mock.benchmark()),
  cancelDownload: (id: string): Promise<void> => (inTauri ? invoke("cancel_download", { id }) : mock.cancelDownload(id)),
  loadModel: (path: string, o: LoadOpts): Promise<number> =>
    inTauri ? invoke("load_model", { path, ctx: o.ctx, idleMinutes: o.idleMinutes, threads: o.threads, flashAttn: o.flashAttn }) : mock.loadModel(path),
  unloadModel: (): Promise<void> => (inTauri ? invoke("unload_model") : mock.unloadModel()),

  listWorkspaces: (): Promise<string[]> => (inTauri ? invoke("list_workspaces") : mock.listWorkspaces()),
  addWorkspace: (path: string): Promise<string[]> => (inTauri ? invoke("add_workspace", { path }) : mock.addWorkspace(path)),
  removeWorkspace: (path: string): Promise<string[]> => (inTauri ? invoke("remove_workspace", { path }) : mock.removeWorkspace(path)),
  workspaceDir: (root: string, rel: string): Promise<Entry[]> => (inTauri ? invoke("workspace_dir", { root, rel }) : mock.workspaceDir(rel)),

  approveTool: (id: string, allow: boolean): Promise<void> => (inTauri ? invoke("approve_tool", { id, allow }) : mock.approveTool(id, allow)),
  cancelChat: (): Promise<void> => (inTauri ? invoke("cancel_chat") : mock.cancelChat()),
  chatSend(a: ChatSendArgs, on: (e: StreamEvent) => void): Promise<void> {
    if (!inTauri) return mock.chatSend(a, on);
    return invoke("chat_send", { opts: { chatId: a.chatId, mode: a.mode, text: a.text, posture: a.posture, date: a.date, temperature: a.temperature, web: a.web, searchEngine: a.searchEngine, regenerate: !!a.regenerate, editFrom: a.editFrom ?? null, maxSteps: a.maxSteps, cmdTimeoutSecs: a.cmdTimeoutSecs, projectInstructions: !!a.projectInstructions, think: a.think ?? "auto", interpreter: a.interpreter !== false, customInstructions: a.customInstructions ?? "", cloud: a.cloud ?? null }, onEvent: chan(on) });
  },

  termRun: (root: string, command: string, timeoutSecs: number, on: (e: TermEvent) => void): Promise<void> =>
    inTauri ? invoke("term_run", { root, command, timeoutSecs, onEvent: chan(on) }) : mock.termRun(root, command, on),
  termCancel: (): Promise<void> => (inTauri ? invoke("term_cancel") : mock.termCancel()),
  termCwd: (root: string): Promise<string> => (inTauri ? invoke("term_cwd", { root }) : Promise.resolve(root)),
  gitStatus: (root: string): Promise<GitStatus> => (inTauri ? invoke("git_status", { root }) : mock.gitStatus()),
  gitDiff: (root: string, path: string, untracked: boolean): Promise<DiffLine[]> => (inTauri ? invoke("git_diff", { root, path, untracked }) : mock.gitDiff(path)),
  workspaceFiles: (root: string, query: string): Promise<string[]> => (inTauri ? invoke("workspace_files", { root, query }) : mock.workspaceFiles(query)),
  undoEdit: (chatId: number, cardId: string): Promise<void> => (inTauri ? invoke("undo_edit", { chatId, cardId }) : mock.undoEdit(cardId)),

  readLog: (kind: "engine" | "app", lines = 200): Promise<string> => (inTauri ? invoke("read_log", { kind, lines }) : mock.readLog(kind)),
  logFrontend: (level: "info" | "error", message: string): Promise<void> => (inTauri ? invoke("log_frontend", { level, message }) : Promise.resolve()),
  diagnostics: (): Promise<string> => (inTauri ? invoke("diagnostics") : mock.diagnostics()),
  netLog: (): Promise<NetEvent[]> => (inTauri ? invoke("net_log") : mock.netLog()),
  clearNetLog: (): Promise<void> => (inTauri ? invoke("clear_net_log") : mock.clearNetLog()),
  checkUpdate: (): Promise<UpdateInfo | null> => (inTauri ? invoke("check_update") : mock.checkUpdate()),
  cloudList: (): Promise<ProviderInfo[]> => (inTauri ? invoke("cloud_list") : mock.cloudList()),
  cloudSave: (providers: CloudProvider[]): Promise<ProviderInfo[]> => (inTauri ? invoke("cloud_save", { providers }) : mock.cloudSave(providers)),
  cloudSetKey: (id: string, key: string): Promise<void> => (inTauri ? invoke("cloud_set_key", { id, key }) : mock.cloudSetKey(id, key)),
  cloudClearKey: (id: string): Promise<void> => (inTauri ? invoke("cloud_clear_key", { id }) : mock.cloudClearKey(id)),
  cloudFetchModels: (id: string): Promise<string[]> => (inTauri ? invoke("cloud_fetch_models", { id }) : mock.cloudFetchModels(id)),
  mcpList: (): Promise<McpServerInfo[]> => (inTauri ? invoke("mcp_list") : mock.mcpList()),
  mcpSave: (servers: McpConfig[]): Promise<McpServerInfo[]> => (inTauri ? invoke("mcp_save", { servers }) : mock.mcpSave(servers)),
  mcpImport: (text: string): Promise<McpConfig[]> => (inTauri ? invoke("mcp_import", { text }) : mock.mcpImport(text)),
  saveImage: (dataUrl: string): Promise<string> => (inTauri ? invoke("save_image", { dataUrl }) : mock.saveImage(dataUrl)),
  readImage: (name: string): Promise<string> => (inTauri ? invoke("read_image", { name }) : mock.readImage(name)),
  /** A picture dropped onto the window arrives as a path; Rust reads it so the page can shrink it. */
  readImagePath: (path: string): Promise<string> => (inTauri ? invoke("read_image_path", { path }) : Promise.reject(new Error("not available"))),
  readAttachment: (path: string): Promise<Attachment> => (inTauri ? invoke("read_attachment", { path }) : mock.readAttachment(path)),
  async pickFiles(): Promise<string[]> {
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

  async pickFolder(): Promise<string | null> {
    if (!inTauri) return mock.pickFolder();
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ directory: true, multiple: false });
    return typeof r === "string" ? r : null;
  },
  async pickGguf(): Promise<string | null> {
    if (!inTauri) return null;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ multiple: false, filters: [{ name: "GGUF model", extensions: ["gguf"] }] });
    return typeof r === "string" ? r : null;
  },
};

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
