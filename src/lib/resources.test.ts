import { describe, expect, it } from "vitest";
import { assess, kvBytes, suggestContext } from "./resources";
const GB = 1024 ** 3;
describe("memory check", () => {
  it("estimates the context memory from the model size", () => {
    expect(kvBytes(2.7 * GB, 8192) / GB).toBeGreaterThan(0.9);
    expect(kvBytes(2.7 * GB, 32768)).toBe(kvBytes(2.7 * GB, 8192) * 4);
  });
  it("is fine with plenty free, and blames a big context window when memory is short", () => {
    expect(assess(6000, 16384, 4 * GB, 8192).level).toBe("ok");
    const a = assess(900, 16384, 4 * GB, 65536);
    expect(a.level).toBe("low");
    expect(a.cause).toBe("context");
    expect(a.fixCtx).toBeLessThan(65536);
  });
  it("blames the model when the context is small", () => {
    const a = assess(700, 8192, 7 * GB, 4096);
    expect(a.level === "low" && a.cause === "model").toBe(true);
  });
  it("starts with 10k-20k depending on the PC", () => {
    expect(suggestContext(4096, 0)).toBe(8192);
    expect(suggestContext(8192, 0)).toBe(12288);
    expect(suggestContext(16384, 0)).toBe(16384);
    expect(suggestContext(16384, 6144)).toBe(20480);
    expect(suggestContext(32768, 0)).toBe(20480);
  });
});
