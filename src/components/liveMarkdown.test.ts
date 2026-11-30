import { describe, expect, it } from "vitest";
import { stableSplit } from "./Messages";

describe("stableSplit (streaming markdown)", () => {
  it("keeps finished paragraphs apart from the one being written", () => {
    const t = "First paragraph.\n\nSecond one is still being wr";
    expect(t.slice(0, stableSplit(t))).toBe("First paragraph.\n\n");
  });
  it("never cuts inside a code fence", () => {
    const t = "Intro.\n\n```js\nconst a = 1;\n\nconst b = 2;\n";
    expect(t.slice(0, stableSplit(t))).toBe("Intro.\n\n");
  });
  it("cuts after a closed code fence", () => {
    const t = "```\ncode\n```\n\nNext text";
    expect(t.slice(0, stableSplit(t))).toBe("```\ncode\n```\n\n");
  });
  it("a single paragraph has nothing finished yet", () => {
    expect(stableSplit("Just one line so far")).toBe(0);
  });
});
