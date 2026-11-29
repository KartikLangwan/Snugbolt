import { describe, expect, it } from "vitest";
import { titleFrom } from "./title";

describe("chat titles", () => {
  it("drops greetings and filler and keeps the first sentence", () => {
    expect(titleFrom("hi, can you please explain how rust ownership works? I am new.", "Chat")).toBe("Explain how rust ownership works");
  });
  it("cuts long text at a word", () => {
    const t = titleFrom("write a detailed guide on setting up a home server with docker compose and backups", "Chat");
    expect(t.length).toBeLessThanOrEqual(49);
    expect(t.endsWith("…")).toBe(true);
    expect(t.startsWith("Write a detailed guide")).toBe(true);
  });
  it("ignores pictures and code and falls back when nothing is left", () => {
    expect(titleFrom("[[image: p1.jpg]]", "Picture")).toBe("Picture");
    expect(titleFrom("fix this ```js\nlet a\n```", "Chat")).toBe("Fix this");
  });
});
