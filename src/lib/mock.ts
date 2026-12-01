// Browser-only stand-in for the Rust backend: lets the UI be built, previewed and screenshotted
// without Tauri. Never used inside the desktop app. Behaviour is scripted, not a model.
import type {
  Bench, ChatSendArgs, DiffLine, DownloadEvent, EngineStatus, Entry, GitStatus, Hardware, HfFile, HfModel, InstallEvent, LocalModel, RecommendResult, SearchHit, SelfTestEvent, StreamEvent, TermEvent, ToolCard, BrowserState, PageInfo,
} from "./types";
import type { AppInfo, Chat, Message } from "./backend";
import type { Attachment } from "./attachments";
import type { CloudProvider, ProviderInfo } from "./cloud";
import type { McpConfig, McpServerInfo } from "./mcp";

const GB = 1024 ** 3;
const nowS = () => Math.floor(Date.now() / 1000);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

const db = { chats: [] as Chat[], messages: [] as Message[], nc: 1, nm: 1 };
// `?fresh=1` starts like a brand-new install (no engine, no models) so the welcome flow can be tried.
const fresh = typeof location !== "undefined" && new URLSearchParams(location.search).has("fresh");
let engineInstalled = !fresh;
let models: LocalModel[] = fresh ? [] : [
  { id: "Qwen3-4B-Instruct-Q4_K_M.gguf", path: "/models/Qwen3-4B-Instruct-Q4_K_M.gguf", size_bytes: 2.5 * GB, external: false },
  { id: "Llama-3.2-3B-Instruct-Q4_K_M.gguf", path: "/models/Llama-3.2-3B-Instruct-Q4_K_M.gguf", size_bytes: 2.0 * GB, external: false },
  { id: "gemma-3-4b-it-Q4_K_M.gguf", path: "/models/gemma-3-4b-it-Q4_K_M.gguf", size_bytes: 2.5 * GB, external: false, vision: true },
];
let loaded: string | null = null;
let browserUrl = "";
let mockTabs: string[] = [];
let mockActive = 0;
const images = new Map<string, string>();
let mcpServers: McpConfig[] = [];
let providers: CloudProvider[] = [];
const keys = new Set<string>();
let workspaces: string[] = ["/home/you/projects/snugbolt-demo"];
const approvals = new Map<string, (ok: boolean) => void>();
let cancelled = false;
const mockCache = { orphans: 1.4 * 1024 ** 2, partial: 820 * 1024 ** 2, undo: 300 * 1024, logs: 2.1 * 1024 ** 2 };
let termCancelled = false;

const push = (chat_id: number, role: string, content: string, origin = "local"): Message => {
  const m = { id: db.nm++, chat_id, role, content, origin, created_at: nowS() };
  db.messages.push(m);
  const c = db.chats.find((x) => x.id === chat_id);
  if (c) c.updated_at = nowS();
  return m;
};

