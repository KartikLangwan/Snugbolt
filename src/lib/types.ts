// Shared UI types. The event protocol mirrors snugbolt-core / src-tauri (Rust).

export type Mode = "chat" | "code";
export type Posture = "plan" | "ask" | "accept_edits" | "full" | "locked";

export interface Hardware { cpu_name: string; cpu_threads: number; ram_mb: number; gpu_name: string | null; vram_mb: number }
export interface EngineStatus { installed: boolean; version: string | null; running: boolean; model: string | null; loading: boolean; load_ms: number; ctx?: number; /** An install is running right now (survives the page reloading). */ installing?: boolean; /** An install was made earlier but llama-server is gone (antivirus, manual delete). */ broken?: boolean }
export interface LocalModel { id: string; path: string; size_bytes: number; external: boolean; vision?: boolean; /** The chat template has a reasoning-effort setting. */ effort?: boolean; /** The chat template has a thinking switch (or the model thinks by itself). */ thinks?: boolean; /** One of Snugbolt's own tiers (Lite, Mid, High). */ tier?: "lite" | "mid" | "high" | null; /** Chat template knows tools (from the file header). */ tools?: boolean | null }
export interface HfModel { id: string; downloads: number; likes: number; updated: string }
export interface HfFile { name: string; size_bytes: number }
export interface DownloadEvent { id: string; done: number; total: number; state: "running" | "done" | "error" | "cancelled"; error?: string | null; /** Bytes per second over the last seconds (added by the app, not by Rust). */ rate?: number }
export interface InstallEvent { stage: string; done: number; total: number; rate?: number }
export interface Entry { name: string; path: string; is_dir: boolean }
export interface Source { title: string; url: string }
export interface TermEvent { kind: "out" | "err" | "cwd" | "exit"; text: string; code?: number | null }
export interface GitFile { status: string; path: string }
export interface GitStatus { is_repo: boolean; branch: string; files: GitFile[] }

export interface DiffLine { kind: "add" | "del" | "ctx"; text: string }
export type CardStatus = "pending_approval" | "running" | "done" | "rejected" | "error" | "undone";
export interface ToolCard {
  id: string;
  name: string;
  args: Record<string, string>;
  status: CardStatus;
  summary?: string | null;
  output?: string | null;
  diff?: DiffLine[] | null;
  /** A browser screenshot for the user: a stored chat picture's file name. */
  image?: string | null;
}

export type StreamEvent =
  | { type: "token"; text: string }
  | { type: "think"; text: string }
  | { type: "saved"; id: number }
  | { type: "break" }
  | { type: "sources"; items: Source[] }
  | { type: "tool"; card: ToolCard }
  | { type: "done"; tokens: number; tps: number; ms: number; truncated?: boolean; context?: number }
  | { type: "retry"; attempt: number; max: number; reason: string }
  | { type: "notice"; text: string }
  | { type: "error"; message: string };

/** What the chat screen renders. Built from stored messages and live events. */
export type Item =
  | { kind: "user"; key: string; text: string; id?: number }
  | { kind: "ai"; key: string; text: string; live?: boolean; stats?: { tps: number; tokens: number; truncated?: boolean; context?: number }; origin?: string }
  | { kind: "think"; key: string; text: string; live?: boolean }
  | { kind: "tool"; key: string; card: ToolCard }
  | { kind: "sources"; key: string; items: Source[] }
  | { kind: "notice"; key: string; text: string }
  /** The conversation was compacted: what the main model now knows of the earlier part. */
  | { kind: "summary"; key: string; text: string; count?: number }
  | { kind: "error"; key: string; text: string };

export interface ChatSendArgs {
  chatId: number;
  mode: Mode;
  text: string;
  posture: Posture;
  date: string;
  temperature: number;
  web: boolean;
  searchEngine: string;
  regenerate?: boolean;
  editFrom?: number;
  maxSteps?: number;
  cmdTimeoutSecs?: number;
  projectInstructions?: boolean;
  think?: "auto" | "on" | "off";
  /** Reasoning effort, only for a model whose template has the setting ("auto" = its own default). */
  effort?: "auto" | "low" | "medium" | "high";
  /** Per-model sampling choices from Settings (local models only). */
  topP?: number; topK?: number; minP?: number; repeatPenalty?: number; maxTokens?: number;
  /** A short note for this model only. */
  modelNote?: string;
  interpreter?: boolean;
  /** Automatic re-prompts / retries per answer (default 3, 0 = off). */
  maxRetries?: number;
  /** A small model that writes compaction summaries ("" = the main model). */
  compactModel?: string;
  /** The AI browser is on (Settings > Connections). */
  browser?: boolean;
  /** Path of the helper model file; undefined = the helper is off. */
  helperModel?: string;
  /** Show the AI browser in its own window too. */
  browserWindow?: boolean;
  customInstructions?: string;
  /** Send this answer to a cloud provider (only when the user picked a cloud model). */
  cloud?: { provider: string; model: string };
}

export interface RecFile { name: string; size: number }
export interface RecPick {
  repo: string; label: string; note: string; role: "fast" | "general" | "quality" | "code" | "vision" | "uncensored";
  file: string; size_bytes: number; mmproj: RecFile | null; fit: "gpu" | "tight" | "partial" | "too_big";
  moe: boolean; rank: number; total_b: number; active_b: number; est_tps: number | null; /** One of Snugbolt's own tiers. */ tier?: "lite" | "mid" | "high" | null; efficient?: boolean; tools?: boolean; checked?: string | null;
}
export interface RecommendResult { picks: RecPick[]; default_repo: string | null; /** Lightest, Balanced, Best (a repo, or null when this PC cannot run one). */ standard: (string | null)[]; uncensored: (string | null)[]; hardware: Hardware }
export interface Bench { gen_tps: number; prompt_tps: number; gen_tokens: number }

export interface SearchHit { chat_id: number; title: string; mode: string; snippet: string }

export interface SelfTestResult { prompt: string; expected: string[]; got: string | null; valid: boolean; ok: boolean; ms: number; error: string | null }
export interface SelfTestReport { total: number; correct: number; tool_calls: number; valid_calls: number; avg_ms: number; results: SelfTestResult[] }
export type SelfTestEvent = { type: "progress"; done: number; total: number } | { type: "done"; report: SelfTestReport };

export interface SystemUsage { ram_free_mb: number; ram_total_mb: number; vram_free_mb: number | null }

export interface BrowserTab { id: string; title: string; url: string; active: boolean }
/** What the AI just did in the browser (page pixels for clicks and typing). */
export interface BrowserAction { kind: "open" | "click" | "type" | "scroll" | "key"; label: string; x: number | null; y: number | null; at: number }
export interface BrowserState { available: boolean; running: boolean; url: string; title: string; tabs?: BrowserTab[]; action?: BrowserAction | null }
export interface PageInfo { url: string; title: string }

export interface ThermalStatus { gpu_c: number | null; cpu_c: number | null; hot: "gpu" | "cpu" | null; delay_ms: number; gpu_limit: number; cpu_limit: number; guard: boolean }
