// Shared UI types. The event protocol mirrors snugbolt-runtime (Rust).

export type Mode = "chat" | "code";
export type Posture = "plan" | "ask" | "accept_edits" | "full";

export interface Hardware {
  cpu_name: string;
  cpu_threads: number;
  ram_mb: number;
  gpu_name: string | null;
  vram_mb: number;
}

export interface EngineStatus {
  installed: boolean;
  version: string | null;
  backend: string | null;
  running: boolean;
  model: string | null;
  loading: boolean;
}

export interface LocalModel {
  id: string; // file name
  path: string;
  size_bytes: number;
}

export interface HfModel { id: string; downloads: number; likes: number; updated: string }
export interface HfFile { name: string; size_bytes: number }

export interface DownloadProgress { id: string; file: string; done: number; total: number; state: "running" | "done" | "error" | "cancelled"; error?: string }

export interface WorkspaceEntry { name: string; path: string; is_dir: boolean }

export interface ToolCard {
  id: string;
  name: string;
  args: Record<string, string>;
  /** pending_approval | running | done | rejected | error */
  status: "pending_approval" | "running" | "done" | "rejected" | "error";
  summary?: string;
  output?: string;
  diff?: DiffLine[];
}

export interface DiffLine { kind: "add" | "del" | "ctx"; text: string }

export type StreamEvent =
  | { type: "token"; text: string }
  | { type: "tool"; card: ToolCard }
  | { type: "done"; tokens: number; tps: number; ms: number }
  | { type: "error"; message: string };
