import { describe, expect, it } from "vitest";
import { renderMarkdown as md } from "./markdown";

describe("markdown", () => {
  it("renders tables with alignment", () => {
    const h = md("| a | b |\n|:--|--:|\n| 1 | **2** |");
    expect(h).toContain("<table>");
    expect(h).toContain('<th style="text-align:left">a</th>');
    expect(h).toContain('<td style="text-align:right"><strong>2</strong></td>');
  });
  it("accepts any fence label and keeps text after the block", () => {
    const h = md("```c++\nint x;\n```\nafter");
    expect(h).toContain("<span>c++</span>");
    expect(h).toContain("<p>after</p>");
    expect(md("~~~\nraw\n~~~")).toContain("<code>raw</code>");
  });
  it("handles fences inside list items", () => {
    const h = md("1. step\n   ```js\n   x()\n   ```\n2. next");
    expect(h).toMatch(/<ol><li>step<div class="codeblock">.*x\(\).*<\/li><li>next<\/li><\/ol>/s);
  });
  it("keeps list numbers and nesting", () => {
    expect(md("1. a\n\nSome text\n\n3. c")).toContain('<ol start="3">');
    expect(md("- a\n  - b\n- c")).toBe("<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>");
  });
  it("keeps single line breaks and draws rules", () => {
    expect(md("line1\nline2")).toBe("<p>line1<br>line2</p>");
    expect(md("a\n\n---\n\nb")).toBe("<p>a</p><hr><p>b</p>");
  });
  it("formats inline text", () => {
    expect(md("~~x~~ _i_ __b__ `**no**`")).toBe("<p><del>x</del> <em>i</em> <strong>b</strong> <code>**no**</code></p>");
    expect(md("snake_case_name stays")).toBe("<p>snake_case_name stays</p>");
    expect(md("2 * 3 * 4")).toBe("<p>2 * 3 * 4</p>");
  });
  it("links bare urls and stays safe", () => {
    expect(md("see https://a.com/x.")).toBe('<p>see <a href="https://a.com/x" target="_blank" rel="noopener noreferrer">https://a.com/x</a>.</p>');
    expect(md('[x](https://e.com/"onmouseover=alert(1))')).not.toMatch(/"onmouseover/);
    expect(md("<script>alert(1)</script>")).toBe("<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>");
    expect(md("```html\n<img onerror=x>\n```")).not.toContain("<img");
  });
  it("uses the given copy label", () => {
    expect(md("```\nx\n```", { copy: "कॉपी" })).toContain(">कॉपी<");
  });
  it("hides tool calls written as text, also while they stream", () => {
    expect(md("Checking.\n<tool_call>{\"name\":\"web_search\"}</tool_call>")).toBe("<p>Checking.</p>");
    expect(md("Checking.\n<tool_call>{\"name\":\"web_se")).toBe("<p>Checking.</p>");
    expect(md("{\"name\": \"web_search\", \"arguments\": {\"query\": \"banana\"}}")).toBe("");
    expect(md("```json\n{\"name\": \"calc")).toBe("");
    expect(md("{\"title\": \"a normal JSON answer\"}")).not.toBe("");
  });
  it("renders quotes with inner blocks", () => {
    expect(md("> - a\n> - b")).toBe("<blockquote><ul><li>a</li><li>b</li></ul></blockquote>");
  });
  it("a link the model wrote shows its real site, and an address next to code stays intact", () => {
    expect(md("[Your bank](https://evil.example/login)")).toContain('</a> <span class="link-host">(evil.example)</span>');
    expect(md("[docs on example.com](https://www.example.com/docs)")).not.toContain("link-host");
    const h = md("open https://a.com`x`");
    expect(h).toContain('href="https://a.com"');
    expect(h).toContain("<code>x</code>");
    expect(h).not.toContain("\u0001");
  });
});
