// The quick tool check: six short questions run once when a model is first loaded (or on request),
// so the app can say plainly whether this model is good at using tools. Results are kept per model.
import { useSyncExternalStore } from "react";
import { backend } from "./backend";
import { getSettings, setSetting } from "./settings";

export interface ToolScore { correct: number; total: number; at: number }
export type ToolGrade = "good" | "weak" | "none";

export function parseScores(raw: unknown): Record<string, ToolScore> {
  try {
    const v = JSON.parse(String(raw || "{}"));
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}

export const scoreFor = (id: string | null | undefined): ToolScore | undefined => (id ? parseScores(getSettings().toolScores)[id] : undefined);

/** 5-6 of 6 right: good. 3-4: weak (works, but may miss). Fewer: the model does not really use tools. */
export function grade(s: ToolScore): ToolGrade {
  const r = s.total ? s.correct / s.total : 0;
  return r >= 0.8 ? "good" : r >= 0.5 ? "weak" : "none";
}

let running: { id: string; done: number; total: number; promise: Promise<void> } | null = null;
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

export function useToolTest() {
  return useSyncExternalStore((cb) => { subs.add(cb); return () => subs.delete(cb); }, () => running);
}

export function runQuickTest(modelId: string): Promise<void> {
  if (running) return running.promise;
  const promise = backend.selfTest((e) => {
    if (!running) return;
    if (e.type === "progress") { running = { ...running, done: e.done, total: e.total }; emit(); }
    else {
      const all = parseScores(getSettings().toolScores);
      all[modelId] = { correct: e.report.correct, total: e.report.total, at: Date.now() };
      setSetting("toolScores", JSON.stringify(all));
    }
  }, true).catch(() => { /* cancelled or no model: no score is stored */ }).finally(() => { running = null; emit(); });
  running = { id: modelId, done: 0, total: 6, promise };
  emit();
  return promise;
}

/** Stop a running check (a message the user sends always wins) and wait until the engine is free. */
export async function stopQuickTest(): Promise<void> {
  const r = running;
  if (!r) return;
  await backend.cancelChat();
  await r.promise;
}

export const isTesting = () => running !== null;
