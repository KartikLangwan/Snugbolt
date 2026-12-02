import { describe, expect, it } from "vitest";
import { tierOfFile } from "./tiers";

describe("tiers", () => {
  it("maps the tier files and nothing else", () => {
    expect(tierOfFile("Ministral-3-3B-Instruct-2512-Q4_K_M.gguf")?.name).toBe("Snugbolt Lite");
    expect(tierOfFile("Qwen3.5-9B-Q4_K_M.gguf")?.id).toBe("mid");
    expect(tierOfFile("gpt-oss-20b-mxfp4.gguf")?.id).toBe("high");
    for (const f of ["Huihui-Qwen3.5-9B-abliterated.Q4_K_M.gguf", "Qwen3.5-4B-Q4_K_M.gguf", "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf"]) expect(tierOfFile(f)).toBeNull();
  });
});
