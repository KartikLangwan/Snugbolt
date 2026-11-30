import { useCallback, useEffect, useRef, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { toast } from "../lib/toast";
import { useT } from "../lib/useT";

export interface AgentRun { id: string; command: string; output: string; ok: boolean }

interface Line { key: number; kind: "cmd" | "out" | "err" | "agent" | "info"; text: string }

const MAX_LINES = 3000;
let seq = 0;

/** A simple line terminal: one command at a time in the project folder, live output, Stop. */
export function Terminal({ root, agentRuns, timeoutSecs }: { root: string | null; agentRuns: AgentRun[]; timeoutSecs: number }) {
  const t = useT();
  const [lines, setLines] = useState<Line[]>([]);
  const [input, setInput] = useState("");
  const [running, setRunning] = useState(false);
  const [cwd, setCwd] = useState(root ?? "");
  const hist = useRef<string[]>([]);
  const histIdx = useRef(-1);
  const seen = useRef<Set<string>>(new Set());
  const logRef = useRef<HTMLDivElement>(null);
  const runningRef = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);

  const push = useCallback((kind: Line["kind"], text: string) => {
    setLines((x) => [...x.slice(-(MAX_LINES - 1)), { key: ++seq, kind, text }]);
  }, []);

  useEffect(() => { setCwd(root ?? ""); if (root) void backend.termCwd(root).then(setCwd); }, [root]);
  useEffect(() => { logRef.current?.scrollTo({ top: logRef.current.scrollHeight }); }, [lines, running]);
  useEffect(() => { if (!running) inputRef.current?.focus({ preventScroll: true }); }, [running]);

  // Commands the agent ran also show up here, so the terminal is the full record.
  useEffect(() => {
    for (const r of agentRuns) {
      if (seen.current.has(r.id)) continue;
      seen.current.add(r.id);
      push("agent", `$ ${r.command}`);
      for (const l of r.output.split("\n").slice(0, 200)) push(r.ok ? "out" : "err", l);
    }
  }, [agentRuns, push]);

  const run = useCallback(async () => {
    const cmd = input.trim();
    if (!cmd || !root || runningRef.current) return;
    setInput("");
    histIdx.current = -1;
    hist.current = [cmd, ...hist.current.filter((h) => h !== cmd)].slice(0, 50);
    push("cmd", `${cwd}${/^[A-Za-z]:|\\/.test(cwd) ? ">" : " $"} ${cmd}`);
    runningRef.current = true;
    setRunning(true);
    try {
      await backend.termRun(root, cmd, timeoutSecs * 5, (e) => {
        if (e.kind === "out" || e.kind === "err") push(e.kind, e.text);
        else if (e.kind === "cwd") setCwd(e.text);
        else if (e.kind === "exit" && e.code && e.code !== 0 && e.code !== 130) push("info", t("term.exit", { n: e.code }));
      });
    } catch (e) {
      toast.error(String(e));
    } finally {
      runningRef.current = false;
      setRunning(false);
    }
  }, [input, root, cwd, timeoutSecs, push, t]);

  const onKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") { e.preventDefault(); void run(); }
    else if (e.key === "ArrowUp") { e.preventDefault(); if (histIdx.current < hist.current.length - 1) { histIdx.current++; setInput(hist.current[histIdx.current]); } }
    else if (e.key === "ArrowDown") { e.preventDefault(); if (histIdx.current > 0) { histIdx.current--; setInput(hist.current[histIdx.current]); } else { histIdx.current = -1; setInput(""); } }
    else if (e.ctrlKey && e.key.toLowerCase() === "l") { e.preventDefault(); setLines([]); }
  };

  const prompt = `${cwd}${/^[A-Za-z]:|\\/.test(cwd) ? ">" : " $"}`;
  const copyAll = async () => { try { await navigator.clipboard.writeText(lines.map((l) => l.text).join("\n")); toast.ok(t("term.copied")); } catch (e) { toast.error(String(e)); } };
  const focusInput = (e: React.MouseEvent) => { if (window.getSelection()?.toString()) return; if ((e.target as HTMLElement).closest("button")) return; inputRef.current?.focus(); };

  if (!root) return <div className="empty-note">{t("code.noFiles")}</div>;
  return (
    <div className="term" onKeyDown={(e) => { if (e.ctrlKey && e.key.toLowerCase() === "c" && running && !window.getSelection()?.toString()) { e.preventDefault(); void backend.termCancel(); } }}>
      <div className="term-bar">
        <span className="term-cwd mono" title={cwd}>{cwd}</span>
        {running && <button className="btn sm" onClick={() => void backend.termCancel()}><Icon name="stop" size={12} />{t("term.stop")}</button>}
        <button className="icon-btn" onClick={() => void copyAll()} title={t("term.copy")} aria-label={t("term.copy")}><Icon name="copy" size={14} /></button>
        <button className="icon-btn" onClick={() => setLines([])} title={t("term.clear")} aria-label={t("term.clear")}><Icon name="trash" size={14} /></button>
      </div>
      {/* One scrolling screen like a real terminal: the output, then the prompt line with the input right after the folder. */}
      <div className="term-log mono" ref={logRef} role="log" aria-live="off" onClick={focusInput} data-testid="term-screen">
        {lines.length === 0 && <div className="term-hint">{t("term.hint")}</div>}
        {lines.map((l) => <div key={l.key} className={"tl " + l.kind}>{l.kind === "agent" && <span className="tag">{t("term.agent")}</span>}{l.text || " "}</div>)}
        <div className="term-input">
          <span className="mono prompt" title={cwd}>{running ? "" : prompt}</span>
          <input ref={inputRef} value={input} onChange={(e) => setInput(e.target.value)} onKeyDown={onKey} placeholder={running ? "…" : t("term.placeholder")} aria-label={t("term.placeholder")} readOnly={running} spellCheck={false} autoComplete="off" />
        </div>
      </div>
    </div>
  );
}
