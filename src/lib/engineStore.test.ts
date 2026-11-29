import { describe, expect, it } from "vitest";
import { deleteModel, downloadModel, getEngineState, installEngine, isInstalling, refresh, uninstallEngine } from "./engineStore";

// Runs against the mock backend (the same one the browser preview uses).
describe("engine store", () => {
  it("an install shows progress to everyone, then the engine is installed everywhere at once", async () => {
    await uninstallEngine();
    expect(getEngineState().engine.installed).toBe(false);
    const seen: string[] = [];
    const first = installEngine("auto", (e) => seen.push(e.stage));
    expect(isInstalling(getEngineState())).toBe(true);
    const joined = installEngine("auto"); // a second start joins the running install instead of starting another
    expect(await first).toBe(true);
    expect(await joined).toBe(true);
    expect(seen[0]).toBe("check");
    expect(seen).toContain("engine");
    expect(getEngineState().install).toBeNull();
    expect(getEngineState().engine.installed).toBe(true);
  });

  it("a finished download shows up in the model list without a restart, and delete removes it", async () => {
    await refresh();
    const before = getEngineState().models.length;
    await downloadModel("Qwen/Qwen3-4B-GGUF", "new-model-Q4_K_M.gguf");
    expect(getEngineState().models.length).toBe(before + 1);
    expect(Object.keys(getEngineState().downloads)).toHaveLength(0);
    const m = getEngineState().models.find((x) => x.id === "new-model-Q4_K_M.gguf")!;
    expect(await deleteModel(m)).toBe(true);
    expect(getEngineState().models.length).toBe(before);
  });
});
