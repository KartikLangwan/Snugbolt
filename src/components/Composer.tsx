import { useEffect, useRef, type ReactNode } from "react";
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
}

export function Composer(p: Props) {
  const t = useT();
  const s = useSettings();
  const ta = useRef<HTMLTextAreaElement>(null);

  // Auto-grow up to a limit.
  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 180) + "px";
  }, [p.value]);

  const onKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
    const send = s.enterSends ? !e.shiftKey : e.ctrlKey || e.metaKey;
    if (send) { e.preventDefault(); if (!p.busy && !p.sendDisabled) p.onSend(); }
  };

  return (
    <div className="composer">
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
