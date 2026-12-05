// Per-model choices (context length, temperature) that override the general settings for that model only.
import { getSettings, setSetting } from "./settings";

export interface ModelPref {
  ctx?: number; temp?: number;
  /** Sampling choices (local models): empty = the engine's own default. */
  topP?: number; topK?: number; minP?: number; repeat?: number; maxTokens?: number;
  /** What this model does when the chat's own choice is Auto. */
  think?: "on" | "off"; effort?: "low" | "medium" | "high";
  /** A short note added to this model's start-up prompt only. */
  note?: string;
}

/** Ready-made answer styles for one model. */
export const STYLES = {
  precise: { temp: 0.2, topP: 0.8, topK: 20, minP: undefined, repeat: undefined },
  balanced: { temp: 0.7, topP: 0.9, topK: 40, minP: undefined, repeat: undefined },
  creative: { temp: 1.0, topP: 0.95, topK: 80, minP: 0.05, repeat: 1.05 },
} as const;
export type StyleId = keyof typeof STYLES;

/** Which ready-made style these choices match (null = custom or none). */
export function styleOf(p: ModelPref): StyleId | null {
  for (const id of Object.keys(STYLES) as StyleId[]) {
    const x = STYLES[id];
    if (p.temp === x.temp && p.topP === x.topP && p.topK === x.topK && p.minP === x.minP && p.repeat === x.repeat) return id;
  }
  return null;
}

/** What goes to the engine for this model besides the temperature (only what was set). */
export function samplingFor(id: string | null | undefined): { topP?: number; topK?: number; minP?: number; repeatPenalty?: number; maxTokens?: number; modelNote?: string } {
  const p = prefFor(id);
  const out: { topP?: number; topK?: number; minP?: number; repeatPenalty?: number; maxTokens?: number; modelNote?: string } = {};
  if (p.topP !== undefined) out.topP = p.topP;
  if (p.topK !== undefined) out.topK = p.topK;
  if (p.minP !== undefined) out.minP = p.minP;
  if (p.repeat !== undefined) out.repeatPenalty = p.repeat;
  if (p.maxTokens !== undefined) out.maxTokens = p.maxTokens;
  if (p.note?.trim()) out.modelNote = p.note.trim().slice(0, 400);
  return out;
}

/** The chat's Thinking choice, or (when it is Auto) this model's own default. */
export function thinkFor(id: string | null | undefined, chat: string): "auto" | "on" | "off" {
  if (chat === "on" || chat === "off") return chat;
  return prefFor(id).think ?? "auto";
}
/** The chat's Effort choice, or (when it is Auto) this model's own default. */
export function effortFor(id: string | null | undefined, chat: string): "auto" | "low" | "medium" | "high" {
  if (chat === "low" || chat === "medium" || chat === "high") return chat;
  return prefFor(id).effort ?? "auto";
}

/** The answer style a chat is in, from its Thinking / Effort choices: fast, balanced, deep (or custom). */
export function responseModeOf(canThink: boolean, hasEffort: boolean, thinking: string, effort: string): "fast" | "balanced" | "deep" | "custom" {
  const t = canThink && !hasEffort ? thinking : "auto";
  const e = hasEffort ? effort : "auto";
  if (t === "off" && e === "auto" && canThink) return "fast";
  if (t === "auto" && e === "low") return "fast";
  if (t === "on" && e === "auto" && canThink) return "deep";
  if (t === "auto" && e === "high") return "deep";
  if (t === "auto" && e === "auto") return "balanced";
  return "custom";
}

export function parsePrefs(raw: string): Record<string, ModelPref> {
  try {
    const v = JSON.parse(raw || "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}

export const prefFor = (id: string | null | undefined): ModelPref => (id ? parsePrefs(String(getSettings().modelPrefs || "{}"))[id] ?? {} : {});

export function setPref(id: string, patch: ModelPref) {
  const all = parsePrefs(String(getSettings().modelPrefs || "{}"));
  const next: ModelPref = { ...all[id], ...patch };
  for (const k of Object.keys(next) as (keyof ModelPref)[]) if (next[k] === undefined || Number.isNaN(next[k])) delete next[k];
  if (Object.keys(next).length) all[id] = next; else delete all[id];
  setSetting("modelPrefs", JSON.stringify(all));
}

/** The context length and temperature that apply to this model. */
export function effective(id: string | null | undefined, s = getSettings()): { ctx: number; temp: number } {
  const p = prefFor(id);
  return { ctx: p.ctx || Number(s.context) || 8192, temp: p.temp ?? (Number(s.temperature) || 0.7) };
}
