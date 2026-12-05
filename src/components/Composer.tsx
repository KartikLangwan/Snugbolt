import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Key } from "../i18n";
import { Icon } from "../lib/icons";
import type { Attachment } from "../lib/attachments";
import type { Persona } from "../lib/instructions";
import { useSettings } from "../lib/settings";
import { Popover } from "./Popover";
import { ContextSlider } from "./ContextSlider";
import { useT } from "../lib/useT";

interface Props {
  value: string;
  onChange: (v: string) => void;
  onSend: () => void;
  onStop: () => void;
  /** While an answer is being written: put the message into the queue instead of sending it now. */
  onQueue?: () => void;
  busy: boolean;
  placeholder: string;
  webOn: boolean;
  onToggleWeb: () => void;
  left?: ReactNode;
  right?: ReactNode;
  disabledReason?: string;
  sendDisabled?: boolean;
  /** Change this number to move the cursor into the message box. */
  focusTick?: number;
  interpreterOn: boolean;
  onToggleInterpreter: () => void;
  /** The helper model (sub-agent): shown only when one is chosen in Settings. */
  helper?: { on: boolean; name: string; onToggle: () => void };
  browser?: { on: boolean; onToggle: () => void };
  thinking: string;
  onThinking: (m: "auto" | "on" | "off") => void;
  /** The loaded model has a thinking switch (shown only then). */
  canThink?: boolean;
  /** Fast / Balanced / Deep: shown when the loaded model has a thinking switch or an effort setting. */
  modes?: { value: "fast" | "balanced" | "deep" | "custom"; onPick: (m: "fast" | "balanced" | "deep") => void };
  /** Reasoning effort: shown only when the loaded model has the setting. */
  effort?: { value: string; onChange: (m: "auto" | "low" | "medium" | "high") => void };
  personas: Persona[];
  activePersona: string;
  onPersona: (id: string) => void;
  attachments: Attachment[];
  /** Pictures waiting to be sent (already shrunk and stored). */
  pictures: { name: string; url: string }[];
  onPictures: (files: File[]) => void;
  onRemovePicture: (i: number) => void;
  onAttach: () => void;
  onRemoveAttachment: (i: number) => void;
  /** Code mode: slash commands like /plan or /clear. */
  onSlash?: (id: string) => void;
  /** Include the Code-mode commands (/plan, /terminal, ...) in the / list. */
  slashCode?: boolean;
  /** How full the model's context window is (shown next to the hint). */
  ctx?: { used: number; total: number; exact: boolean; last?: { tokens: number; tps: number }; /** Size of the loaded model file (for the memory estimate in the size menu). */ modelBytes?: number; /** Free memory now, MB. */ freeMb?: number; /** Temperatures (shown next to the speed; red when the guard is slowing the model). */ temp?: { gpu_c: number | null; cpu_c: number | null; hot: string | null }; /** Restart the model with a bigger / smaller context window. */ onSet?: (n: number) => void };
  /** Code mode: `@` file mentions. */
  fileSearch?: (query: string) => Promise<string[]>;
}

interface Sug { kind: "slash" | "file"; items: { id: string; label: string; desc?: Key }[]; index: number; token: string }

