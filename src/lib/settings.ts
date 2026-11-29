import { useSyncExternalStore } from "react";
import type { Lang } from "../i18n";

export type Theme = "system" | "light" | "dark";

export interface Settings {
  lang: Lang;
  theme: Theme;
  accent: string;
  textSize: string;
  density: string;
  reduceMotion: boolean;
  highContrast: boolean;
  webSearch: boolean;
  searchEngine: string;
  searchResults: number;
  enterSends: boolean;
  showTps: boolean;
  autoTitle: boolean;
  cloudWarn: boolean;
  cloudWarned: boolean;
  activeCloud: string;
  temperature: number;
  context: number;
  idleUnload: number;
  startup: boolean;
  tray: boolean;
  flash: boolean;
  threads: number;
  sidebarOpen: boolean;
  rightPanel: boolean;
  autoload: boolean;
  lastModel: string;
  hfToken: string;
  posture: string;
  cmdTimeout: number;
  maxSteps: number;
  projectInstructions: boolean;
  interpreter: boolean;
  thinking: string;
  customInstructions: string;
  welcomeDone: boolean;
  updateCheck: boolean;
  lastUpdateCheck: number;
  personas: string;
  activePersona: string;
  memoryOn: boolean;
  memory: string;
  [k: string]: string | number | boolean;
}

export const DEFAULTS: Settings = {
  lang: "en",
  theme: "system",
  accent: "blue",
  textSize: "normal",
  density: "comfortable",
  reduceMotion: false,
  highContrast: false,
  webSearch: true,
  searchEngine: "exa",
  searchResults: 5,
  enterSends: true,
  showTps: true,
  autoTitle: true,
  cloudWarn: true,
  cloudWarned: false,
  activeCloud: "",
  temperature: 0.7,
  context: 8192,
  idleUnload: 10,
  startup: false,
  tray: false,
  flash: true,
  threads: 0,
  sidebarOpen: true,
  rightPanel: true,
  autoload: true,
  lastModel: "",
  hfToken: "",
  posture: "ask",
  cmdTimeout: 120,
  maxSteps: 20,
  projectInstructions: true,
  interpreter: true,
  thinking: "auto",
  customInstructions: "",
  welcomeDone: false,
  updateCheck: false,
  lastUpdateCheck: 0,
  personas: "",
  activePersona: "",
  memoryOn: false,
  memory: "[]",
};

const KEY = "snugbolt.settings.v1";
let state: Settings = load();
const listeners = new Set<() => void>();

function load(): Settings {
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(KEY) : null;
    return { ...DEFAULTS, ...(raw ? JSON.parse(raw) : {}) };
  } catch {
    return { ...DEFAULTS };
  }
}

export function getSettings(): Settings {
  return state;
}

export function setSetting<K extends keyof Settings>(key: K, value: Settings[K]) {
  state = { ...state, [key]: value };
  try {
    localStorage.setItem(KEY, JSON.stringify(state));
  } catch {
    /* storage may be unavailable; settings still apply for this session */
  }
  listeners.forEach((l) => l());
}

export function useSettings(): Settings {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => state,
  );
}
