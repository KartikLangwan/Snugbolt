// Small, safe markdown -> HTML for model answers. Every piece of text is HTML-escaped before it is
// wrapped in tags, so the output is injection-safe. No dependencies.
// Blocks: paragraphs (single newlines kept as line breaks), # headings, fenced code (``` or ~~~, any
// language label, indented fences), nested -/*/+ and 1./1) lists (start number kept), > quotes,
// tables with alignment, horizontal rules. Inline: `code`, **bold**, __bold__, *italic*, _italic_,
// ~~strike~~, [text](http(s) url) and bare http(s) links.

import { highlight } from "./highlight";

export interface MdLabels { copy: string }
const DEFAULT_LABELS: MdLabels = { copy: "Copy" };

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const escAttr = (s: string) => esc(s).replace(/"/g, "&quot;");
const PH = "\u0001";
const hostOf = (url: string) => { try { return new URL(url).hostname.toLowerCase().replace(/^www\./, ""); } catch { return ""; } };

function emphasis(t: string): string {
  return t
    .replace(/\*\*(?=\S)([\s\S]*?\S)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w])__(?=\S)([\s\S]*?\S)__(?!\w)/g, "$1<strong>$2</strong>")
    .replace(/~~(?=\S)([\s\S]*?\S)~~/g, "<del>$1</del>")
    .replace(/(^|[^\w*])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![\w*])/g, "$1<em>$2</em>")
    .replace(/(^|[^\w])_(?=[^\s_])([^_\n]*?[^\s_])_(?!\w)/g, "$1<em>$2</em>");
}

export function inline(raw: string): string {
  const slots: string[] = [];
  const put = (html: string) => `${PH}${slots.push(html) - 1}${PH}`;
  let t = raw.replace(new RegExp(PH, "g"), "");
  // Code spans first: nothing inside them is formatted.
  t = t.replace(/(`+)(?!`)([\s\S]*?[^`])\1(?!`)/g, (_, _f, c: string) => put(`<code>${esc(c.replace(/^ (.*) $/s, "$1"))}</code>`));
  // A link the model wrote shows where it really goes ("Docs (example.com)"): its words alone could name one site and open another.
  t = t.replace(/\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)/g, (_, label: string, url: string) => {
    const host = hostOf(url);
    const shown = host && !label.toLowerCase().replace(/^www\./, "").includes(host) ? ` <span class="link-host">(${esc(host)})</span>` : "";
    return put(`<a href="${escAttr(url)}" target="_blank" rel="noopener noreferrer">${emphasis(esc(label))}</a>${shown}`);
  });
  // \u0001 (a placeholder for code and links found above) never belongs to an address.
  t = t.replace(/\bhttps?:\/\/[^\s<>()[\]"'`\u0001]*[^\s<>()[\]"'`.,:;!?*_~\u0001]/g, (url) =>
    put(`<a href="${escAttr(url)}" target="_blank" rel="noopener noreferrer">${esc(url)}</a>`));
  t = emphasis(esc(t));
  return t.replace(new RegExp(`${PH}(\\d+)${PH}`, "g"), (_, i) => slots[Number(i)]);
}

const indentOf = (l: string) => { let n = 0; for (const c of l) { if (c === " ") n++; else if (c === "\t") n += 4; else break; } return n; };
const stripIndent = (l: string, n: number) => { let i = 0, w = 0; while (i < l.length && w < n && (l[i] === " " || l[i] === "\t")) { w += l[i] === "\t" ? 4 : 1; i++; } return l.slice(i); };

const FENCE = /^(\s*)(`{3,}|~{3,})\s*([^\s`]*)[^`]*$/;
const HEADING = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const HR = /^\s{0,3}([-*_])(?:\s*\1){2,}\s*$/;
const LIST = /^(\s*)([-*+]|(\d{1,9})[.)])\s+(.*)$/;
const QUOTE = /^\s{0,3}>\s?/;
const TABLE_SEP = /^\s*\|?\s*:?-{1,}:?\s*(\|\s*:?-{1,}:?\s*)*\|?\s*$/;

function splitRow(line: string): string[] {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|") && !s.endsWith("\\|")) s = s.slice(0, -1);
  const cells: string[] = [];
  let cur = "", inCode = false;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === "\\" && s[i + 1] === "|") { cur += "|"; i++; continue; }
    if (c === "`") inCode = !inCode;
    if (c === "|" && !inCode) { cells.push(cur.trim()); cur = ""; } else cur += c;
  }
  cells.push(cur.trim());
  return cells;
}

const startsBlock = (l: string, next?: string) =>
  FENCE.test(l) || HEADING.test(l) || HR.test(l) || LIST.test(l) || QUOTE.test(l) || (l.includes("|") && next !== undefined && TABLE_SEP.test(next) && next.includes("-"));

