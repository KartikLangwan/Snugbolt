// Per-model choices (context length, temperature) that override the general settings for that model only.
import { getSettings, setSetting } from "./settings";

export interface ModelPref { ctx?: number; temp?: number }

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