// `code`: Code mode only; `chat`: Chat only; `arg`: takes text after it (choosing it fills in "/name " to type the rest).
const SLASH: { name: string; id: string; desc: Key; code?: boolean; chat?: boolean; arg?: boolean }[] = [
  { code: true, name: "plan", id: "plan", desc: "slash.plan" },
  { code: true, name: "ask", id: "ask", desc: "slash.ask" },
  { code: true, name: "accept", id: "accept_edits", desc: "slash.accept" },
  { code: true, name: "full", id: "full", desc: "slash.full" },
  { code: true, name: "restricted", id: "locked", desc: "slash.locked" },
  { code: true, name: "terminal", id: "terminal", desc: "slash.terminal" },
  { code: true, name: "files", id: "files", desc: "slash.files" },
  { code: true, name: "changes", id: "changes", desc: "slash.changes" },
  { code: true, name: "undo", id: "undo", desc: "slash.undo" },
  { name: "compact", id: "compact", desc: "slash.compact" },
  { name: "goal", id: "goal", desc: "slash.goal", arg: true },
  { name: "memory", id: "memory", desc: "slash.memory", arg: true },
  { name: "web", id: "web", desc: "slash.web" },
  { name: "think", id: "think", desc: "slash.think" },
  { name: "model", id: "model", desc: "slash.model" },
  { name: "context", id: "context", desc: "slash.context" },
  { name: "retry", id: "retry", desc: "slash.retry" },
  { name: "copy", id: "copy", desc: "slash.copy" },
  { name: "export", id: "export", desc: "slash.export" },
  { name: "agents", id: "agents", desc: "slash.agents" },
  { name: "browser", id: "browser", desc: "slash.browser" },
  { name: "new", id: "clear", desc: "slash.clear" },
  { name: "clear", id: "clear", desc: "slash.clear" },
  { name: "help", id: "help", desc: "slash.help" },
];
/** The commands of a mode, for /help and the shortcuts page. */
export const slashCommands = (code: boolean) => SLASH.filter((c) => (code ? !c.chat : !c.code));