export const mock = {
  async appInfo(): Promise<AppInfo> { return { name: "Snugbolt", version: "0.2.0", portable: false, tagline: "Fast AI that stays home.", data_dir: "(browser preview)", runtime: "browser" }; },
  async listChats(): Promise<Chat[]> { return [...db.chats].sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned) || b.updated_at - a.updated_at || b.id - a.id); },
  async createChat(title: string, mode: string, project?: string): Promise<Chat> { const c: Chat = { id: db.nc++, title, mode, updated_at: nowS(), pinned: false, project: mode === "code" ? project ?? "" : "" }; db.chats.push(c); return c; },
  async pinChat(id: number, pinned: boolean) { const c = db.chats.find((x) => x.id === id); if (c) c.pinned = pinned; },
  async searchChats(q: string): Promise<SearchHit[]> {
    const needle = q.trim().toLowerCase();
    if (needle.length < 2) return [];
    const out: SearchHit[] = [];
    for (const c of db.chats) {
      const m = db.messages.find((x) => x.chat_id === c.id && (x.role === "user" || x.role === "assistant") && x.content.toLowerCase().includes(needle));
      if (c.title.toLowerCase().includes(needle)) out.push({ chat_id: c.id, title: c.title, mode: c.mode, snippet: c.title });
      else if (m) out.push({ chat_id: c.id, title: c.title, mode: c.mode, snippet: m.content.slice(0, 70) });
    }
    return out;
  },
  async renameChat(id: number, title: string) { const c = db.chats.find((x) => x.id === id); if (c) c.title = title; },
  async deleteChat(id: number) { db.chats = db.chats.filter((c) => c.id !== id); db.messages = db.messages.filter((m) => m.chat_id !== id); },
  async listMessages(id: number): Promise<Message[]> { return db.messages.filter((m) => m.chat_id === id); },
  async clearAll() { db.chats = []; db.messages = []; },
  async hardware(): Promise<Hardware> { return { cpu_name: "Demo CPU", cpu_threads: 12, ram_mb: 16384, gpu_name: "Demo GPU 6 GB", vram_mb: 6144 }; },
  async engineStatus(): Promise<EngineStatus> { return { installed: engineInstalled, version: "b-demo (Cuda)", running: loaded !== null, model: loaded, loading: false, load_ms: 640 }; },
  async engineInstall(on: (e: InstallEvent) => void) { on({ stage: "check", done: 0, total: 0 }); await sleep(200); for (let i = 0; i <= 10; i++) { on({ stage: i < 8 ? "engine" : "runtime", done: i * 10, total: 100 }); await sleep(120); } engineInstalled = true; on({ stage: "done", done: 1, total: 1 }); return "b-demo"; },
  async browserState(): Promise<BrowserState> {
    if (!browserUrl) return { available: true, running: false, url: "", title: "", tabs: [] };
    if (!mockTabs.length) mockTabs = [browserUrl];
    mockTabs[mockActive] = browserUrl;
    return { available: true, running: true, url: browserUrl, title: "Example Domain", action: (window as unknown as { __browserAction?: BrowserState["action"] }).__browserAction ?? null, tabs: mockTabs.map((u, i) => ({ id: "t" + i, title: u.replace(/^https?:\/\//, ""), url: u, active: i === mockActive })) };
  },
  async browserTab(action: string, index?: number, url?: string): Promise<void> {
    if (!mockTabs.length) mockTabs = [browserUrl || "about:blank"];
    if (action === "new") { mockTabs.push(url ? (/^https?:\/\//.test(url) ? url : "https://" + url) : "about:blank"); mockActive = mockTabs.length - 1; }
    else if (action === "switch" && index !== undefined && index < mockTabs.length) mockActive = index;
    else if (action === "close" && index !== undefined) { if (mockTabs.length > 1) { mockTabs.splice(index, 1); mockActive = Math.min(mockActive > index ? mockActive - 1 : mockActive, mockTabs.length - 1); } else mockTabs = ["about:blank"]; }
    browserUrl = mockTabs[mockActive];
  },
  async compactChat(chatId: number): Promise<[number, string]> { const n = db.messages.filter((m) => m.chat_id === chatId).length; if (n < 4) throw new Error("This chat is still short: there is nothing to compact yet."); const text = "Goal:\n- Plan a 3-day trip to Jaipur\nLast request:\n- And what about day two?"; push(chatId, "summary", JSON.stringify({ upto: 0, text })); return [n, text]; },
  async browserInput(a: { kind: string; x?: number; y?: number }): Promise<void> { (window as unknown as { __browserInput?: unknown[] }).__browserInput = [...((window as unknown as { __browserInput?: unknown[] }).__browserInput ?? []), a]; }, // read by the browser tests
  async browserShot(): Promise<string | null> {
    if (!browserUrl) return null;
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1100" height="780"><rect width="100%" height="100%" fill="#f6f7fb"/><text x="60" y="120" font-size="48" font-family="sans-serif" fill="#222">Example Domain</text><text x="60" y="180" font-size="22" font-family="sans-serif" fill="#555">${browserUrl}</text></svg>`;
    return "data:image/svg+xml;base64," + btoa(svg);
  },
  async browserGo(url: string): Promise<PageInfo> { await sleep(150); browserUrl = /^https?:\/\//.test(url) ? url : "https://" + url; return { url: browserUrl, title: "Example Domain" }; },
  async browserClose() { browserUrl = ""; mockTabs = []; mockActive = 0; },
  async engineUninstall() { engineInstalled = false; loaded = null; },
  async listModels(): Promise<LocalModel[]> { return models; },
  async importModel(path: string) { models = [...models, { id: path.split("/").pop() || path, path, size_bytes: 1 * GB, external: true }]; },
  async deleteModel(path: string) { models = models.filter((m) => m.path !== path); if (loaded && path.endsWith(loaded)) loaded = null; },
  async hfSearch(q: string): Promise<HfModel[]> {
    await sleep(250);
    const base: HfModel[] = [
      { id: "Qwen/Qwen3-4B-GGUF", downloads: 812000, likes: 420, updated: "2026-10-02" },
      { id: "unsloth/Llama-3.2-3B-Instruct-GGUF", downloads: 640000, likes: 310, updated: "2026-09-18" },
      { id: "bartowski/gemma-3-4b-it-GGUF", downloads: 410000, likes: 188, updated: "2026-08-30" },
    ];
    return q.trim() ? base.filter((m) => m.id.toLowerCase().includes(q.toLowerCase().split(" ")[0])) || base : base;
  },
  async hfFiles(_repo: string): Promise<HfFile[]> { return [{ name: "model-Q4_K_M.gguf", size_bytes: 2.5 * GB }, { name: "model-Q5_K_M.gguf", size_bytes: 2.9 * GB }, { name: "model-Q8_0.gguf", size_bytes: 4.3 * GB }]; },
  async downloadModel(repo: string, file: string, on: (e: DownloadEvent) => void, saveAs?: string) {
    const id = `${repo}/${saveAs ?? file}`;
    for (let i = 0; i <= 10; i++) { on({ id, done: i * 250_000_000, total: 2_500_000_000, state: "running" }); await sleep(60); }
    const name = saveAs ?? file; // the real app saves under this name too
    if (name.toLowerCase().endsWith(".mmproj.gguf")) {
      const main = name.replace(/\.mmproj\.gguf$/i, ".gguf"); // the picture add-on belongs to the model with the same name
      models = models.map((m) => (m.id === main ? { ...m, vision: true } : m));
    } else if (!models.some((m) => m.id === name)) models = [...models, { id: name, path: `/models/${name}`, size_bytes: 2.5 * GB, external: false }];
    on({ id, done: 1, total: 1, state: "done" });
    return `/models/${name}`;
  },
  async cancelDownload(_id: string) {},
  async loadModel(path: string) { await sleep(500); loaded = path.split("/").pop() || path; return 640; },
  async unloadModel() { loaded = null; },
  async listWorkspaces() { return workspaces; },
  async addWorkspace(p: string) { if (!workspaces.includes(p)) workspaces = [...workspaces, p]; return workspaces; },
  async removeWorkspace(p: string) { workspaces = workspaces.filter((x) => x !== p); return workspaces; },
  async pickFolder() { return (window as unknown as { __pickFolder?: string }).__pickFolder ?? "/home/you/projects/another-project"; }, // tests set __pickFolder
  async workspaceDir(rel: string): Promise<Entry[]> {
    const tree: Record<string, Entry[]> = {
      "": [{ name: "src", path: "src", is_dir: true }, { name: "tests", path: "tests", is_dir: true }, { name: "Cargo.toml", path: "Cargo.toml", is_dir: false }, { name: "README.md", path: "README.md", is_dir: false }],
      src: [{ name: "main.rs", path: "src/main.rs", is_dir: false }, { name: "parser.rs", path: "src/parser.rs", is_dir: false }],
      tests: [{ name: "parser_test.rs", path: "tests/parser_test.rs", is_dir: false }],
    };
    return tree[rel === "." ? "" : rel] ?? [];
  },
  async recommendModels(): Promise<RecommendResult> {
    await sleep(300);
    const g = 1_000_000_000;
    const few = typeof location !== "undefined" && new URLSearchParams(location.search).has("few"); // test: a PC that fits almost nothing
    const r: RecommendResult = {
      hardware: await mock.hardware(), default_repo: "unsloth/Qwen3.5-4B-GGUF",
      standard: ["unsloth/Qwen3.5-4B-GGUF", "unsloth/Qwen3.5-9B-GGUF", "ggml-org/gpt-oss-20b-GGUF"],
      uncensored: ["mradermacher/Huihui-Qwen3.5-4B-abliterated-GGUF", null, "bartowski/huihui-ai_Huihui-gpt-oss-20b-BF16-abliterated-GGUF"],
      picks: [
        { repo: "unsloth/Qwen3.5-2B-GGUF", label: "Qwen3.5 2B", note: "Very fast, light on memory, sees pictures", role: "fast", file: "Qwen3.5-2B-Q4_K_M.gguf", size_bytes: 1.28 * g, mmproj: { name: "mmproj-F16.gguf", size: 0.67 * g }, fit: "gpu", moe: false, rank: 20, total_b: 2, active_b: 2, est_tps: null, tools: true },
        { repo: "LiquidAI/LFM2.5-8B-A1B-GGUF", label: "LFM2.5 8B-A1B (MoE)", note: "Big-model brain at tiny-model speed: thinks and uses tools", role: "fast", file: "LFM2.5-8B-A1B-Q4_K_M.gguf", size_bytes: 5.16 * g, mmproj: null, fit: "partial", moe: true, rank: 45, total_b: 8.3, active_b: 1.5, est_tps: 19, efficient: true },
        { repo: "unsloth/Qwen3.5-4B-GGUF", label: "Qwen3.5 4B", note: "Balanced everyday model: thinks, uses tools, sees pictures", role: "general", file: "Qwen3.5-4B-Q4_K_M.gguf", size_bytes: 2.74 * g, mmproj: { name: "mmproj-F16.gguf", size: 0.67 * g }, fit: "gpu", moe: false, rank: 50, total_b: 4, active_b: 4, est_tps: null, tools: true },
        { repo: "unsloth/Qwen3.5-9B-GGUF", label: "Qwen3.5 9B", note: "Strong all-rounder with reasoning and pictures", role: "quality", file: "Qwen3.5-9B-Q4_K_M.gguf", size_bytes: 5.68 * g, mmproj: { name: "mmproj-F16.gguf", size: 0.92 * g }, fit: "tight", moe: false, rank: 70, total_b: 9, active_b: 9, est_tps: null, tools: true },
        { repo: "ggml-org/gpt-oss-20b-GGUF", label: "gpt-oss 20B (MoE)", note: "OpenAI's open model: strong reasoning, only 3.6B active", role: "quality", file: "gpt-oss-20b-MXFP4.gguf", size_bytes: 12.1 * g, mmproj: null, fit: "partial", moe: true, rank: 75, total_b: 21, active_b: 3.6, est_tps: 10, tools: true },
        { repo: "mradermacher/Huihui-Qwen3.5-4B-abliterated-GGUF", label: "Qwen3.5 4B Uncensored", note: "Everyday model without refusals; sees pictures", role: "uncensored", file: "Huihui-Qwen3.5-4B-abliterated.Q4_K_M.gguf", size_bytes: 2.71 * g, mmproj: null, fit: "gpu", moe: false, rank: 48, total_b: 4, active_b: 4, est_tps: null, tools: true },
        { repo: "bartowski/huihui-ai_Huihui-gpt-oss-20b-BF16-abliterated-GGUF", label: "gpt-oss 20B Uncensored (MoE)", note: "Strong reasoning without refusals, only 3.6B active", role: "uncensored", file: "huihui-ai_Huihui-gpt-oss-20b-BF16-abliterated-Q4_K_M.gguf", size_bytes: 11.7 * g, mmproj: null, fit: "partial", moe: true, rank: 74, total_b: 21, active_b: 3.6, est_tps: 10, tools: true },
        { repo: "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", label: "Qwen3 Coder 30B-A3B (MoE)", note: "Made for programming; needs about 24 GB memory", role: "code", file: "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf", size_bytes: 18.6 * g, mmproj: null, fit: "too_big", moe: true, rank: 70, total_b: 30.5, active_b: 3.3, est_tps: null, tools: true },
      ],
    };
    if (few) { const keep = r.picks.filter((p) => p.repo === "unsloth/Qwen3.5-4B-GGUF"); return { ...r, picks: keep, standard: ["unsloth/Qwen3.5-4B-GGUF", null, null], uncensored: [null, null, null] }; }
    return r;
  },
  async selfTest(on: (e: SelfTestEvent) => void, quick = false): Promise<void> {
    if (!loaded) throw new Error("Load a model first.");
    cancelled = false;
    const cases = [["What is the weather in Delhi today?", "web_search", "web_search"], ["What is 4821 * 377?", "calculator", "calculator"], ["Hi, how are you?", "", ""], ["Read https://example.com and summarize it.", "fetch_page", "web_search"]];
    for (let i = 0; i < cases.length; i++) { if (cancelled) throw new Error("cancelled"); on({ type: "progress", done: i, total: cases.length }); await sleep(quick ? 60 : 120); }
    const results = cases.map(([prompt, exp, got]) => ({ prompt, expected: exp ? [exp] : [], got: got || null, valid: true, ok: exp === got, ms: 420, error: null }));
    on({ type: "done", report: { total: results.length, correct: results.filter((r) => r.ok).length, tool_calls: results.filter((r) => r.got).length, valid_calls: results.filter((r) => r.got).length, avg_ms: 420, results } });
  },
  async storageInfo() {
    const G = 1024 ** 3, M = 1024 ** 2;
    return [
      { id: "models", bytes: 7.6 * G, files: 3, cleanable: false }, { id: "engine", bytes: 410 * M, files: 40, cleanable: false },
      { id: "chats", bytes: 2 * M, files: 1, cleanable: false }, { id: "pictures", bytes: 6 * M, files: 9, cleanable: false },
      { id: "orphans", bytes: mockCache.orphans, files: 2, cleanable: true }, { id: "partial", bytes: mockCache.partial, files: 1, cleanable: true },
      { id: "undo", bytes: mockCache.undo, files: 12, cleanable: true }, { id: "logs", bytes: mockCache.logs, files: 3, cleanable: true },
    ];
  },
  async clearCache(which: string) {
    let freed = 0;
    for (const k of Object.keys(mockCache) as (keyof typeof mockCache)[]) if (which === "all" || which === k) { freed += mockCache[k]; mockCache[k] = 0; }
    return freed;
  },
  async benchmark(): Promise<Bench> { await sleep(600); return { gen_tps: 42.5, prompt_tps: 310.2, gen_tokens: 80 }; },
  async readLog(kind: string): Promise<string> {
    return kind === "engine" ? "llama_model_load: loaded 291 tensors\nserver is listening on http://127.0.0.1:5050\nmodel loaded in 640 ms" : "[2026-11-29 12:34:56] INFO Snugbolt 0.2.0 started (windows x86_64)";
  },
  async diagnostics(): Promise<string> { return "Snugbolt diagnostics\nVersion: 0.2.0\nSystem: windows x86_64\nEngine running: true"; },
  async netLog() { return [{ at: Math.floor(Date.now() / 1000) - 5, purpose: "Web search (Exa)", host: "mcp.exa.ai" }, { at: Math.floor(Date.now() / 1000) - 60, purpose: "Hugging Face (model lists)", host: "huggingface.co" }]; },
  async clearNetLog() {},
  async checkUpdate() { return { current: "0.2.0", latest: "v0.3.0", newer: true, url: "https://github.com/KartikLangwan/Snugbolt/releases" }; },
  async cloudList(): Promise<ProviderInfo[]> { return providers.map((provider) => { const lan = /^http:\/\/(127\.|localhost|192\.168\.|10\.)/.test(provider.base_url); return { provider, has_key: keys.has(provider.id), needs_key: !lan, lan }; }); },
  async cloudSave(list: CloudProvider[]): Promise<ProviderInfo[]> {
    for (const p of list) if (!/^https:\/\//.test(p.base_url) && !/^http:\/\/(127\.|localhost|192\.168\.|10\.)/.test(p.base_url)) throw new Error("Use https:// for servers on the internet, so your key and chats are encrypted.");
    providers = list; for (const k of [...keys]) if (!list.some((p) => p.id === k)) keys.delete(k);
    return mock.cloudList();
  },
  async cloudSetKey(id: string, key: string) { if (key.trim().length < 8) throw new Error("That does not look like an API key (too short)."); keys.add(id); },
  async cloudClearKey(id: string) { keys.delete(id); },
  async cloudFetchModels(id: string): Promise<string[]> {
    const p = providers.find((x) => x.id === id);
    if (p && /^http:\/\/(127\.|localhost|192\.168\.|10\.)/.test(p.base_url)) return ["qwen3.5:4b", "gpt-oss:20b"];
    if (!keys.has(id)) throw new Error("Add this provider's API key first."); return ["demo-large", "demo-mini"];
  },
  async mcpList(): Promise<McpServerInfo[]> { return mock.mcpState(); },
  mcpState(): McpServerInfo[] {
    return mcpServers.map((config) => ({ config, running: config.enabled && !config.command.includes("broken"), error: config.enabled && config.command.includes("broken") ? `could not run "${config.command}": program not found` : null,
      tools: config.enabled && !config.command.includes("broken") ? [{ name: "read_file", description: "Read a file" }, { name: "list_directory", description: "List a folder" }] : [] }));
  },
  async mcpSave(servers: McpConfig[]): Promise<McpServerInfo[]> { await sleep(400); mcpServers = servers; return mock.mcpState(); },
  async mcpImport(text: string): Promise<McpConfig[]> {
    let v: { mcpServers?: Record<string, { command?: string; args?: string[] }> };
    try { v = JSON.parse(text); } catch { throw new Error("That is not valid JSON."); }
    const out = Object.entries(v.mcpServers ?? {}).filter(([, s]) => s.command).map(([name, s]) => ({ name, enabled: false, kind: "stdio" as const, command: s.command!, args: s.args ?? [], env: {}, url: "", headers: {}, trusted: false }));
    if (!out.length) throw new Error("No usable servers found in that text.");
    return out;
  },
  async saveImage(dataUrl: string): Promise<string> { const n = `mock-${images.size + 1}.jpg`; images.set(n, dataUrl); return n; },
  async readImage(name: string): Promise<string> { const u = images.get(name); if (!u) throw new Error("picture not found"); return u; },
  async pickFiles(): Promise<string[]> { return ["/home/you/docs/notes.md"]; },
  async readAttachment(path: string): Promise<Attachment> {
    const name = path.split("/").pop() || "file.txt";
    const text = "# Project notes\n- Parser must ignore empty tokens\n- Prefer split_whitespace";
    return { name, text, truncated: false, chars: text.length };
  },
  async termRun(_root: string, command: string, on: (e: TermEvent) => void): Promise<void> {
    termCancelled = false;
    const out = async (t: string, kind: "out" | "err" = "out") => { if (!termCancelled) { on({ kind, text: t }); await sleep(120); } };
    const c = command.trim();
    if (c === "ls") { await out("Cargo.toml"); await out("README.md"); await out("src"); await out("tests"); }
    else if (c.startsWith("cargo test")) { await out("   Compiling snugbolt-demo v0.1.0"); await out("running 3 tests"); await out("test parser::empty_input ... ok"); await out("test parser::spaces ... ok"); await out("test parser::tabs ... ok"); await out(""); await out("test result: ok. 3 passed; 0 failed"); }
    else if (c.startsWith("sleep")) { for (let i = 0; i < 40 && !termCancelled; i++) await sleep(100); }
    else if (c.startsWith("cd")) { on({ kind: "cwd", text: "/home/you/projects/snugbolt-demo/src" }); }
    else await out(`${c.split(" ")[0]}: command not found`, "err");
    if (termCancelled) { on({ kind: "err", text: "Stopped." }); on({ kind: "exit", text: "", code: 130 }); } else on({ kind: "exit", text: "", code: c.includes("not-a-command") || !["ls", "cargo", "sleep", "cd"].includes(c.split(" ")[0]) ? 127 : 0 });
  },
  termCancel() { termCancelled = true; return Promise.resolve(); },
  async gitStatus(): Promise<GitStatus> { return { is_repo: true, branch: "main", files: [{ status: "M", path: "src/parser.rs" }, { status: "??", path: "notes.md" }] }; },
  async gitDiff(path: string): Promise<DiffLine[]> {
    if (path === "notes.md") return [{ kind: "add", text: "# Notes" }, { kind: "add", text: "- check empty input" }];
    return [{ kind: "ctx", text: "pub fn parse(input: &str) -> Vec<Token> {" }, { kind: "del", text: "    input.split(' ').map(Token::from).collect()" }, { kind: "add", text: "    input.split_whitespace().map(Token::from).collect()" }, { kind: "ctx", text: "}" }];
  },
  async workspaceFiles(q: string): Promise<string[]> { return ["src/main.rs", "src/parser.rs", "tests/parser_test.rs", "Cargo.toml", "README.md"].filter((f) => f.toLowerCase().includes(q.toLowerCase())); },
  async undoEdit(_cardId: string) {},
  approveTool(id: string, allow: boolean) { approvals.get(id)?.(allow); return Promise.resolve(); },
  cancelChat() { cancelled = true; approvals.forEach((r) => r(false)); return Promise.resolve(); },

  async chatSend(a: ChatSendArgs, on: (e: StreamEvent) => void): Promise<void> {
    cancelled = false;
    (window as unknown as { __lastSend?: ChatSendArgs }).__lastSend = a; // read by the browser tests
    const viaCloud = !!a.cloud;
    if (a.regenerate) {
      const lastUser = [...db.messages].reverse().find((m) => m.chat_id === a.chatId && m.role === "user");
      db.messages = db.messages.filter((m) => m.chat_id !== a.chatId || !lastUser || m.id <= lastUser.id);
    } else {
      if (a.editFrom !== undefined) db.messages = db.messages.filter((m) => m.chat_id !== a.chatId || m.id < a.editFrom!);
      const saved = push(a.chatId, "user", a.text);
      on({ type: "saved", id: saved.id });
    }
    if (!loaded && !viaCloud) { on({ type: "error", message: "No model is loaded. Pick a model at the bottom of the chat (or open Models to download one)." }); return; }
    const say = async (text: string) => { for (const w of text.split(/(\s+)/)) { if (cancelled) return; on({ type: "token", text: w }); await sleep(14); } };
    const tool = async (card: ToolCard, needsApproval: boolean): Promise<boolean> => {
      let ok = true;
      if (needsApproval && a.posture !== "full" && !(a.posture === "accept_edits" && card.name !== "run_command")) {
        on({ type: "tool", card: { ...card, status: "pending_approval" } });
        ok = await new Promise<boolean>((res) => approvals.set(card.id, res));
        approvals.delete(card.id);
        if (!ok) { on({ type: "tool", card: { ...card, status: "rejected", output: "Rejected by you." } }); return false; }
      }
      on({ type: "tool", card: { ...card, status: "running" } });
      await sleep(500);
      on({ type: "tool", card: { ...card, status: "done" } });
      return true;
    };

    let text = "";
    if (a.think !== "off" && /\bthink\b/i.test(a.text)) {
      for (const w of "The user wants a careful answer. Let me reason it through step by step before replying. ".split(/(\s+)/)) { if (cancelled) return; on({ type: "think", text: w }); await sleep(10); }
    }
    if (a.mode !== "code" && a.interpreter !== false && /\b(calculate|compute|sum of)\b/i.test(a.text)) {
      await tool({ id: "r1", name: "run_code", args: { code: "let t = 0; for (let i = 1; i <= 100; i++) t += i; t" }, status: "running", summary: "Run code", output: "=> 5050" }, false);
      text = "The sum of the numbers from 1 to 100 is **5050**. I checked it by running the code in the sandbox.";
    } else if (a.browser && /\bscreenshot\b/i.test(a.text)) {
      // The AI browser: open a page, take a screenshot; the picture shows on the tool card (as in the desktop app).
      browserUrl = "https://example.com/";
      await tool({ id: "b1", name: "browser_open", args: { url: browserUrl }, status: "running", summary: `Open in browser: ${browserUrl}`, output: "Page: Example Domain" }, false);
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1100" height="780"><rect width="100%" height="100%" fill="#0b0b0a"/><text x="550" y="330" font-size="96" font-weight="900" text-anchor="middle" font-family="sans-serif" fill="#f2f0ea">Example</text><text x="550" y="430" font-size="96" font-weight="900" text-anchor="middle" font-family="sans-serif" fill="#f2f0ea">Domain.</text><rect x="420" y="490" width="260" height="56" rx="28" fill="#d4ff3a"/><text x="550" y="527" font-size="22" text-anchor="middle" font-family="sans-serif" fill="#111">enter</text></svg>`;
      images.set("shot-mock.png", "data:image/svg+xml;base64," + btoa(svg));
      await tool({ id: "b2", name: "browser_screenshot", args: {}, status: "running", summary: "Screenshot of the browser page", output: "The screenshot is shown to the user in the chat.", image: "shot-mock.png" }, false);
      text = "Here is the screenshot of **example.com**: a dark page with the title *Example Domain* and an **enter** button.";
    } else if (a.text.includes("[[image:")) {
      const n = (a.text.match(/\[\[image: /g) ?? []).length;
      text = loaded?.includes("gemma") ? `I can see ${n} picture${n > 1 ? "s" : ""}. It shows a large red square on a white background.` : "";
      if (!text) { on({ type: "error", message: "This model cannot see pictures. Pick a vision model (the eye icon in Models), or remove the picture from the message." }); return; }
    } else if (a.text.includes("[[file:")) {
      const name = /\[\[file: ([^\]]+)\]\]/.exec(a.text)?.[1] ?? "your file";
      text = `I read **${name}**. It says the parser must ignore empty tokens and prefer \`split_whitespace\`.`;
    } else if (a.mode === "code") {
      await say("I'll start by looking at how the parser handles empty input.");
      on({ type: "break" });
      await tool({ id: "td1", name: "todo", args: { items: "[~] Read the parser\n[ ] Fix empty tokens\n[ ] Run the tests" }, status: "running", summary: "Update the task list", output: "Task list saved: 3 tasks, 0 done." }, false);
      await tool({ id: "c1", name: "read_file", args: { path: "src/parser.rs" }, status: "running", summary: "Read src/parser.rs", output: "pub fn parse(input: &str) -> Vec<Token> {\n    input.split(' ').map(Token::from).collect()\n}" }, false);
      await tool({ id: "c2", name: "grep", args: { pattern: "parse(" }, status: "running", summary: 'Search for "parse("', output: "src/main.rs:12: let t = parser::parse(&line);\ntests/parser_test.rs:5: parse(\"\")" }, false);
      const ok = await tool({
        id: "c3", name: "edit_file", args: { path: "src/parser.rs", old: "input.split(' ')", new: "input.split_whitespace()" }, status: "running", summary: "Edit src/parser.rs",
        diff: [{ kind: "ctx", text: "pub fn parse(input: &str) -> Vec<Token> {" }, { kind: "del", text: "    input.split(' ').map(Token::from).collect()" }, { kind: "add", text: "    input.split_whitespace().map(Token::from).collect()" }, { kind: "ctx", text: "}" }],
      }, true);
      if (ok) {
        const ran = await tool({ id: "c4", name: "run_command", args: { command: "cargo test parser" }, status: "running", summary: "Run cargo test parser", output: "running 3 tests\ntest parser::empty_input ... ok\ntest parser::spaces ... ok\ntest parser::tabs ... ok\n\ntest result: ok. 3 passed" }, true);
        await tool({ id: "td2", name: "todo", args: { items: "[x] Read the parser\n[x] Fix empty tokens\n[x] Run the tests" }, status: "running", summary: "Update the task list", output: "Task list saved: 3 tasks, 3 done." }, false);
        text = ran ? "Done. `parse` now splits on any whitespace, so empty input and repeated spaces no longer create empty tokens. All 3 parser tests pass." : "I changed the splitting logic but did not run the tests, as you asked.";
      } else text = "Understood, I left the file unchanged. Tell me how you would like the parser to behave instead.";
    } else if (a.web && /\b(latest|today|price|version|news|current)\b/i.test(a.text)) {
      await tool({ id: "s1", name: "web_search", args: { query: a.text }, status: "running", summary: `Search the web: ${a.text}`, output: "3 results" }, false);
      on({ type: "sources", items: [{ title: "Rust Programming Language", url: "https://www.rust-lang.org" }, { title: "Rust Blog", url: "https://blog.rust-lang.org" }] });
      text = "Based on the search results, here is the answer, written only from the text they returned. If the sources don't say, I'll tell you I don't know.\n\n- **Source-backed:** every fact comes from a result\n- **No guessing:** missing facts are reported as unknown";
    } else {
      text = "Hello! I'm running **locally** on your PC, so this chat never leaves it. Here is a quick example:\n\n```rust\nfn main() {\n    println!(\"Hello from Snugbolt\");\n}\n```\n\nAsk me anything, or switch to **Code** mode to work on a folder.";
    }
    await say(text);
    if (!cancelled) on({ type: "done", tokens: text.split(/\s+/).length, tps: 41.3, ms: 1800 });
    // Persist the same shape the Rust side stores, so reopening a chat works in the preview.
    push(a.chatId, "assistant", text, viaCloud ? `cloud:${providers.find((p) => p.id === a.cloud!.provider)?.name ?? "Cloud"}` : "local");
  },
};
