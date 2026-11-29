import { en, type Key } from "./en";
import { hi } from "./hi";

export type Lang = "en" | "hi";
export const LANGUAGES: { id: Lang; label: string }[] = [
  { id: "en", label: "English" },
  { id: "hi", label: "हिन्दी" },
];

const tables: Record<Lang, Record<Key, string>> = { en, hi };

/** Missing key in a language falls back to English; unknown key returns the key itself. */
export function translate(lang: Lang, key: Key, vars?: Record<string, string | number>): string {
  let s = tables[lang]?.[key] ?? en[key] ?? key;
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

export type { Key };
export const tables_for_tests = tables;
