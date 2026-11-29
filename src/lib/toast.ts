import { useSyncExternalStore } from "react";

export interface Toast { id: number; kind: "error" | "info" | "ok"; text: string }

let list: Toast[] = [];
let n = 0;
const subs = new Set<() => void>();
const emit = () => subs.forEach((s) => s());

function push(kind: Toast["kind"], text: string, ms: number) {
  const id = ++n;
  list = [...list.slice(-3), { id, kind, text }];
  emit();
  if (ms > 0) setTimeout(() => dismiss(id), ms);
}

export const dismiss = (id: number) => { list = list.filter((t) => t.id !== id); emit(); };
export const toast = {
  error: (text: string) => push("error", cleanError(text), 9000),
  info: (text: string) => push("info", text, 4000),
  ok: (text: string) => push("ok", text, 3000),
};

/** Tauri/JS errors arrive as strings or Error objects; show the useful part only. */
export function cleanError(e: unknown): string {
  const s = e instanceof Error ? e.message : String(e);
  return s.replace(/^Error:\s*/, "").slice(0, 400);
}

export function useToasts(): Toast[] {
  return useSyncExternalStore((cb) => { subs.add(cb); return () => subs.delete(cb); }, () => list);
}