/** Window sizes are powers of two: 8192 is "8k". */
const ctxK = (n: number) => `${Math.round(n / 1024)}k`;
const kfmt = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(n >= 10_000 ? 0 : 1)}k` : String(n));

/** How full the model's context window is: exact numbers from the engine when it reports them. Click it to change the size. */
function ContextMeter({ used, total, exact, last, modelBytes, freeMb, temp, onSet }: NonNullable<Props["ctx"]>) {
  const t = useT();
  const pct = Math.min(100, (used / Math.max(1, total)) * 100);
  const level = pct >= 85 ? "bad" : pct >= 60 ? "warn" : "ok";
  const body = (
    <>
      {temp && (temp.gpu_c ?? temp.cpu_c) != null && <span className={"mono cm-temp" + (temp.hot ? " hot" : "")} title={t("heat.title")} data-testid="temp-chip">{temp.gpu_c != null ? `GPU ${temp.gpu_c}°` : `CPU ${temp.cpu_c}°`}</span>}
      {last && last.tps > 0 && <span className="mono cm-speed">{last.tps.toFixed(1)} tok/s</span>}
      <span className="cm-ring" style={{ ["--p" as string]: `${pct}%` }} aria-hidden />
      {onSet && <span className="cm-label">{t("ctx.window")}</span>}
      <span className="mono">{exact ? "" : "~"}{kfmt(used)} / {ctxK(total)}</span>
      {pct >= 60 && <span className="cm-warn">{t("ctx.trimming")}</span>}
    </>
  );
  if (!onSet) return <span className={"ctx-meter " + level} title={t("ctx.help", { used: used.toLocaleString(), total: total.toLocaleString() })}>{body}</span>;
  return (
    <Popover up align="right" width={310} trigger={({ toggle }) => (
      <span className={"ctx-meter " + level} title={t("ctx.help", { used: used.toLocaleString(), total: total.toLocaleString() })}>
        <button className="ctx-btn" onClick={toggle} aria-haspopup="dialog" data-testid="ctx-meter">{body}<Icon name="chevronDown" size={12} /></button>
      </span>
    )}>
      {(close) => <CtxPopover total={total} modelBytes={modelBytes} freeMb={freeMb} onSet={(n) => { close(); onSet(n); }} />}
    </Popover>
  );
}

/** The slider popover: choose a size, then Apply (the model restarts with it; the chat stays). */
function CtxPopover({ total, modelBytes, freeMb, onSet }: { total: number; modelBytes?: number; freeMb?: number; onSet: (n: number) => void }) {
  const t = useT();
  const [draft, setDraft] = useState(total);
  return (
    <div className="menu ctx-pop" role="dialog" data-testid="ctx-menu">
      <div className="menu-head">{t("ctx.raise")}</div>
      <ContextSlider value={draft} onChange={setDraft} modelBytes={modelBytes} freeMb={freeMb} current={total} />
      <button className="btn-primary cs-apply" disabled={draft === total} onClick={() => onSet(draft)} data-testid="ctx-apply">{t("ctx.apply")}</button>
      <div className="menu-note">{t("ctx.raise.help")}</div>
    </div>
  );
}

export function Composer(p: Props) {
  const t = useT();
  const s = useSettings();
  const ta = useRef<HTMLTextAreaElement>(null);
  const [fileSug, setFileSug] = useState<Sug | null>(null);
  const [slashIdx, setSlashIdx] = useState(0);
  const reqRef = useRef(0);
  const picInput = useRef<HTMLInputElement>(null);
  const onPaste = (e: React.ClipboardEvent) => {
    const f = Array.from(e.clipboardData.files).filter((x) => x.type.startsWith("image/"));
    if (f.length) { e.preventDefault(); p.onPictures(f); }
  };

  // "/command" suggestions are computed on the spot, so Enter right after typing already works.
  const slashItems = useMemo(() => {
    const m = p.onSlash ? /^\/(\w*)$/.exec(p.value) : null;
    if (!m) return null;
    const items = slashCommands(!!p.slashCode).filter((c) => c.name.startsWith(m[1].toLowerCase())).map((c) => ({ id: c.arg ? "arg:" + c.name : c.id, label: "/" + c.name + (c.arg ? " …" : ""), desc: c.desc }));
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
    if (sug.kind === "slash" && it.id.startsWith("arg:")) p.onChange("/" + it.id.slice(4) + " "); // type the text after it
    else if (sug.kind === "slash") { p.onChange(""); p.onSlash?.(it.id); }
    else p.onChange(p.value.slice(0, p.value.length - sug.token.length) + "@" + it.id + " ");
    setFileSug(null);
    ta.current?.focus();
  };

  useEffect(() => { if (p.focusTick) ta.current?.focus(); }, [p.focusTick]);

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
      // "/goal" typed out in full + Enter runs it (an empty /goal removes the goal); otherwise Enter picks the suggestion.
      const full = sug.kind === "slash" && e.key === "Enter" && sug.items[sug.index]?.id === "arg:" + p.value.trim().slice(1).toLowerCase();
      if (!full && (e.key === "Enter" || e.key === "Tab")) { e.preventDefault(); accept(sug.index); return; }
      if (e.key === "Escape") { e.preventDefault(); closeSug(); return; }
    }
    if (e.key === "Escape" && p.busy) { e.preventDefault(); p.onStop(); return; } // Esc stops the answer, like Claude Code
    if (e.key !== "Enter") return;
    const send = s.enterSends ? !e.shiftKey : e.ctrlKey || e.metaKey;
    if (send) { e.preventDefault(); if (p.busy) { if (p.onQueue) p.onQueue(); } else if (!p.sendDisabled) p.onSend(); }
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
        {p.pictures.length > 0 && (
          <div className="pic-row">
            {p.pictures.map((x, i) => (
              <span key={x.name} className="pic-thumb"><img src={x.url} alt={t("pic.alt")} />
                <button className="pic-x" aria-label={t("attach.remove")} title={t("attach.remove")} onClick={() => p.onRemovePicture(i)}><Icon name="x" size={11} /></button></span>
            ))}
          </div>
        )}
        {p.attachments.length > 0 && (
          <div className="file-chips attach-row">
            {p.attachments.map((a, i) => (
              <span key={a.name + i} className="file-chip"><Icon name="file" size={13} />{a.name}<span className="muted">{Math.max(1, Math.round(a.text.length / 1000))}k{a.truncated ? ` · ${t("attach.cut")}` : ""}</span>
                <button className="chip-x" aria-label={t("attach.remove")} title={t("attach.remove")} onClick={() => p.onRemoveAttachment(i)}><Icon name="x" size={12} /></button></span>
            ))}
          </div>
        )}
        <textarea ref={ta} rows={1} value={p.value} placeholder={p.placeholder} aria-label={p.placeholder} onChange={(e) => p.onChange(e.target.value)} onKeyDown={onKey} onPaste={onPaste} />
        <input ref={picInput} type="file" accept="image/png,image/jpeg,image/webp,image/gif" multiple hidden data-testid="pic-input" onChange={(e) => { const f = Array.from(e.target.files ?? []); e.target.value = ""; if (f.length) p.onPictures(f); }} />
        <div className="composer-row">
          <div className="cr-left">
            <Popover up width={350} trigger={({ open, toggle }) => (
              <button className={"icon-btn" + (open ? " active" : "")} onClick={toggle} title={t("chat.attach")} aria-label={t("chat.attach")} aria-haspopup="menu"><Icon name="plus" /></button>
            )}>
              {(close) => (
                <div className="menu" role="menu">
                  <button className="menu-item" onClick={() => { close(); picInput.current?.click(); }}><Icon name="image" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.picture")}</div><div className="mi-sub">{t("tools.picture.help")}</div></div></button>
                  <button className="menu-item" onClick={() => { close(); p.onAttach(); }}><Icon name="paperclip" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.attach")}</div><div className="mi-sub">{t("tools.attach.help")}</div></div></button>
                  <div className="menu-sep" />
                  {(p.modes || p.canThink || p.effort) && <div className="menu-head" data-testid="menu-answer-head">{t("menu.answer")}</div>}
                  {p.modes && <div className="menu-item static stack" data-testid="mode-row"><Icon name="bolt" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.mode")}</div><div className="mi-sub">{t(`tools.mode.${p.modes.value}.help` as Key)}</div></div>
                    <div className="seg-mini" role="group" aria-label={t("tools.mode")}>
                      {(["fast", "balanced", "deep"] as const).map((m) => <button key={m} className={p.modes!.value === m ? "on" : ""} onClick={() => p.modes!.onPick(m)} data-testid={"mode-" + m}>{t(`tools.mode.${m}` as Key)}</button>)}
                    </div></div>}
                  {p.canThink && <div className="menu-item static stack" data-testid="think-row"><Icon name="bolt" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.thinking")}</div></div>
                    <div className="seg-mini" role="group" aria-label={t("tools.thinking")}>
                      {(["auto", "on", "off"] as const).map((m) => <button key={m} className={p.thinking === m ? "on" : ""} onClick={() => p.onThinking(m)}>{t(`tools.thinking.${m}` as Key)}</button>)}
                    </div></div>}
                  {p.effort && <div className="menu-item static stack" data-testid="effort-row"><Icon name="bolt" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.effort")}</div></div>
                    <div className="seg-mini" role="group" aria-label={t("tools.effort")}>
                      {(["auto", "low", "medium", "high"] as const).map((m) => <button key={m} className={p.effort!.value === m ? "on" : ""} onClick={() => p.effort!.onChange(m)}>{t(`tools.effort.${m}` as Key)}</button>)}
                    </div></div>}
                  <div className="menu-head" data-testid="menu-tools-head">{t("menu.tools")}</div>
                  <button className="menu-item" role="menuitemcheckbox" aria-checked={p.webOn} onClick={p.onToggleWeb}><Icon name="search" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.web")}</div></div><span className={"switch" + (p.webOn ? " on" : "")} /></button>
                  <button className="menu-item" role="menuitemcheckbox" aria-checked={p.interpreterOn} onClick={p.onToggleInterpreter}><Icon name="code" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.interpreter")}</div><div className="mi-sub">{t("tools.interpreter.help")}</div></div><span className={"switch" + (p.interpreterOn ? " on" : "")} /></button>
                  {p.browser && <button className="menu-item" role="menuitemcheckbox" aria-checked={p.browser.on} onClick={p.browser.onToggle} data-testid="menu-browser"><Icon name="browser" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.browser")}</div><div className="mi-sub">{t("tools.browser.help")}</div></div><span className={"switch" + (p.browser.on ? " on" : "")} /></button>}
                  {p.helper && <button className="menu-item" role="menuitemcheckbox" aria-checked={p.helper.on} onClick={p.helper.onToggle} data-testid="menu-helper"><Icon name="cpu" size={16} /><div className="mi-main"><div className="mi-title">{t("tools.helper")}</div><div className="mi-sub">{t("tools.helper.help", { name: p.helper.name })}</div></div><span className={"switch" + (p.helper.on ? " on" : "")} /></button>}
                  <div className="menu-item static"><Icon name="chat" size={16} /><div className="mi-main"><div className="mi-title">{t("persona.menu")}</div></div>
                    <select className="mini-select" value={p.activePersona} onChange={(e) => p.onPersona(e.target.value)} aria-label={t("persona.menu")}>
                      <option value="">{t("persona.none")}</option>
                      {p.personas.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
                    </select></div>
                </div>
              )}
            </Popover>
            {p.webOn && <button className="chip toggle-chip on icon-only" onClick={p.onToggleWeb} aria-pressed aria-label={t("chat.webOn")} title={t("chat.webOn")}><Icon name="search" size={14} /><span className="chip-t">{t("chat.webOn")}</span></button>}
            {p.helper?.on && <button className="chip toggle-chip on icon-only" onClick={p.helper.onToggle} aria-pressed aria-label={t("tools.helper")} title={t("tools.helper")}><Icon name="cpu" size={14} /><span className="chip-t">{t("chip.helper")}</span></button>}
            {p.browser?.on && <button className="chip toggle-chip on icon-only" onClick={p.browser.onToggle} aria-pressed aria-label={t("tools.browser")} title={t("tools.browser")}><Icon name="browser" size={14} /><span className="chip-t">{t("chip.browser")}</span></button>}
            {p.interpreterOn && <button className="chip toggle-chip on icon-only" onClick={p.onToggleInterpreter} aria-pressed aria-label={t("tools.interpreter")} title={t("tools.interpreter")}><Icon name="code" size={14} /><span className="chip-t">{t("chip.interpreter")}</span></button>}
            {p.activePersona && p.personas.some((x) => x.id === p.activePersona) && <button className="chip toggle-chip on" onClick={() => p.onPersona("")} title={t("persona.menu")}><Icon name="chat" size={14} /><span className="chip-t">{p.personas.find((x) => x.id === p.activePersona)?.name}</span><Icon name="x" size={12} /></button>}
            {p.canThink && p.thinking !== "auto" && <button className="chip toggle-chip on" onClick={() => p.onThinking("auto")} title={t("tools.thinking")}><Icon name="bolt" size={14} /><span className="chip-t">{p.thinking === "on" ? t("chip.think.on") : t("chip.think.off")}</span></button>}
            {p.left}
          </div>
          <div className="cr-right">
            {p.right}
            {p.busy ? (<>
              {p.onQueue && (p.value.trim() || p.attachments.length > 0 || p.pictures.length > 0) && <button className="send queue-btn" onClick={p.onQueue} aria-label={t("queue.add")} title={t("queue.add")} data-testid="queue-add"><Icon name="layers" size={16} /></button>}
              <button className="send stop" onClick={p.onStop} aria-label={t("chat.stop")} title={t("chat.stop") + " (Esc)"}><Icon name="stop" size={15} strokeWidth={0} /></button>
            </>) : (
              <button className="send" onClick={p.onSend} disabled={(!p.value.trim() && p.attachments.length === 0 && p.pictures.length === 0) || p.sendDisabled} aria-label={t("chat.send")} title={t("chat.send")}><Icon name="arrowUp" size={18} strokeWidth={2.6} /></button>
            )}
          </div>
        </div>
      </div>
      <div className="composer-foot">
        <span className="cf-hint">{p.disabledReason ?? t("chat.private")}</span>
        {p.ctx && <ContextMeter {...p.ctx} />}
      </div>
    </div>
  );
}
