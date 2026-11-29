import { describe, expect, it } from "vitest";
import { DEFAULT_PERSONAS, buildInstructions, parseMemory, parsePersonas } from "./instructions";

const base = { customInstructions: "", personas: "", activePersona: "", memoryOn: false, memory: "[]" };

describe("instructions", () => {
  it("is empty by default and adds only what is switched on", () => {
    expect(buildInstructions(base)).toBe("");
    expect(buildInstructions({ ...base, customInstructions: "  Be brief.  " })).toBe("Be brief.");
    expect(buildInstructions({ ...base, activePersona: "translator" })).toContain("Role (Translator)");
    expect(buildInstructions({ ...base, memory: '["I use Rust"]' })).toBe("");
    expect(buildInstructions({ ...base, memoryOn: true, memory: '["I use Rust","Reply in Hindi"]' })).toBe("What to remember about the user:\n- I use Rust\n- Reply in Hindi");
  });
  it("combines all three in a fixed order and caps the size", () => {
    const out = buildInstructions({ customInstructions: "Be brief.", personas: "", activePersona: "simple", memoryOn: true, memory: '["note"]' });
    expect(out.indexOf("Be brief.")).toBeLessThan(out.indexOf("Role (Explain simply)"));
    expect(out.indexOf("Role")).toBeLessThan(out.indexOf("remember"));
    expect(buildInstructions({ ...base, customInstructions: "x".repeat(9000), memoryOn: true, memory: JSON.stringify(Array(40).fill("y".repeat(200))) }).length).toBeLessThanOrEqual(2400);
  });
  it("survives broken stored data", () => {
    expect(parsePersonas("{not json")).toEqual(DEFAULT_PERSONAS);
    expect(parsePersonas('[{"id":1}]')).toEqual([]);
    expect(parseMemory("nope")).toEqual([]);
    expect(parseMemory('["a", 5, "  ", "b"]')).toEqual(["a", "b"]);
    expect(buildInstructions({ ...base, activePersona: "gone" })).toBe("");
  });
});
