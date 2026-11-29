import { memo, useEffect, useState } from "react";
import { Icon } from "../lib/icons";
import { splitAttachments } from "../lib/attachments";
import { splitImages } from "../lib/images";
import { backend } from "../lib/backend";
import { renderMarkdown } from "../lib/markdown";
import { useSettings } from "../lib/settings";
import type { Source } from "../lib/types";
import { useT } from "../lib/useT";

const picCache = new Map<string, string>();

function Picture({ name }: { name: string }) {
  const t = useT();
  const [url, setUrl] = useState<string | null>(picCache.get(name) ?? null);
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    if (url) return;
    let live = true;
    void backend.readImage(name).then((u) => { picCache.set(name, u); if (live) setUrl(u); }).catch(() => { if (live) setMissing(true); });
    return () => { live = false; };
  }, [name, url]);
  if (missing) return <span className="pic-missing">{t("pic.open")}?</span>;
  return url ? <img className="msg-pic" src={url} alt={t("pic.alt")} /> : <span className="msg-pic loading" />;
}

export function UserMsg({ text, onEdit }: { text: string; onEdit?: (newText: string) => void }) {
  const t = useT();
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
          <textarea className="edit-area" autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); save(); } if (e.key === "Escape") setEditing(false); }} aria-label={t("chat.edit")} />
          <div className="edit-actions"><button className="btn-primary sm" onClick={save}>{t("chat.edit.save")}</button><button className="btn sm" onClick={() => setEditing(false)}>{t("chat.edit.cancel")}</button></div>
        </>
      ) : (
        <>
          {body && <div>{body}</div>}
          {onEdit && <button className="edit-btn" onClick={() => { setDraft(body); setEditing(true); }} aria-label={t("chat.edit")} title={t("chat.edit")}><Icon name="edit" size={13} /></button>}
        </>
      )}
    </div>
  );
}

/** The model's reasoning, collapsed once it is done. */
export function ThinkBlock({ text, live }: { text: string; live?: boolean }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const show = live || open;
  return (
    <div className={"think" + (live ? " live" : "")}>
      <button className="think-head" onClick={() => !live && setOpen((o) => !o)} aria-expanded={show}>
        {live ? <span className="spin" /> : <Icon name={show ? "chevronDown" : "chevronRight"} size={13} />}
        <span>{live ? t("think.live") : t("think.done")}</span>
      </button>
      {show && <div className="think-body">{text}</div>}
    </div>
  );
}

/** Assistant text rendered as markdown. Copy buttons inside code blocks are handled by delegation. */
export const AiMsg = memo(function AiMsg({ text, live, stats, onRetry, origin }: { text: string; live?: boolean; stats?: { tps: number; tokens: number }; onRetry?: () => void; origin?: string }) {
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
  return (
    <div className="msg-ai">
      <img className="ai-avatar" src="/logo.png" alt="" />
      <div className="ai-body">
        <div className={"md" + (live ? " live" : "")} onClick={onClick} dangerouslySetInnerHTML={{ __html: renderMarkdown(text) }} />
        {!live && (
          <div className="msg-actions">
            {origin?.startsWith("cloud") ? <span className="pill blue" title={t("badge.cloud.help", { name: origin.slice(6) })}><Icon name="globe" size={12} />{t("badge.cloud")}{origin.length > 6 ? ` · ${origin.slice(6)}` : ""}</span> : <span className="pill ok">{t("badge.local")}</span>}
            <button className="link-btn" onClick={() => void copy(text, true)}><Icon name="copy" size={13} />{copied ? t("chat.copied") : t("chat.copy")}</button>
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
  return <div className="err-row"><Icon name="alert" size={16} /><div><b>{t("chat.error")}</b><div>{text}</div></div></div>;
}