function blocks(lines: string[], L: MdLabels, tight = false): string {
  const out: string[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.trim() === "") { i++; continue; }

    const fence = FENCE.exec(line);
    if (fence) {
      const ind = fence[1].length, mark = fence[2], lang = fence[3] || "";
      const body: string[] = [];
      i++;
      while (i < lines.length) {
        const m = /^\s*(`{3,}|~{3,})\s*$/.exec(lines[i]);
        if (m && m[1][0] === mark[0] && m[1].length >= mark.length) { i++; break; }
        body.push(stripIndent(lines[i], ind));
        i++;
      }
      const code = body.join("\n");
      out.push(`<div class="codeblock"><div class="codebar"><span>${esc(lang || "text")}</span><button data-copy>${esc(L.copy)}</button></div><pre><code>${highlight(code, lang)}</code></pre></div>`);
      continue;
    }

    const h = HEADING.exec(line);
    if (h) { const n = Math.min(h[1].length + 1, 6); out.push(`<h${n}>${inline(h[2])}</h${n}>`); i++; continue; }
    if (HR.test(line)) { out.push("<hr>"); i++; continue; }

    if (line.includes("|") && i + 1 < lines.length && TABLE_SEP.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      const head = splitRow(line);
      const align = splitRow(lines[i + 1]).map((c) => (c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : ""));
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim() !== "" && lines[i].includes("|")) rows.push(splitRow(lines[i++]));
      const cell = (tag: string, c: string, k: number) => `<${tag}${align[k] ? ` style="text-align:${align[k]}"` : ""}>${inline(c)}</${tag}>`;
      out.push(`<div class="table-wrap"><table><thead><tr>${head.map((c, k) => cell("th", c, k)).join("")}</tr></thead><tbody>${rows.map((r) => `<tr>${head.map((_, k) => cell("td", r[k] ?? "", k)).join("")}</tr>`).join("")}</tbody></table></div>`);
      continue;
    }

    if (QUOTE.test(line)) {
      const q: string[] = [];
      while (i < lines.length && lines[i].trim() !== "" && (QUOTE.test(lines[i]) || !startsBlock(lines[i]))) q.push(lines[i++].replace(QUOTE, ""));
      out.push(`<blockquote>${blocks(q, L)}</blockquote>`);
      continue;
    }

    const lm = LIST.exec(line);
    if (lm) {
      const base = indentOf(lm[1]);
      const ordered = lm[3] !== undefined;
      const start = ordered ? Number(lm[3]) : 1;
      const items: string[][] = [];
      let loose = false;
      while (i < lines.length) {
        const m = LIST.exec(lines[i]);
        if (!m || indentOf(m[1]) !== base || (m[3] !== undefined) !== ordered) break;
        const contentIndent = base + m[2].length + 1;
        const item = [m[4]];
        i++;
        while (i < lines.length) {
          const l = lines[i];
          if (l.trim() === "") {
            // A blank line continues the item only if indented content (or another item) follows.
            let j = i + 1;
            while (j < lines.length && lines[j].trim() === "") j++;
            if (j < lines.length && indentOf(lines[j]) > base) { item.push(""); i++; continue; }
            const sib = j < lines.length ? LIST.exec(lines[j]) : null;
            if (sib && indentOf(sib[1]) === base) loose = true;
            break;
          }
          if (indentOf(l) > base) { item.push(stripIndent(l, Math.min(indentOf(l), contentIndent))); i++; continue; }
          if (LIST.test(l) || startsBlock(l, lines[i + 1])) break;
          item.push(l.trim()); // lazy continuation of the item's paragraph
          i++;
        }
        items.push(item);
        while (i < lines.length && lines[i].trim() === "") {
          const n = LIST.exec(lines[i + 1] ?? "");
          if (n && indentOf(n[1]) === base) { i++; continue; }
          break;
        }
      }
      const tag = ordered ? "ol" : "ul";
      const startAttr = ordered && start !== 1 ? ` start="${start}"` : "";
      out.push(`<${tag}${startAttr}>${items.map((it) => `<li>${blocks(it, L, !loose && !it.includes(""))}</li>`).join("")}</${tag}>`);
      continue;
    }

    const para: string[] = [];
    while (i < lines.length && lines[i].trim() !== "" && (para.length === 0 || !startsBlock(lines[i], lines[i + 1]))) para.push(lines[i++].trim());
    const html = para.map(inline).join("<br>");
    out.push(tight ? html : `<p>${html}</p>`);
  }
  // In a tight list item, paragraphs are not wrapped in <p>.
  return out.join("");
}

/** Tool calls some models write as text are run by the app; they are not shown as part of the answer. */
export const hideToolMarkup = (s: string) => {
  const t = s.replace(/<tool_call>[\s\S]*?(<\/tool_call>|$)/g, "").replace(/\[TOOL_CALLS\][\s\S]*$/, "");
  // A reply that is nothing but a JSON tool call (maybe fenced), complete or still streaming.
  const bare = t.trim().replace(/^```(json)?\s*/, "").replace(/```$/, "").trim();
  return /^\{\s*"(name|function|tool)"\s*:/.test(bare) || /^\[\s*\{\s*"name"\s*:/.test(bare) ? "" : t;
};

export function renderMarkdown(src: string, labels: MdLabels = DEFAULT_LABELS): string {
  return blocks(hideToolMarkup(src).replace(/\r\n?/g, "\n").split("\n"), labels);
}
