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

import { responseModeOf, samplingFor, styleOf, STYLES } from "./modelPrefs";

describe("answer styles and capabilities", () => {
  it("recognises the ready-made styles and nothing else", () => {
    expect(styleOf({ ...STYLES.precise })).toBe("precise");
    expect(styleOf({ ...STYLES.creative })).toBe("creative");
    expect(styleOf({ temp: 0.3 })).toBeNull();
    expect(styleOf({})).toBeNull();
  });
  it("derives fast / balanced / deep from what the model can do", () => {
    expect(responseModeOf(true, false, "off", "auto")).toBe("fast");
    expect(responseModeOf(true, false, "on", "auto")).toBe("deep");
    expect(responseModeOf(true, false, "auto", "auto")).toBe("balanced");
    expect(responseModeOf(false, true, "auto", "low")).toBe("fast");
    expect(responseModeOf(false, true, "auto", "high")).toBe("deep");
    expect(responseModeOf(false, true, "auto", "medium")).toBe("custom");
    expect(responseModeOf(true, false, "auto", "low")).toBe("balanced"); // effort means nothing without the setting
  });
  it("sends only what was set", () => {
    expect(samplingFor("nobody.gguf")).toEqual({});
  });
});
