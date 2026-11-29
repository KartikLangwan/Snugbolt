// A tiny, dependency-free code colourer: comments, strings, numbers and common keywords.
// Good enough to make code readable; not a full parser. Output is HTML-escaped.

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

const KEYWORDS = new Set((
  "as async await break case catch class const continue def default del do elif else enum export extends false fn for from func " +
  "function go if impl import in interface is let loop match mod mut new nil none null pass pub raise return self static struct " +
  "super switch this throw true try type typeof undefined use var void where while with yield public private protected package " +
  "lambda not and or int float double bool string char long short unsigned signed final override virtual namespace template " +
  "select insert update delete where join create table into values set echo then fi done esac local"
).split(" "));

const HASH_COMMENT = new Set(["py", "python", "sh", "bash", "shell", "zsh", "ps1", "powershell", "rb", "ruby", "yaml", "yml", "toml", "r", "perl", "pl", "dockerfile", "makefile", "conf", "ini"]);
const PLAIN = new Set(["", "text", "txt", "plain", "output", "console", "log", "md", "markdown", "csv"]);

export function highlight(code: string, lang: string): string {
  const l = lang.toLowerCase();
  if (PLAIN.has(l) || code.length > 60_000) return esc(code);
  const hash = HASH_COMMENT.has(l);
  const sql = l === "sql";
  const parts = [
    hash ? "#[^\\n]*" : "//[^\\n]*",
    "/\\*[\\s\\S]*?\\*/",
    sql ? "--[^\\n]*" : "(?!)",
    "\"(?:\\\\.|[^\"\\\\\\n])*\"",
    "'(?:\\\\.|[^'\\\\\\n])*'",
    "`(?:\\\\.|[^`\\\\])*`",
    "\\b\\d[\\d_]*(?:\\.\\d+)?(?:e[+-]?\\d+)?\\b|\\b0x[\\da-f]+\\b",
    "\\b[A-Za-z_][\\w]*\\b",
  ];
  const re = new RegExp(parts.join("|"), "gi");
  let out = "";
  let last = 0;
  for (let m = re.exec(code); m; m = re.exec(code)) {
    const tok = m[0];
    out += esc(code.slice(last, m.index));
    last = m.index + tok.length;
    const c = tok[0];
    let cls = "";
    if (tok.startsWith("//") || tok.startsWith("/*") || (hash && c === "#") || (sql && tok.startsWith("--"))) cls = "c";
    else if (c === '"' || c === "'" || c === "`") cls = "s";
    else if (/\d/.test(c)) cls = "n";
    else if (KEYWORDS.has(tok) || (sql && KEYWORDS.has(tok.toLowerCase()))) cls = "k";
    out += cls ? `<span class="hl-${cls}">${esc(tok)}</span>` : esc(tok);
    if (tok.length === 0) re.lastIndex++;
  }
  return out + esc(code.slice(last));
}
