import { describe, expect, it } from "vitest";
import { cleanProviderId, encodeActive, parseActive, resolveActive, type ProviderInfo } from "./cloud";

const info = (id: string, has_key: boolean): ProviderInfo => ({ provider: { id, name: id, base_url: "https://x/v1", models: ["m"] }, has_key });

describe("active cloud model", () => {
  it("round-trips and tolerates junk", () => {
    expect(parseActive(encodeActive("openai", "gpt-4o|weird"))).toEqual({ provider: "openai", model: "gpt-4o|weird" });
    expect(parseActive("")).toBeNull();
    expect(parseActive("nobar")).toBeNull();
    expect(parseActive("|x")).toBeNull();
    expect(parseActive("x|")).toBeNull();
    expect(parseActive(5)).toBeNull();
  });
  it("is used only when the provider exists and has a key (never a silent switch)", () => {
    const a = { provider: "p", model: "m" };
    expect(resolveActive(a, [info("p", true)])?.model).toBe("m");
    expect(resolveActive(a, [info("p", false)])).toBeNull();
    expect(resolveActive(a, [info("other", true)])).toBeNull();
    expect(resolveActive(null, [info("p", true)])).toBeNull();
  });
  it("a server on your own network works without a key", () => {
    const lan: ProviderInfo = { provider: { id: "ollama", name: "Ollama", base_url: "http://127.0.0.1:11434/v1", models: ["qwen3"] }, has_key: false, needs_key: false, lan: true };
    expect(resolveActive({ provider: "ollama", model: "qwen3" }, [lan])?.info.lan).toBe(true);
  });
  it("cleans provider ids", () => {
    expect(cleanProviderId("  My Gateway! ")).toBe("my-gateway");
  });
});
