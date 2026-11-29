// One-click setup: install the engine (if needed), download the model (and its image add-on), then start it.
import type { DownloadEvent, InstallEvent, RecPick } from "./types";

export type SetupStage = "engine" | "model" | "vision" | "load" | "done";
export interface SetupProgress { stage: SetupStage; done: number; total: number; rate?: number }

export interface SetupApi {
  /** Asks the app (not the screen that started the setup) whether the engine is installed right now. */
  engineInstalled?: () => Promise<boolean>;
  engineInstall: (on: (e: InstallEvent) => void) => Promise<unknown>;
  downloadModel: (repo: string, file: string, on: (e: DownloadEvent) => void, saveAs?: string) => Promise<string>;
  /** Refresh lists and start the model with this file name. */
  loadModel: (fileName: string) => Promise<void>;
  /** True once the user pressed Cancel: setup stops before the next step. */
  cancelled?: () => boolean;
}

/** Download ids as the Rust side names them (`repo/saved file name`), so Cancel can find every one. */
export const downloadIds = (pick: RecPick) => [`${pick.repo}/${savedName(pick)}`, ...(pick.mmproj ? [`${pick.repo}/${mmprojName(savedName(pick))}`] : [])];

export const stem = (file: string) => file.replace(/\.gguf$/i, "");
export const mmprojName = (file: string) => `${stem(file)}.mmproj.gguf`;

/** The name the model is saved under. An uncensored build whose file is named like the original model gets
 *  a prefix, so the two never overwrite each other and it is clear which one is which. */
export const savedName = (pick: Pick<RecPick, "file" | "role">) =>
  pick.role === "uncensored" && !/abliterat|uncensor|heretic/i.test(pick.file) ? `abliterated-${pick.file}` : pick.file;

export async function runSetup(pick: RecPick, engineInstalled: boolean, api: SetupApi, onProgress: (p: SetupProgress) => void): Promise<void> {
  const check = () => { if (api.cancelled?.()) throw new Error("cancelled"); };
  // The flag the screen was given can be old (an install may have finished in the meantime): ask again.
  if (!engineInstalled && api.engineInstalled) engineInstalled = await api.engineInstalled();
  if (!engineInstalled) {
    onProgress({ stage: "engine", done: 0, total: 0 });
    await api.engineInstall((e) => onProgress({ stage: "engine", done: e.done, total: e.total, rate: e.rate }));
  }
  check();
  onProgress({ stage: "model", done: 0, total: pick.size_bytes });
  const name = savedName(pick);
  await api.downloadModel(pick.repo, pick.file, (e) => onProgress({ stage: "model", done: e.done, total: e.total || pick.size_bytes, rate: e.rate }), name === pick.file ? undefined : name);
  check();
  if (pick.mmproj) {
    onProgress({ stage: "vision", done: 0, total: pick.mmproj.size });
    await api.downloadModel(pick.repo, pick.mmproj.name, (e) => onProgress({ stage: "vision", done: e.done, total: e.total || pick.mmproj!.size, rate: e.rate }), mmprojName(name));
    check();
  }
  onProgress({ stage: "load", done: 0, total: 0 });
  await api.loadModel(name);
  onProgress({ stage: "done", done: 1, total: 1 });
}

export const fmtSize = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`);
