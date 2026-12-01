import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Icon } from "../lib/icons";
import { splitAttachments } from "../lib/attachments";
import { splitImages } from "../lib/images";
import { backend } from "../lib/backend";
import { hideToolMarkup, renderMarkdown } from "../lib/markdown";
import { useSettings } from "../lib/settings";
import type { Source } from "../lib/types";
import { useT } from "../lib/useT";
import { localizeError } from "../lib/errors";

const picCache = new Map<string, string>();

/** A stored chat picture as a data URL (cached), or `missing`. */
export function usePicture(name: string): { url: string | null; missing: boolean } {
  const [url, setUrl] = useState<string | null>(picCache.get(name) ?? null);
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    if (url) return;
    let live = true;
    void backend.readImage(name).then((u) => { picCache.set(name, u); if (live) setUrl(u); }).catch(() => { if (live) setMissing(true); });
    return () => { live = false; };
  }, [name, url]);
  return { url, missing };
}

function Picture({ name }: { name: string }) {
  const t = useT();
  const { url, missing } = usePicture(name);
  if (missing) return <span className="pic-missing">{t("pic.open")}?</span>;
  return url ? <img className="msg-pic" src={url} alt={t("pic.alt")} /> : <span className="msg-pic loading" />;
}

export function UserMsg({ text, onEdit, onRestore }: { text: string; onEdit?: (newText: string) => void; /** Code mode: undo the file changes made after this message. */ onRestore?: () => void }) {
  const t = useT();
  const s = useSettings();
  const { text: t0, files } = splitAttachments(text);
  const { text: body, images } = splitImages(t0);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(body);
  const save = () => { const v = draft.trim(); if (v || files.length || images.length) { setEditing(false); onEdit?.(v); } };
  return (
    <div className={"msg-user" + (editing ? " editing" : "")}>
      {images.length > 0 && <div className="msg-pics">{images.map((n) => <Picture key={n} name={n} />)}</div>}
      {files.length > 0 && <div className="file-chips">{files.map((f, i) => <span key={i} className="file-chip"><Icon name="file" size={13} />{f.name}<span className="muted">{Math.max(1, Math.round(f.chars / 1000))}k</span></span>)}</div>}
      {editing ? (
        <>
          <textarea className="edit-area" autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => { if (e.nativeEvent.isComposing) return; const sendKey = s.enterSends ? !e.shiftKey : e.ctrlKey || e.metaKey; if (e.key === "Enter" && sendKey) { e.preventDefault(); save(); } if (e.key === "Escape") setEditing(false); }} aria-label={t("chat.edit")} />
          <div className="edit-actions"><button className="btn-primary sm" onClick={save}>{t("chat.edit.save")}</button><button className="btn sm" onClick={() => setEditing(false)}>{t("chat.edit.cancel")}</button></div>
        </>
      ) : (
        <>
          {body && <div>{body}</div>}
          {onEdit && <button className="edit-btn" onClick={() => { setDraft(body); setEditing(true); }} aria-label={t("chat.edit")} title={t("chat.edit")}><Icon name="edit" size={13} /></button>}
          {onRestore && <button className="edit-btn restore-btn" onClick={onRestore} aria-label={t("chat.restore")} title={t("chat.restore")} data-testid="restore-btn"><Icon name="refresh" size={13} /></button>}
        </>
      )}
    </div>
  );
}

/** Seconds since this component appeared, ticking while `on`. */
function useElapsed(on: boolean) {
  const [start] = useState(() => Date.now());
  const [now, setNow] = useState(start);
  useEffect(() => { if (!on) return; const id = setInterval(() => setNow(Date.now()), 250); return () => clearInterval(id); }, [on]);
  return Math.max(0, Math.round((now - start) / 1000));
}

