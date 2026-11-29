// One-click setup: install the engine (if needed), download the model (and its image add-on), then start it.
import type { DownloadEvent, InstallEvent, RecPick } from "./types";

export type SetupStage = "engine" | "model" | "vision" | "load" | "done";
export interface SetupProgress { stage: SetupStage; done: number; total: number }

export interface SetupApi {
  engineInstall: (on: (e: InstallEvent) => void) => Promise<unknown>;
  downloadModel: (repo: string, file: string, on: (e: DownloadEvent) => void, saveAs?: string) => Promise<string>;
  /** Refresh lists and start the model with this file name. */
  loadModel: (fileName: string) => Promise<void>;
}

export const stem = (file: string) => file.replace(/\.gguf$/i, "");
export const mmprojName = (file: string) => `${stem(file)}.mmproj.gguf`;

export async function runSetup(pick: RecPick, engineInstalled: boolean, api: SetupApi, onProgress: (p: SetupProgress) => void): Promise<void> {
  if (!engineInstalled) {
    onProgress({ stage: "engine", done: 0, total: 0 });
    await api.engineInstall((e) => onProgress({ stage: "engine", done: e.done, total: e.total }));
  }
  onProgress({ stage: "model", done: 0, total: pick.size_bytes });
  await api.downloadModel(pick.repo, pick.file, (e) => onProgress({ stage: "model", done: e.done, total: e.total || pick.size_bytes }));
  if (pick.mmproj) {
    onProgress({ stage: "vision", done: 0, total: pick.mmproj.size });
    await api.downloadModel(pick.repo, pick.mmproj.name, (e) => onProgress({ stage: "vision", done: e.done, total: e.total || pick.mmproj!.size }), mmprojName(pick.file));
  }
  onProgress({ stage: "load", done: 0, total: 0 });
  await api.loadModel(pick.file);
  onProgress({ stage: "done", done: 1, total: 1 });
}

export const fmtSize = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`);
