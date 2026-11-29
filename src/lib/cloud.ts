// Cloud providers: always secondary to local models, only with the user's own key (kept in the OS keychain).
export interface CloudProvider { id: string; name: string; base_url: string; models: string[] }
/** `lan`: the server is on this PC or the user's own network (Ollama, LM Studio...): no key needed, shown as local. */
export interface ProviderInfo { provider: CloudProvider; has_key: boolean; needs_key?: boolean; lan?: boolean }

/** Servers on your own network (shown first in Settings > Connections). */
export const LAN_PRESETS: { id: string; name: string; base_url: string; models: string[] }[] = [
  { id: "ollama", name: "Ollama", base_url: "http://127.0.0.1:11434/v1", models: [] },
  { id: "lmstudio", name: "LM Studio", base_url: "http://127.0.0.1:1234/v1", models: [] },
  { id: "otherpc", name: "Other PC (llama-server)", base_url: "http://192.168.1.10:8080/v1", models: [] },
];

export const CLOUD_PRESETS: { id: string; name: string; base_url: string; models: string[] }[] = [
  { id: "openai", name: "OpenAI", base_url: "https://api.openai.com/v1", models: [] },
  { id: "anthropic", name: "Anthropic", base_url: "https://api.anthropic.com/v1", models: [] },
  { id: "openrouter", name: "OpenRouter", base_url: "https://openrouter.ai/api/v1", models: [] },
  { id: "groq", name: "Groq", base_url: "https://api.groq.com/openai/v1", models: [] },
  { id: "deepseek", name: "DeepSeek", base_url: "https://api.deepseek.com/v1", models: [] },
  { id: "gemini", name: "Google Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", models: [] },
];

export interface ActiveCloud { provider: string; model: string }

/** The chosen cloud model is stored as "providerId|modelId"; empty means the local engine. */
export function parseActive(v: unknown): ActiveCloud | null {
  if (typeof v !== "string") return null;
  const i = v.indexOf("|");
  if (i <= 0 || i === v.length - 1) return null;
  return { provider: v.slice(0, i), model: v.slice(i + 1) };
}
export const encodeActive = (provider: string, model: string) => `${provider}|${model}`;

export function cleanProviderId(s: string): string {
  return s.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 30);
}

/** The active cloud model, only if its provider still exists and has a key. Otherwise the app stays local. */
export function resolveActive(active: ActiveCloud | null, providers: ProviderInfo[]): { info: ProviderInfo; model: string } | null {
  if (!active) return null;
  const info = providers.find((p) => p.provider.id === active.provider);
  return info && (info.has_key || info.needs_key === false) && active.model ? { info, model: active.model } : null;
}
