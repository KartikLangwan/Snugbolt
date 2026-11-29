import { describe, expect, it } from "vitest";
import { accentId, applyAppearance, textZoom } from "./appearance";

describe("appearance", () => {
  it("falls back to safe defaults for unknown values", () => {
    expect(accentId("hotdog")).toBe("blue");
    expect(accentId("pink")).toBe("pink");
    expect(textZoom("huge")).toBe(1);
    expect(textZoom("large")).toBeGreaterThan(1);
  });
  it("writes attributes on the root element", () => {
    const vars: Record<string, string> = {};
    const el = { dataset: {} as Record<string, string>, style: { setProperty: (k: string, v: string) => { vars[k] = v; } } } as unknown as HTMLElement;
    applyAppearance(el, { accent: "violet", textSize: "xlarge", density: "compact", reduceMotion: true, highContrast: true });
    expect(el.dataset).toMatchObject({ accent: "violet", density: "compact", motion: "reduced", contrast: "high" });
    expect(vars["--ui-zoom"]).toBe("1.25");
    applyAppearance(el, { accent: "nope", textSize: "x", density: "x", reduceMotion: false, highContrast: false });
    expect(el.dataset).toMatchObject({ accent: "blue", density: "comfortable", motion: "full", contrast: "normal" });
  });
});
