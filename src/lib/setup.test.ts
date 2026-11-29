import { describe, expect, it } from "vitest";
import { mmprojName, runSetup, stem, type SetupApi, type SetupProgress } from "./setup";
import type { RecPick } from "./types";

const pick = (over: Partial<RecPick> = {}): RecPick => ({ repo: "Qwen/Qwen3-4B-GGUF", label: "Qwen3 4B", note: "", role: "general", file: "Qwen3-4B-Q4_K_M.gguf", size_bytes: 2_500_000_000, mmproj: null, fit: "gpu", moe: false, rank: 50, total_b: 4, active_b: 4, est_tps: null, ...over });

function fakeApi(log: string[], fail?: string): SetupApi {
  return {
    engineInstall: async (on) => { log.push("engine"); on({ stage: "engine", done: 5, total: 10 }); if (fail === "engine") throw new Error("engine failed"); },
    downloadModel: async (_repo, file, on, saveAs) => { log.push(`dl:${file}${saveAs ? `->${saveAs}` : ""}`); on({ id: "x", done: 1, total: 2, state: "running" }); if (fail === "model") throw new Error("offline"); return "/m/" + file; },
    loadModel: async (f) => { log.push(`load:${f}`); },
  };
}

describe("one-click setup", () => {
  it("installs the engine, downloads, then loads, in that order", async () => {
    const log: string[] = []; const stages: string[] = [];
    await runSetup(pick(), false, fakeApi(log), (p: SetupProgress) => stages.push(p.stage));
    expect(log).toEqual(["engine", "dl:Qwen3-4B-Q4_K_M.gguf", "load:Qwen3-4B-Q4_K_M.gguf"]);
    expect(stages[stages.length - 1]).toBe("done");
  });
  it("skips the engine when it is already installed", async () => {
    const log: string[] = [];
    await runSetup(pick(), true, fakeApi(log), () => {});
    expect(log[0]).toBe("dl:Qwen3-4B-Q4_K_M.gguf");
  });
  it("downloads the vision add-on next to the model under a matching name", async () => {
    const log: string[] = [];
    await runSetup(pick({ file: "gemma-3-4b-it-Q4_K_M.gguf", mmproj: { name: "mmproj-model-f16.gguf", size: 851_000_000 } }), true, fakeApi(log), () => {});
    expect(log).toEqual(["dl:gemma-3-4b-it-Q4_K_M.gguf", "dl:mmproj-model-f16.gguf->gemma-3-4b-it-Q4_K_M.mmproj.gguf", "load:gemma-3-4b-it-Q4_K_M.gguf"]);
    expect(mmprojName("a.GGUF")).toBe("a.mmproj.gguf");
    expect(stem("x.gguf")).toBe("x");
  });
  it("stops at the first failure and never tries to load", async () => {
    const log: string[] = [];
    await expect(runSetup(pick(), false, fakeApi(log, "model"), () => {})).rejects.toThrow("offline");
    expect(log).not.toContain("load:Qwen3-4B-Q4_K_M.gguf");
    const log2: string[] = [];
    await expect(runSetup(pick(), false, fakeApi(log2, "engine"), () => {})).rejects.toThrow("engine failed");
    expect(log2).toEqual(["engine"]);
  });
});
