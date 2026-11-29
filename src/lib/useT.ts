import { useCallback } from "react";
import { translate, type Key } from "../i18n";
import { useSettings } from "./settings";

export function useT() {
  const { lang } = useSettings();
  return useCallback((key: Key, vars?: Record<string, string | number>) => translate(lang, key, vars), [lang]);
}
