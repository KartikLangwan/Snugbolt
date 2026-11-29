import { memo, useState } from "react";
import { Icon } from "../lib/icons";
import { renderMarkdown } from "../lib/markdown";
import { useSettings } from "../lib/settings";
import type { Source } from "../lib/types";
import { useT } from "../lib/useT";

export function UserMsg({ text }: { text: string }) {
  return <div className="msg-user">{text}</div>;
}

/** Assistant text rendered as markdown. Copy buttons inside code blocks are handled by delegation. */
export const AiMsg = memo(function AiMsg({ text, live, stats, onRetry }: { text: string; live?: boolean; stats?: { tps: number; tokens: number }; onRetry?: () => void }) {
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
            <span className="pill ok">{t("badge.local")}</span>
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
