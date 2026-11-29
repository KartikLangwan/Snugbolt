import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Key } from "../i18n";
import { Icon } from "../lib/icons";
import { useSettings } from "../lib/settings";
import { useT } from "../lib/useT";

interface Props {
  value: string;
  onChange: (v: string) => void;
  onSend: () => void;
  onStop: () => void;
  busy: boolean;
  placeholder: string;
  webOn: boolean;
  onToggleWeb: () => void;
  left?: ReactNode;
  right?: ReactNode;
  disabledReason?: string;
  sendDisabled?: boolean;
  /** Code mode: slash commands like /plan or /clear. */
  onSlash?: (id: string) => void;
  /** Code mode: `@` file mentions. */
  fileSearch?: (query: string) => Promise<string[]>;
}

interface Sug { kind: "slash" | "file"; items: { id: string; label: string; desc?: Key }[]; index: number; token: string }

const SLASH: { name: string; id: string; desc: Key }[] = [
  { name: "plan", id: "plan", desc: "slash.plan" },
  { name: "ask", id: "ask", desc: "slash.ask" },
  { name: "accept", id: "accept_edits", desc: "slash.accept" },
  { name: "full", id: "full", desc: "slash.full" },
  { name: "terminal", id: "terminal", desc: "slash.terminal" },
  { name: "clear", id: "clear", desc: "slash.clear" },
];

export function Composer(p: Props) {
  const t = useT();
  const s = useSettings();
  const ta = useRef<HTMLTextAreaElement>(null);
  const [fileSug, setFileSug] = useState<Sug | null>(null);
  const [slashIdx, setSlashIdx] = useState(0);
  const reqRef = useRef(0);

  // "/command" suggestions are computed on the spot, so Enter right after typing already works.
  const slashItems = useMemo(() => {
    const m = p.onSlash ? /^\/(\w*)$/.exec(p.value) : null;
    if (!m) return null;
    const items = SLASH.filter((c) => c.name.startsWith(m[1].toLowerCase())).map((c) => ({ id: c.id, label: "/" + c.name, desc: c.desc }));
    return items.length ? items : null;
  }, [p.value, p.onSlash]);
  useEffect(() => setSlashIdx(0), [slashItems?.length]);

  // "@file" mentions need a lookup in the project folder, so they arrive a moment later.
  useEffect(() => {
    const run = ++reqRef.current;
    const at = !slashItems && p.fileSearch && /(^|\s)@([^\s@]*)$/.exec(p.value);
    if (!at || !p.fileSearch) { setFileSug(null); return; }
    const q = at[2];
    const timer = setTimeout(() => {
      void p.fileSearch!(q).then((files) => {
        if (reqRef.current !== run) return; // a newer keystroke superseded this lookup
        setFileSug(files.length ? { kind: "file", items: files.slice(0, 8).map((f) => ({ id: f, label: f })), index: 0, token: "@" + q } : null);
      }).catch(() => setFileSug(null));
    }, 100);
    return () => clearTimeout(timer);
  }, [p.value, slashItems, p.fileSearch]);

  const sug: Sug | null = slashItems ? { kind: "slash", items: slashItems, index: Math.min(slashIdx, slashItems.length - 1), token: p.value } : fileSug;
  const setIndex = (i: number) => { if (!sug) return; if (sug.kind === "slash") setSlashIdx(i); else setFileSug({ ...sug, index: i }); };
  const closeSug = () => { setFileSug(null); if (sug?.kind === "slash") p.onChange(""); };

  const accept = (i: number) => {
    if (!sug) return;
    const it = sug.items[i];
    if (!it) return;
    if (sug.kind === "slash") { p.onChange(""); p.onSlash?.(it.id); }
    else p.onChange(p.value.slice(0, p.value.length - sug.token.length) + "@" + it.id + " ");
    setFileSug(null);
    ta.current?.focus();
  };

  // Auto-grow up to a limit.
  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 180) + "px";
  }, [p.value]);

  const onKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (sug) {
      if (e.key === "ArrowDown") { e.preventDefault(); setIndex((sug.index + 1) % sug.items.length); return; }
      if (e.key === "ArrowUp") { e.preventDefault(); setIndex((sug.index - 1 + sug.items.length) % sug.items.length); return; }
      if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); accept(sug.index); return; }
      if (e.key === "Escape") { e.preventDefault(); closeSug(); return; }
    }
    if (e.key !== "Enter") return;
    const send = s.enterSends ? !e.shiftKey : e.ctrlKey || e.metaKey;
    if (send) { e.preventDefault(); if (!p.busy && !p.sendDisabled) p.onSend(); }
  };

  return (
    <div className="composer">
      {sug && (
        <div className="sug" role="listbox">
          {sug.items.map((it, i) => (
            <button key={it.id} role="option" aria-selected={i === sug.index} className={"sug-item" + (i === sug.index ? " on" : "")} onMouseDown={(e) => { e.preventDefault(); accept(i); }} onMouseEnter={() => setIndex(i)}>
              <span className="mono sl">{it.label}</span>{it.desc && <span className="muted">{t(it.desc)}</span>}
            </button>
          ))}
        </div>
      )}
      <div className="composer-box">
        <textarea ref={ta} rows={1} value={p.value} placeholder={p.placeholder} aria-label={p.placeholder} onChange={(e) => p.onChange(e.target.value)} onKeyDown={onKey} />
        <div className="composer-row">
          <div className="cr-left">
            <button className="icon-btn" disabled title={t("chat.attach")} aria-label={t("chat.attach")}><Icon name="plus" /></button>
            <button className={"chip toggle-chip" + (p.webOn ? " on" : "")} onClick={p.onToggleWeb} aria-pressed={p.webOn} title={p.webOn ? t("chat.webOn") : t("chat.webOff")}>
              <Icon name="globe" size={14} /><span className="chip-t">{p.webOn ? t("chat.webOn") : t("chat.webOff")}</span>
            </button>
            {p.left}
          </div>
          <div className="cr-right">
            {p.right}
            {p.busy ? (
              <button className="send stop" onClick={p.onStop} aria-label={t("chat.stop")} title={t("chat.stop")}><Icon name="stop" size={14} /></button>
            ) : (
              <button className="send" onClick={p.onSend} disabled={!p.value.trim() || p.sendDisabled} aria-label={t("chat.send")} title={t("chat.send")}><Icon name="send" size={16} strokeWidth={2.4} /></button>
            )}
          </div>
        </div>
      </div>
      <div className="composer-hint">{p.disabledReason ?? t("chat.private")}</div>
    </div>
  );
}
