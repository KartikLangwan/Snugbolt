import { useMemo, useState } from "react";
import type { Chat } from "../lib/backend";
import { Icon } from "../lib/icons";
import { groupByDay } from "../lib/stream";
import type { Mode } from "../lib/types";
import { useT } from "../lib/useT";

interface Props {
  mode: Mode;
  chats: Chat[];
  activeId: number | null;
  engineRunning: boolean;
  engineModel: string | null;
  onMode: (m: Mode) => void;
  onNew: () => void;
  onOpen: (id: number) => void;
  onDelete: (id: number) => void;
  onRename: (id: number, title: string) => void;
  onSettings: () => void;
  onModels: () => void;
  onCollapse: () => void;
  update?: { version: string; onOpen: () => void } | null;
}

export function Sidebar(p: Props) {
  const t = useT();
  const [q, setQ] = useState("");
  const [editing, setEditing] = useState<number | null>(null);
  const [draft, setDraft] = useState("");

  const rows = useMemo(() => p.chats.filter((c) => c.mode === p.mode && c.title.toLowerCase().includes(q.trim().toLowerCase())), [p.chats, p.mode, q]);
  const groups = useMemo(() => groupByDay(rows), [rows]);
  const label = { today: t("nav.today"), yesterday: t("nav.yesterday"), earlier: t("nav.earlier") };

  const commit = () => { if (editing !== null && draft.trim()) p.onRename(editing, draft.trim()); setEditing(null); };

  return (
    <aside className="sidebar">
      <div className="sb-head">
        <div className="brand"><img src="/logo.png" alt="" /><b>snug<span>bolt</span></b></div>
        <button className="icon-btn" title={t("nav.collapse")} aria-label={t("nav.collapse")} onClick={p.onCollapse}><Icon name="sidebar" /></button>
      </div>

      <div className="modeswitch" role="tablist" aria-label="Mode">
        <button role="tab" aria-selected={p.mode === "chat"} className={p.mode === "chat" ? "on" : ""} onClick={() => p.onMode("chat")}><Icon name="chat" size={16} />{t("nav.chat")}</button>
        <button role="tab" aria-selected={p.mode === "code"} className={p.mode === "code" ? "on" : ""} onClick={() => p.onMode("code")}><Icon name="code" size={16} />{t("nav.code")}</button>
      </div>

      <button className="newchat" onClick={p.onNew}><Icon name="plus" size={16} />{p.mode === "code" ? t("nav.newSession") : t("nav.newChat")}</button>

      <label className="searchbox"><Icon name="search" size={15} /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("nav.searchChats")} aria-label={t("nav.searchChats")} /></label>

      <div className="chat-list">
        {rows.length === 0 && <div className="empty-note">{p.mode === "code" ? t("nav.noSessions") : t("nav.noChats")}</div>}
        {groups.map((g) => (
          <div key={g.key}>
            <div className="group-label">{label[g.key]}</div>
            {g.rows.map((c) => (
              <div key={c.id} className={"chat-item" + (c.id === p.activeId ? " active" : "")} onClick={() => p.onOpen(c.id)} onDoubleClick={() => { setEditing(c.id); setDraft(c.title); }}>
                {editing === c.id ? (
                  <input className="rename" autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} onBlur={commit} onKeyDown={(e) => { if (e.key === "Enter") commit(); if (e.key === "Escape") setEditing(null); }} onClick={(e) => e.stopPropagation()} />
                ) : (
                  <>
                    <span className="t">{c.title}</span>
                    <button className="x" aria-label={t("chat.delete")} title={t("chat.delete")} onClick={(e) => { e.stopPropagation(); p.onDelete(c.id); }}><Icon name="trash" size={14} /></button>
                  </>
                )}
              </div>
            ))}
          </div>
        ))}
      </div>

      {p.update && <button className="update-pill" onClick={p.update.onOpen}><Icon name="download" size={14} />{t("update.available", { v: p.update.version })}</button>}
      <div className="sb-foot">
        <button className="engine-chip" onClick={p.onModels} title={t("nav.models")}>
          <span className={"dot " + (p.engineRunning ? "on" : "off")} />
          <span className="et">{p.engineModel ?? t("status.stopped")}</span>
        </button>
        <button className="icon-btn" title={t("nav.models")} aria-label={t("nav.models")} onClick={p.onModels}><Icon name="cpu" /></button>
        <button className="icon-btn" title={t("nav.settings")} aria-label={t("nav.settings")} onClick={p.onSettings}><Icon name="settings" /></button>
      </div>
    </aside>
  );
}
