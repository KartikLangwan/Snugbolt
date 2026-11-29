import type { Chat } from "../lib/backend";
import { useT } from "../lib/useT";
import type { View } from "../App";

interface Props {
  chats: Chat[];
  activeId: number | null;
  view: View;
  onNew: () => void;
  onView: (v: View) => void;
  onOpen: (id: number) => void;
  onDelete: (id: number) => void;
}

export function Sidebar({ chats, activeId, view, onNew, onView, onOpen, onDelete }: Props) {
  const t = useT();
  return (
    <aside className="sidebar">
      <div className="brand">
        <img src="/logo.png" alt="" />
        <b>snug<span>bolt</span></b>
      </div>
      <button className="btn-primary" onClick={onNew}>+ {t("nav.newChat")}</button>
      <div className="section-label">{t("nav.recent")}</div>
      <div className="chat-list">
        {chats.length === 0 && <div className="empty-note">{t("nav.noChats")}</div>}
        {chats.map((c) => (
          <button key={c.id} className={"chat-item" + (c.id === activeId && (view === "chat" || view === "code") ? " active" : "")} onClick={() => onOpen(c.id)}>
            <span className="t">{c.title}</span>
            <span className="x" role="button" aria-label={t("chat.delete")} onClick={(e) => { e.stopPropagation(); onDelete(c.id); }}>✕</span>
          </button>
        ))}
      </div>
      <div className="rail">
        <button className={"rail-btn" + (view === "models" ? " active" : "")} onClick={() => onView("models")}>▦ {t("nav.models")}</button>
        <button className={"rail-btn" + (view === "settings" ? " active" : "")} onClick={() => onView("settings")}>⚙ {t("nav.settings")}</button>
        <div style={{ padding: "8px 10px" }}><span className="pill ok">{t("status.offlineReady")}</span></div>
      </div>
    </aside>
  );
}