/** Shown while the model reads the conversation, before its first word. */
export function Working() {
  const t = useT();
  const secs = useElapsed(true);
  return (
    <div className="working" role="status">
      <span className="orb" aria-hidden />
      <div><div className="shimmer">{t("think.reading")}{secs >= 2 ? ` · ${secs}s` : ""}</div><div className="made-by">{t("brand.madeBy")}</div></div>
    </div>
  );
}

/** The model's reasoning: streamed live (with a timer), then collapsed. */
export function ThinkBlock({ text, live }: { text: string; live?: boolean }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const secs = useElapsed(!!live);
  const show = live || open;
  // While the model thinks, the box follows the newest words (unless the reader scrolled up inside it).
  const body = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  useEffect(() => { const el = body.current; if (live && el && follow.current) el.scrollTop = el.scrollHeight; }, [text, live]);
  return (
    <div className={"think" + (live ? " live" : "")}>
      <button className="think-head" onClick={() => !live && setOpen((o) => !o)} aria-expanded={show}>
        {live ? <span className="orb sm" aria-hidden /> : <Icon name={show ? "chevronDown" : "chevronRight"} size={13} />}
        <span className={live ? "shimmer" : ""}>{live ? `${t("think.live")} · ${secs}s` : t("think.done")}</span>
      </button>
      {show && <div className="think-body" ref={body} onScroll={(e) => { const el = e.currentTarget; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24; }}>{text}</div>}
      {live && <div className="made-by">{t("brand.madeBy")}</div>}
    </div>
  );
}

