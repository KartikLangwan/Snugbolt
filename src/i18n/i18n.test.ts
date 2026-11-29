import { describe, expect, it } from "vitest";
import { en } from "./en";
import { tables_for_tests, translate } from "./index";
import { estimateFitMirror } from "../lib/backend";
import { renderMarkdown } from "../lib/markdown";

describe("i18n", () => {
  it("Hindi has exactly the same keys as English", () => {
    expect(Object.keys(tables_for_tests.hi).sort()).toEqual(Object.keys(en).sort());
  });
  it("no empty strings", () => {
    for (const [lang, table] of Object.entries(tables_for_tests))
      for (const [k, v] of Object.entries(table)) expect(v.trim(), `${lang}:${k}`).not.toBe("");
  });
  it("placeholders match between languages", () => {
    const ph = (s: string) => (s.match(/\{\w+\}/g) ?? []).sort().join();
    for (const k of Object.keys(en) as (keyof typeof en)[]) expect(ph(tables_for_tests.hi[k]), k).toBe(ph(en[k]));
  });
  it("substitutes variables", () => {
    expect(translate("en", "chat.tps", { tps: "41.3" })).toBe("41.3 tok/s");
  });
});

describe("fit mirror matches the Rust core", () => {
  const GB = 1024 ** 3;
  it("6 GB GPU examples (same cases as fit.rs tests)", () => {
    expect(estimateFitMirror(2 * GB, 6 * GB, 16 * GB)).toBe("gpu");
    expect(estimateFitMirror(4.5 * GB, 6 * GB, 16 * GB)).toBe("tight");
    expect(estimateFitMirror(5.5 * GB, 6 * GB, 16 * GB)).toBe("partial");
    expect(estimateFitMirror(20 * GB, 6 * GB, 16 * GB)).toBe("too_big");
    expect(estimateFitMirror(2 * GB, 0, 16 * GB)).toBe("partial");
    expect(estimateFitMirror(15 * GB, 0, 16 * GB)).toBe("too_big");
  });
});

describe("markdown", () => {
  it("escapes HTML so model output cannot inject markup", () => {
    const h = renderMarkdown("<img src=x onerror=alert(1)> **b**");
    expect(h).not.toContain("<img");
    expect(h).toContain("&lt;img");
    expect(h).toContain("<strong>b</strong>");
  });
  it("renders code blocks, lists and links; unclosed fences (streaming) do not break", () => {
    expect(renderMarkdown("```rust\nlet a = 1;\n```")).toContain('<span class="hl-k">let</span> a = <span class="hl-n">1</span>;');
    expect(renderMarkdown("- a\n- b")).toBe("<ul><li>a</li><li>b</li></ul>");
    expect(renderMarkdown("[x](https://e.com)")).toContain('href="https://e.com"');
    expect(renderMarkdown("[x](javascript:alert(1))")).not.toContain("href");
    expect(renderMarkdown("```js\npartial")).toContain("partial");
  });
});
