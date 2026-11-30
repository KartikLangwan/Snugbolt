import { useEffect, useMemo, useState } from "react";
import { backend, type Chat } from "../lib/backend";
import { Icon } from "../lib/icons";
import { prettyModel } from "./ModelPicker";
import { groupByDay } from "../lib/stream";
import type { Mode, SearchHit } from "../lib/types";
import { useT } from "../lib/useT";
import { projectName } from "./ProjectPicker";
import { AppMenu, type MenuGroup } from "./AppMenu";

interface Props {
  mode: Mode;
  chats: Chat[];
  activeId: number | null;
  engineRunning: boolean;
  engineModel: string | null;
  onMode: (m: Mode) => void;
  onNew: () => void;
  onOpen: (id: number, mode?: Mode) => void;
  onPin: (id: number, pinned: boolean) => void;
  onDelete: (id: number) => void;
  onRename: (id: number, title: string) => void;
  onSettings: () => void;
  onModels: () => void;
  onCollapse: () => void;
  update?: { version: string; onOpen: () => void } | null;
  /** Chats that are writing an answer right now (maybe in the background). */
  busyChats?: number[];
  /** Opened in a browser: Code mode and model management stay in the desktop app. */
  web?: boolean;
  /** Code mode: the added project folders and the one new sessions start in. */
  projects?: string[];
  activeProject?: string;
  /** Select a project and start a new session in it. */
  onPickProject?: (path: string) => void;
  onAddProject?: () => void;
  /** Delete a project and its sessions (asks first; files on disk stay). */
  onRemoveProject?: (path: string) => void;
  /** The app menu (☰): File, Edit, View, Go, Help. */
  menu?: MenuGroup[];
}