/** Where finished blocks end: the last blank line that is not inside a code fence. */
export function stableSplit(text: string): number {
  let fence = false, cut = 0;
  const lines = text.split("\n");
  let pos = 0;
  for (let i = 0; i < lines.length - 1; i++) {
    const l = lines[i];
    if (/^\s*(```|~~~)/.test(l)) fence = !fence;
    pos += l.length + 1;
    if (!fence && l.trim() === "" && i > 0) cut = pos;
  }
  return cut;
}

/** While an answer streams, finished paragraphs are drawn once; only the paragraph being written is redrawn. */
function LiveMarkdown({ text, copy, onClick }: { text: string; copy: string; onClick: (e: React.MouseEvent<HTMLDivElement>) => void }) {
  const cut = stableSplit(text);
  const head = text.slice(0, cut);
  const headHtml = useMemo(() => (head ? renderMarkdown(head, { copy }) : ""), [head, copy]);
  return (
    <div className="md live" onClick={onClick}>
      {headHtml && <div className="md-part" dangerouslySetInnerHTML={{ __html: headHtml }} />}
      <div className="md-part" dangerouslySetInnerHTML={{ __html: renderMarkdown(text.slice(cut), { copy }) }} />
    </div>
  );
}

/** Assistant text rendered as markdown. Copy buttons inside code blocks are handled by delegation. */
export const AiMsg = memo(function AiMsg({ text, live, stats, onRetry, onContinue, origin }: { text: string; live?: boolean; stats?: { tps: number; tokens: number; truncated?: boolean }; onRetry?: () => void; onContinue?: () => void; origin?: string }) {
  const t = useT();
  const s = useSettings();
  const [copied, setCopied] = useState(false);
  const copy = async (v: string, flag = false) => {
    try { await navigator.clipboard.writeText(v); if (flag) { setCopied(true); setTimeout(() => setCopied(false), 1200); } } catch { /* clipboard unavailable */ }
  };
  const onClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const b = (e.target as HTMLElement).closest("button[data-copy]");
    if (!b) return;
    const code = b.closest(".codeblock")?.querySelector("code")?.textContent ?? "";
    void copy(code);
    b.textContent = t("chat.copied");
    setTimeout(() => { b.textContent = t("chat.copy"); }, 1200);
  };
  // A tool call the model wrote as text is run by the app and shown as a tool card, not as an answer.
  if (!hideToolMarkup(text).trim()) return null;
  return (
    <div className="msg-ai">
      <img className="ai-avatar" src="/logo.png" alt="" />
      <div className="ai-body">
        {live ? <LiveMarkdown text={text} copy={t("chat.copy")} onClick={onClick} /> : <div className="md" onClick={onClick} dangerouslySetInnerHTML={{ __html: renderMarkdown(text, { copy: t("chat.copy") }) }} />}
        {!live && (
          <div className="msg-actions">
            {origin?.startsWith("cloud") ? <span className="pill blue" title={t("badge.cloud.help", { name: origin.slice(6) })}><Icon name="globe" size={12} />{t("badge.cloud")}{origin.length > 6 ? ` · ${origin.slice(6)}` : ""}</span>
              : origin?.startsWith("lan:") ? <span className="pill ok" title={t("badge.lan.help", { name: origin.slice(4) })}>{t("badge.local")} · {origin.slice(4)}</span>
              : <span className="pill ok">{t("badge.local")}</span>}
            <button className="link-btn" onClick={() => void copy(text, true)}><Icon name="copy" size={13} />{copied ? t("chat.copied") : t("chat.copy")}</button>
            {onContinue && <button className="link-btn" onClick={onContinue} title={t("chat.continue.help")}><Icon name="chevronRight" size={13} />{t("chat.continue")}</button>}
            {onRetry && <button className="link-btn" onClick={onRetry}><Icon name="refresh" size={13} />{t("chat.retry")}</button>}
            {s.showTps && stats && stats.tps > 0 && <span className="muted">{t("chat.tps", { tps: stats.tps.toFixed(1) })}</span>}
          </div>
        )}
      </div>
    </div>
  );
});

export function SourcesRow({ items }: { items: Source[] }) {
  const t = useT();
  return (
    <div className="sources">
      {items.slice(0, 6).map((s, i) => {
        let host = "";
        try { host = new URL(s.url).hostname.replace(/^www\./, ""); } catch { host = s.url; }
        return <a key={s.url} className="source-chip" href={s.url} target="_blank" rel="noopener noreferrer" title={s.title}><span className="n">{i + 1}</span><span className="h">{host}</span><span className="muted">{t("chat.source")}</span></a>;
      })}
    </div>
  );
}

export function ErrorRow({ text }: { text: string }) {
  const t = useT();
  return <div className="err-row"><Icon name="alert" size={16} /><div><b>{t("chat.error")}</b><div>{localizeError(text, t)}</div></div></div>;
}

/** A status line from the app itself, e.g. "Retrying (2/3): empty reply". */
export function NoticeRow({ text }: { text: string }) {
  const t = useT();
  const m = /^retry:(\d+)\/(\d+):(.*)$/.exec(text);
  const c = /^compacted:(\d+)$/.exec(text);
  const f = /^compact-failed:([\s\S]*)$/.exec(text);
  const body = m ? t("chat.retrying", { n: m[1], max: m[2], reason: m[3] }) : c ? t("compact.done", { n: c[1] }) : f ? t("compact.failed", { reason: f[1] }) : text === "compacted-stored" ? t("compact.stored") : text;
  return <div className={"notice-row muted" + (c || text === "compacted-stored" ? " compact-note" : "")} role="status" data-testid={c || text === "compacted-stored" ? "compact-note" : undefined}><Icon name={c || text === "compacted-stored" ? "layers" : "refresh"} size={13} /> {body}</div>;
}

/** The chat was compacted: the main model now starts from this summary. Click to read it. */
export function SummaryCard({ text, count }: { text: string; count?: number }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  return (
    <div className={"summary-card" + (open ? " open" : "")} data-testid="compact-note">
      <button className="sc-head" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        <Icon name="layers" size={14} /><b>{t("compact.title")}</b>
        <span className="muted">{count ? t("compact.count", { n: count }) : t("compact.stored")}</span>
        <Icon name={open ? "chevronDown" : "chevronRight"} size={13} />
      </button>
      {open && <div className="sc-body">{text}</div>}
    </div>
  );
}
