import { describe, expect, it } from "vitest";
import { effective, prefFor, setPref } from "./modelPrefs";
import { setSetting } from "./settings";

describe("per-model settings", () => {
  it("override the general settings for that model only", () => {
    setSetting("context", 8192); setSetting("temperature", 0.7); setSetting("modelPrefs", "{}");
    setPref("a.gguf", { ctx: 16384, temp: 0.2 });
    expect(effective("a.gguf")).toEqual({ ctx: 16384, temp: 0.2 });
    expect(effective("b.gguf")).toEqual({ ctx: 8192, temp: 0.7 });
    setPref("a.gguf", { ctx: undefined, temp: undefined });
    expect(prefFor("a.gguf")).toEqual({});
  });
  it("survive broken stored data", () => {
    setSetting("modelPrefs", "not json");
    expect(effective("a.gguf").ctx).toBe(8192);
  });
});