export function Sidebar(p: Props) {
  const t = useT();
  const [q, setQ] = useState("");
  const [editing, setEditing] = useState<number | null>(null);
  const [draft, setDraft] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  // Delete needs a second click within a few seconds, so one slip of the mouse never loses a chat.
  const [confirmDel, setConfirmDel] = useState<number | null>(null);
  useEffect(() => { if (confirmDel === null) return; const id = setTimeout(() => setConfirmDel(null), 3500); return () => clearTimeout(id); }, [confirmDel]);

  const rows = useMemo(() => p.chats.filter((c) => c.mode === p.mode && c.title.toLowerCase().includes(q.trim().toLowerCase())), [p.chats, p.mode, q]);
  const pinned = useMemo(() => rows.filter((c) => c.pinned), [rows]);
  const groups = useMemo(() => groupByDay(rows.filter((c) => !c.pinned)), [rows]);

  // Search inside chat text too (not only titles), a moment after typing stops.
  useEffect(() => {
    if (q.trim().length < 2) { setHits([]); return; }
    let live = true;
    const timer = setTimeout(() => { void backend.searchChats(q).then((h) => { if (live) setHits(h); }).catch(() => {}); }, 200);
    return () => { live = false; clearTimeout(timer); };
  }, [q]);
  const label = { today: t("nav.today"), yesterday: t("nav.yesterday"), earlier: t("nav.earlier") };
  // Code mode: sessions live under their project. Sessions from before projects (or of a removed folder) are listed apart.
  const projects = p.projects ?? [];
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const byProject = useMemo(() => {
    const m = new Map<string, Chat[]>(projects.map((x) => [x, []]));
    const other: Chat[] = [];
    for (const c of rows) { const list = c.project ? m.get(c.project) : undefined; if (list) list.push(c); else other.push(c); }
    return { m, other };
  }, [rows, projects]);
  const searching = q.trim().length > 0;
  // Text matches, minus chats already listed by their title.
  const extraHits = useMemo(() => hits.filter((h) => !rows.some((r) => r.id === h.chat_id)), [hits, rows]);

  const renderItem = (c: Chat) => (
    <div key={c.id} className={"chat-item" + (c.id === p.activeId ? " active" : "") + (confirmDel === c.id ? " confirming" : "")} onClick={() => p.onOpen(c.id)} onDoubleClick={() => { setEditing(c.id); setDraft(c.title); }}>
      {editing === c.id ? (
        <input className="rename" autoFocus value={draft} onChange={(e) => setDraft(e.target.value)} onBlur={commit} maxLength={120} onKeyDown={(e) => { if (e.key === "Enter") commit(); if (e.key === "Escape") setEditing(null); }} onClick={(e) => e.stopPropagation()} />
      ) : (
        <>
          {c.pinned && <span className="pin-mark"><Icon name="pin" size={12} /></span>}
          {p.busyChats?.includes(c.id) && <span className="busy-dots" role="status" title={t("nav.answering")} aria-label={t("nav.answering")}><i /><i /><i /></span>}
          <span className="t">{c.title}</span>
          <button className="x" aria-label={c.pinned ? t("nav.unpin") : t("nav.pin")} title={c.pinned ? t("nav.unpin") : t("nav.pin")} onClick={(e) => { e.stopPropagation(); p.onPin(c.id, !c.pinned); }}><Icon name="pin" size={14} /></button>
          <button className="x" aria-label={t("chat.rename")} title={t("chat.rename")} onClick={(e) => { e.stopPropagation(); setEditing(c.id); setDraft(c.title); }}><Icon name="edit" size={14} /></button>
          {confirmDel === c.id
            ? <button className="x confirm" aria-label={t("chat.deleteConfirm")} onClick={(e) => { e.stopPropagation(); setConfirmDel(null); p.onDelete(c.id); }}>{t("chat.deleteConfirm")}</button>
            : <button className="x" aria-label={t("chat.delete")} title={t("chat.delete")} onClick={(e) => { e.stopPropagation(); setConfirmDel(c.id); }}><Icon name="trash" size={14} /></button>}
        </>
      )}
    </div>
  );

  const commit = () => { if (editing !== null && draft.trim()) p.onRename(editing, draft.trim()); setEditing(null); };

  return (
    <aside className="sidebar">
      <div className="sb-head">
        {p.menu && <AppMenu groups={p.menu} />}
        <div className="brand"><img src="/logo.png" alt="" /><b>snug<span>bolt</span></b></div>
        <button className="icon-btn" title={t("nav.collapse")} aria-label={t("nav.collapse")} onClick={p.onCollapse}><Icon name="sidebar" /></button>
      </div>

      <div className="modeswitch" role="tablist" aria-label="Mode">
        <button role="tab" aria-selected={p.mode === "chat"} className={p.mode === "chat" ? "on" : ""} onClick={() => p.onMode("chat")}><Icon name="chat" size={16} />{t("nav.chat")}</button>
        <button role="tab" aria-selected={p.mode === "code"} className={p.mode === "code" ? "on" : ""} disabled={p.web} title={p.web ? t("web.desktopOnly") : undefined} onClick={() => p.onMode("code")}><Icon name="code" size={16} />{t("nav.code")}</button>
      </div>

      <button className="newchat" onClick={p.onNew}><Icon name="plus" size={16} />{p.mode === "code" ? t("nav.newSession") : t("nav.newChat")}</button>

      <label className="searchbox"><Icon name="search" size={15} /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder={p.mode === "code" ? t("nav.searchSessions") : t("nav.searchChats")} aria-label={p.mode === "code" ? t("nav.searchSessions") : t("nav.searchChats")} /></label>

      <div className="chat-list">
        {p.mode === "code" && (
          <div className="projects" data-testid="projects">
            <div className="group-label proj-label">{t("project.title")}<button className="icon-btn sm" onClick={p.onAddProject} title={t("project.add")} aria-label={t("project.add")} data-testid="sb-add-project"><Icon name="plus" size={14} /></button></div>
            {projects.length === 0 && <button className="proj-empty" onClick={p.onAddProject}><Icon name="folder" size={15} /><span>{t("project.empty")}</span></button>}
            {projects.map((x) => {
              const list = byProject.m.get(x) ?? [];
              if (searching && list.length === 0) return null;
              const open = searching || !folded[x];
              const on = x === p.activeProject;
              return (
                <div key={x} className={"proj" + (on ? " on" : "")}>
                  <div className="proj-row" onClick={() => p.onPickProject?.(x)} title={x} data-testid="project-row">
                    <button className="proj-fold" onClick={(e) => { e.stopPropagation(); setFolded((f) => ({ ...f, [x]: open })); }} aria-label={open ? t("project.collapse") : t("project.expand")} aria-expanded={open}><Icon name={open ? "chevronDown" : "chevronRight"} size={13} /></button>
                    <Icon name={on ? "folderOpen" : "folder"} size={15} />
                    <span className="t">{projectName(x)}</span>
                    {list.length > 0 && <span className="muted n">{list.length}</span>}
                    <button className="x" onClick={(e) => { e.stopPropagation(); p.onPickProject?.(x); }} title={t("project.newIn")} aria-label={t("project.newIn")}><Icon name="plus" size={14} /></button>
                    <button className="x del" onClick={(e) => { e.stopPropagation(); p.onRemoveProject?.(x); }} title={t("project.remove")} aria-label={t("project.remove")} data-testid="project-delete"><Icon name="trash" size={14} /></button>
                  </div>
                  {open && <div className="proj-sessions">{list.length === 0 ? <div className="empty-note sm">{t("project.noSessions")}</div> : list.map((c) => renderItem(c))}</div>}
                </div>
              );
            })}
            {byProject.other.length > 0 && (
              <div className="proj older">
                <div className="group-label">{t("project.older")}</div>
                {byProject.other.map((c) => renderItem(c))}
              </div>
            )}
          </div>
        )}
        {p.mode !== "code" && rows.length === 0 && <div className="empty-note">{t("nav.noChats")}</div>}
        {p.mode !== "code" && pinned.length > 0 && (
          <div>
            <div className="group-label">{t("nav.pinned")}</div>
            {pinned.map((c) => renderItem(c))}
          </div>
        )}
        {p.mode !== "code" && groups.map((g) => (
          <div key={g.key}>
            <div className="group-label">{label[g.key]}</div>
            {g.rows.map((c) => renderItem(c))}
          </div>
        ))}
        {extraHits.length > 0 && (
          <div>
            <div className="group-label">{t("nav.searchHits")}</div>
            {extraHits.map((h) => (
              <button key={h.chat_id} className="hit" onClick={() => p.onOpen(h.chat_id, h.mode === "code" ? "code" : "chat")}>
                <span className="t">{h.title}</span><span className="muted sn">{h.snippet}</span>
              </button>
            ))}
          </div>
        )}
      </div>

      {p.update && <button className="update-pill" onClick={p.update.onOpen}><Icon name="download" size={14} />{t("update.available", { v: p.update.version })}</button>}
      <div className="sb-foot">
        <button className="engine-chip" onClick={p.web ? undefined : p.onModels} title={t("nav.models")}>
          <span className={"dot " + (p.engineRunning ? "on" : "off")} />
          <span className="et" title={p.engineModel ?? undefined}>{p.engineModel ? prettyModel(p.engineModel) : t("status.stopped")}</span>
        </button>
        {!p.web && <button className="icon-btn" title={t("nav.models")} aria-label={t("nav.models")} onClick={p.onModels}><Icon name="cpu" /></button>}
        <button className="icon-btn" title={t("nav.settings")} aria-label={t("nav.settings")} onClick={p.onSettings}><Icon name="settings" /></button>
      </div>
    </aside>
  );
}
