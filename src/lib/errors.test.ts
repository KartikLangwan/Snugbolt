import { describe, expect, it } from "vitest";
import { translate } from "../i18n";
import { localizeError } from "./errors";

describe("engine errors are translated", () => {
  const hi = (k: Parameters<typeof translate>[1], v?: Record<string, string | number>) => translate("hi", k, v);
  const en = (k: Parameters<typeof translate>[1], v?: Record<string, string | number>) => translate("en", k, v);
  it("known errors use the chosen language, with their names kept", () => {
    expect(localizeError("No model is loaded. Pick a model at the bottom of the chat (or open Models to download one).", hi)).toBe(hi("err.noModel"));
    expect(localizeError("No API key saved for OpenAI. Add it in Settings > Cloud.", hi)).toContain("OpenAI");
    expect(localizeError("No API key saved for OpenAI. Add it in Settings > Cloud.", en)).toBe("No API key saved for OpenAI. Add it in Settings > Cloud.");
  });
  it("unknown errors are shown as they are", () => {
    expect(localizeError("disk full", hi)).toBe("disk full");
  });
});
