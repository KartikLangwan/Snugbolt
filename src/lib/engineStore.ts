// One shared place for "is the engine installed, which models are on this PC, what is installing or
// downloading right now". Every screen reads from here, so progress survives switching screens and
// every screen sees the result the moment an install, download, import or delete finishes.
import { useSyncExternalStore } from "react";
import { backend } from "./backend";
import { toast, cleanError } from "./toast";
import { confirmDialog } from "./confirm";
import { translate, type Key } from "../i18n";
import { getSettings } from "./settings";
const tr = (k: Key) => translate(getSettings().lang, k);
import { Rate } from "./progress";
import type { DownloadEvent, EngineStatus, InstallEvent, LocalModel } from "./types";

export const EMPTY_ENGINE: EngineStatus = { installed: false, version: null, running: false, model: null, loading: false, load_ms: 0 };

export interface EngineState {
  engine: EngineStatus;
  models: LocalModel[];
  /** False until the first lookup finished (so screens do not flash "not installed"). */
  ready: boolean;
  /** Set while an engine install runs (here, or in an earlier page load). */
  install: InstallEvent | null;
  installError: string;
  /** Model downloads, by id (`repo/file`). Finished ones are removed; failed ones stay until dismissed. */
  downloads: Record<string, DownloadEvent>;
}

let state: EngineState = { engine: EMPTY_ENGINE, models: [], ready: false, install: null, installError: "", downloads: {} };
const listeners = new Set<() => void>();
const without = <T,>(o: Record<string, T>, k: string) => Object.fromEntries(Object.entries(o).filter(([x]) => x !== k)) as Record<string, T>;
const set = (patch: Partial<EngineState>) => { state = { ...state, ...patch }; listeners.forEach((l) => l()); };

export const getEngineState = () => state;
export function useEngineStore(): EngineState {
  return useSyncExternalStore((cb) => { listeners.add(cb); return () => listeners.delete(cb); }, () => state);
}
/** True while an install is running, even if it was started before the page was reloaded. */
export const isInstalling = (s: EngineState) => s.install !== null || !!s.engine.installing;

let refreshing: Promise<void> | null = null;
let again = false;
/** Re-read the engine status and the model list. Calls made while one is running are merged into one more run. */
export function refresh(): Promise<void> {
  if (refreshing) { again = true; return refreshing; }
  refreshing = (async () => {
    do {
      again = false;
      try {
        const [engine, models] = await Promise.all([backend.engineStatus(), backend.listModels()]);
        set({ engine, models, ready: true });
      } catch { set({ ready: true }); }
    } while (again);
    // An install started before the page was reloaded is still running in Rust: keep watching it.
    if (state.engine.installing && !state.install) setTimeout(() => void refresh(), 2000);
  })().finally(() => { refreshing = null; });
  return refreshing;
}

/** Download + unpack the engine. Resolves true when it is installed afterwards. */
const installRate = new Rate();
const dlRates = new Map<string, Rate>();
let running: Promise<boolean> | null = null;
export function installEngine(choice = "auto", onEvent?: (e: InstallEvent) => void): Promise<boolean> {
  if (running) return running; // one install at a time: a second start joins the running one
  if (isInstalling(state)) return waitForInstall(); // one that began before the page was reloaded
  running = doInstall(choice, onEvent).finally(() => { running = null; });
  return running;
}

async function doInstall(choice: string, onEvent?: (e: InstallEvent) => void): Promise<boolean> {
  installRate.reset();
  set({ install: { stage: "check", done: 0, total: 0 }, installError: "" });
  onEvent?.(state.install!);
  let ok = false;
  try {
    await backend.engineInstall(choice, (e) => {
      const ev = { ...e, rate: e.stage === "engine" || e.stage === "runtime" ? installRate.push(e.done) : 0 };
      set({ install: ev }); onEvent?.(ev);
    });
    ok = true;
  } catch (e) {
    const msg = cleanError(e);
    if (!msg.includes("cancelled")) set({ installError: msg });
  }
  set({ install: null });
  await refresh();
  return ok && state.engine.installed;
}

function waitForInstall(): Promise<boolean> {
  return new Promise((resolve) => {
    const check = () => { if (!isInstalling(state)) { listeners.delete(check); resolve(state.engine.installed); } };
    listeners.add(check);
  });
}

export const cancelInstall = () => backend.cancelInstall().catch(() => {});
export const dismissInstallError = () => set({ installError: "" });

export async function uninstallEngine(): Promise<void> {
  try { await backend.engineUninstall(); } catch (e) { toast.error(cleanError(e)); }
  await refresh();
}

/** Download a model file. Progress is visible everywhere through `downloads`. Rejects on failure. */
export async function downloadModel(repo: string, file: string, saveAs?: string, onEvent?: (e: DownloadEvent) => void): Promise<string> {
  const id = `${repo}/${saveAs ?? file}`;
  try {
    const rate = dlRates.get(id) ?? new Rate();
    dlRates.set(id, rate); rate.reset();
    const path = await backend.downloadModel(repo, file, (e0) => {
      const e = e0.state === "running" ? { ...e0, rate: rate.push(e0.done) } : e0;
      if (e.state === "running") set({ downloads: { ...state.downloads, [id]: e } });
      onEvent?.(e);
    }, saveAs);
    set({ downloads: without(state.downloads, id) });
    await refresh();
    return path;
  } catch (e) {
    const msg = cleanError(e);
    if (msg.includes("cancelled")) set({ downloads: without(state.downloads, id) });
    else set({ downloads: { ...state.downloads, [id]: { id, done: 0, total: 0, state: "error", error: msg } } });
    await refresh();
    throw e;
  }
}
export const cancelDownload = (id: string) => backend.cancelDownload(id).catch(() => {});
export function dismissDownload(id: string) { set({ downloads: without(state.downloads, id) }); }

/** Add a .gguf the user already has (it stays where it is). Returns the model's path, or null if nothing was chosen. */
export async function importModel(): Promise<string | null> {
  try {
    const f = await backend.pickGguf();
    if (!f) return null;
    const sees = await backend.importModel(f);
    await refresh();
    // A model that sees pictures needs its image file (mmproj). If none was found next to it, offer to choose one now.
    if (!sees && (await confirmDialog(tr("models.mmproj.ask"), tr("models.mmproj.choose"), false))) await addImageFile(f);
    return f;
  } catch (e) { toast.error(cleanError(e)); await refresh(); return null; }
}

/** Choose the image file (mmproj) of an imported model. Returns true when the model can see pictures afterwards. */
export async function addImageFile(modelPath: string): Promise<boolean> {
  try {
    const mm = await backend.pickMmproj();
    if (!mm) return false;
    const sees = await backend.setModelMmproj(modelPath, mm);
    await refresh();
    if (sees) toast.ok(tr("models.mmproj.ok"));
    return sees;
  } catch (e) { toast.error(cleanError(e)); return false; }
}

/** Delete a downloaded model (and its picture add-on) or, for an imported one, just drop it from the list. */
export async function deleteModel(m: LocalModel): Promise<boolean> {
  try {
    if (state.engine.running && state.engine.model === m.id) await backend.unloadModel(); // a loaded file is locked on Windows
    await backend.deleteModel(m.path);
    await refresh();
    return true;
  } catch (e) { toast.error(cleanError(e)); await refresh(); return false; }
}
