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
  maxRetries: number;
  /** Old switch (hide to the tray). Only read when `closeAction` has never been chosen. */
  closeToTray: boolean;
  /** What the close button does: "quit" | "tray" | "minimize" ("" = not chosen yet: quit, or the tray if the old switch was on). */
  closeAction: string;
  /** The AI browser (side panel, tools for the model). Off by default. */
  aiBrowser: boolean;
  /** Temperature guard: slows the model down when the graphics card or processor gets too hot. */
  /** Store the context cache in 8 bits (about half the memory, tiny quality cost). */
  kvQuant: boolean;
  thermalGuard: boolean;
  thermalGpu: boolean;
  thermalCpu: boolean;
  gpuLimit: number;
  cpuLimit: number;
  /** The helper model (sub-agent): which installed model file, and whether it is switched on for chats. */
  helperModel: string;
  helperOn: boolean;
  browserWindow: boolean;
  /** The start-up context size was chosen for this PC once; after that it is the user's. */
  contextSet: boolean;
  projectInstructions: boolean;
  interpreter: boolean;
  /** Code mode: the project new sessions start in (one of the added folders). */
  activeProject: string;
  thinking: string;
  /** Reasoning effort for models that have the setting: auto | low | medium | high. */
  effort: string;
  customInstructions: string;
  welcomeDone: boolean;
  updateCheck: boolean;
  lastUpdateCheck: number;
  personas: string;
  activePersona: string;
  memoryOn: boolean;
  memory: string;
  /** Goals set with /goal, per chat id (JSON object). */
  goals: string;
  /** Model file that writes compaction summaries ("" = the main model). */
  compactModel: string;
  modelPrefs: string;
  toolScores: string;
  webAccess: boolean;
  webPort: number;
  webLan: boolean;
  sidebarWidth: number;
  panelWidth: number;
  skippedVersion: string;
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
  startup: true,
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
  maxSteps: 40,
  maxRetries: 5,
  closeToTray: false,
  closeAction: "",
  aiBrowser: false,
  kvQuant: false,
  thermalGuard: true,
  thermalGpu: true,
  thermalCpu: true,
  gpuLimit: 80,
  cpuLimit: 90,
  helperModel: "",
  helperOn: false,
  browserWindow: false,
  contextSet: false,
  projectInstructions: true,
  interpreter: true,
  activeProject: "",
  thinking: "auto",
  effort: "auto",
  customInstructions: "",
  welcomeDone: false,
  updateCheck: true,
  lastUpdateCheck: 0,
  personas: "",
  activePersona: "",
  memoryOn: false,
  memory: "[]",
  goals: "{}",
  compactModel: "",
  modelPrefs: "{}",
  toolScores: "{}",
  webAccess: false,
  webPort: 4321,
  webLan: false,
  sidebarWidth: 276,
  panelWidth: 340,
  skippedVersion: "",
};

const KEY = "snugbolt.settings.v1";
let state: Settings = load();
const listeners = new Set<() => void>();

/** Old defaults that were saved with the settings move to the new ones once (the user's own choices stay). */
function upgrade(st: Settings): Settings {
  const s2 = st as Settings & { limitsV2?: boolean };
  if (!s2.limitsV2) {
    if (Number(s2.maxSteps) === 20) s2.maxSteps = 40;
    if (Number(s2.maxRetries) === 3) s2.maxRetries = 5;
    s2.limitsV2 = true;
  }
  return s2;
}

function load(): Settings {
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(KEY) : null;
    return upgrade({ ...DEFAULTS, ...(raw ? JSON.parse(raw) : {}) });
  } catch {
    return { ...DEFAULTS };
  }
}

// Desktop app or browser access: settings live in the app's data folder (shared by both).
const inTauri = typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__SNUGBOLT_WEB__" in window);
let saveTimer: ReturnType<typeof setTimeout> | undefined;

/** Desktop app: settings live in `settings.json` in the data folder (so a portable copy keeps them next to
 *  the exe, and they survive a WebView reset). Page storage is only a fast cache. Call once before rendering. */
export async function initSettings(): Promise<void> {
  if (!inTauri) return;
  try {
    const { backend } = await import("./backend");
    const raw = await backend.settingsRead();
    if (raw) {
      state = upgrade({ ...DEFAULTS, ...JSON.parse(raw) });
      try { localStorage.setItem(KEY, JSON.stringify(state)); } catch { /* cache only */ }
      listeners.forEach((l) => l());
    } else {
      await backend.settingsWrite(diskJson()); // first run of this version: move them over
    }
  } catch { /* fall back to page storage */ }
}

/** Secrets never go into the settings file (an old Hugging Face token is moved to the keychain instead). */
const diskJson = () => JSON.stringify({ ...state, hfToken: "" });

let savePending = false;
function writeNow() {
  savePending = false;
  void import("./backend").then(({ backend }) => backend.settingsWrite(diskJson())).catch(() => {});
}
function persistToDisk() {
  if (!inTauri) return;
  clearTimeout(saveTimer);
  savePending = true;
  saveTimer = setTimeout(writeNow, 300);
}
// A change made just before the window is hidden (tray) or closed must not be lost to the 300 ms wait.
if (inTauri && typeof document !== "undefined") {
  const flush = () => { if (savePending) { clearTimeout(saveTimer); writeNow(); } };
  addEventListener("pagehide", flush);
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "hidden") flush(); });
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
  persistToDisk();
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

/** The close-button action that applies (the old tray switch still counts for people who never chose). */
export function closeActionOf(s: Pick<Settings, "closeAction" | "closeToTray">): "quit" | "tray" | "minimize" {
  return s.closeAction === "tray" || s.closeAction === "minimize" || s.closeAction === "quit" ? s.closeAction : s.closeToTray ? "tray" : "quit";
}
