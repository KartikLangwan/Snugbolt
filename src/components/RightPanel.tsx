import { useCallback, useEffect, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import type { FileChange } from "../lib/stream";
import type { DiffLine, Entry, GitStatus } from "../lib/types";
import { useT } from "../lib/useT";
import { FileActions } from "./FileActions";
import { BrowserPanel } from "./BrowserPanel";
import { useSettings } from "../lib/settings";
import { Terminal, type AgentRun } from "./Terminal";

export type PanelTab = "files" | "changes" | "terminal" | "browser";

function Tree({ root, rel, depth }: { root: string; rel: string; depth: number }) {
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [open, setOpen] = useState<Record<string, boolean>>({});
  useEffect(() => { void backend.workspaceDir(root, rel).then(setEntries).catch(() => setEntries([])); }, [root, rel]);
  if (!entries) return null;
  return (
    <ul className="tree" style={{ paddingLeft: depth ? 12 : 0 }}>
      {entries.map((e) => (
        <li key={e.path}>
          <button className="tree-row" onClick={() => e.is_dir && setOpen((o) => ({ ...o, [e.path]: !o[e.path] }))}>
            {e.is_dir ? <Icon name={open[e.path] ? "chevronDown" : "chevronRight"} size={13} /> : <span style={{ width: 13 }} />}
            <Icon name={e.is_dir ? "folder" : "file"} size={14} /><span className="tn">{e.name}</span>
          </button>
          {e.is_dir && open[e.path] && <Tree root={root} rel={e.path} depth={depth + 1} />}
        </li>
      ))}
    </ul>
  );
}

function GitSection({ root, refreshKey }: { root: string; refreshKey: number }) {
  const t = useT();
  const [st, setSt] = useState<GitStatus | null>(null);
  const [openFile, setOpenFile] = useState<string | null>(null);
  const [diff, setDiff] = useState<DiffLine[]>([]);
  const load = useCallback(() => { void backend.gitStatus(root).then(setSt).catch(() => setSt({ is_repo: false, branch: "", files: [] })); }, [root]);
  useEffect(load, [load, refreshKey]);

  const toggle = async (path: string, untracked: boolean) => {
    if (openFile === path) { setOpenFile(null); return; }
    setOpenFile(path);
    setDiff([]);
    try { setDiff(await backend.gitDiff(root, path, untracked)); } catch { setDiff([]); }
  };

  if (!st) return null;
  if (!st.is_repo) return <div className="empty-note">{t("changes.noRepo")}</div>;
  return (
    <div>
      <div className="git-head"><Icon name="code" size={14} /><b>{st.branch}</b><button className="icon-btn" onClick={load} title={t("changes.refresh")} aria-label={t("changes.refresh")}><Icon name="refresh" size={14} /></button></div>
      {st.files.length === 0 && <div className="empty-note">{t("changes.clean")}</div>}
      {st.files.map((f) => (
        <div key={f.path}>
          <div className="change-row btn-row">
            <button className="change-main" onClick={() => void toggle(f.path, f.status === "??")}>
              <span className={"gs " + (f.status === "??" ? "u" : f.status.toLowerCase())}>{f.status === "??" ? "U" : f.status}</span><span className="tn" title={f.path}>{f.path}</span>
            </button>
            <FileActions path={f.path} root={root} />
          </div>
          {openFile === f.path && <div className="diff small">{diff.map((l, i) => <div key={i} className={"dl " + l.kind}><span className="sign">{l.kind === "add" ? "+" : l.kind === "del" ? "−" : " "}</span><span className="tx">{l.text || " "}</span></div>)}</div>}
        </div>
      ))}
    </div>
  );
}

interface Props {
  /** Goes up each time the AI finishes a browser step: the panel shows the new page at once. */
  browserTick?: number;
  roots: string[];
  changes: FileChange[];
  refreshKey: number;
  tab: PanelTab;
  onTab: (t: PanelTab) => void;
  agentRuns: AgentRun[];
  cmdTimeout: number;
  /** Undo every edit of this session, newest first. */
  onUndoAll?: () => void;
  /** Chat mode: only the browser tab (the other tabs belong to a project). */
  browserOnly?: boolean;
}

export function RightPanel({ roots, changes, refreshKey, tab, onTab, agentRuns, cmdTimeout, onUndoAll, browserOnly, browserTick = 0 }: Props) {
  const t = useT();
  const s = useSettings();
  const [sure, setSure] = useState(false);
  useEffect(() => { if (!sure) return; const id = setTimeout(() => setSure(false), 4000); return () => clearTimeout(id); }, [sure]);
  const primary = roots[0] ?? null;
  return (
    <aside className="rightpanel">
      <div className="rp-tabs" role="tablist">
        {!browserOnly && <button role="tab" aria-selected={tab === "files"} className={tab === "files" ? "on" : ""} onClick={() => onTab("files")}>{t("code.files")}</button>}
        {!browserOnly && <button role="tab" aria-selected={tab === "changes"} className={tab === "changes" ? "on" : ""} onClick={() => onTab("changes")}>{t("code.changes")}{changes.length > 0 && <span className="count">{changes.length}</span>}</button>}
        {!browserOnly && <button role="tab" aria-selected={tab === "terminal"} className={tab === "terminal" ? "on" : ""} onClick={() => onTab("terminal")}><Icon name="terminal" size={14} />{t("code.terminal")}</button>}
        <button role="tab" aria-selected={tab === "browser"} className={tab === "browser" ? "on" : ""} onClick={() => onTab("browser")} data-testid="tab-browser"><Icon name="browser" size={14} />{t("browser.title")}{s.aiBrowser ? null : <span className="count off">{t("browser.offBadge")}</span>}</button>
      </div>
      <div className={"rp-body" + (tab === "terminal" || tab === "browser" ? " flush" : "")}>
        {tab === "browser" && <BrowserPanel active tick={browserTick} />}
        {tab === "files" && !browserOnly && (roots.length === 0 ? <div className="empty-note">{t("code.noFiles")}</div> : roots.map((r) => (
          <div key={r + refreshKey}>
            <div className="rp-root"><Icon name="folderOpen" size={14} /><span>{r.split(/[\\/]/).pop()}</span></div>
            <Tree root={r} rel="." depth={0} />
          </div>
        )))}
        {tab === "changes" && !browserOnly && (
          <>
            <div className="rp-sub">{t("changes.session")}</div>
            {changes.length === 0 ? <div className="empty-note">{t("code.noChanges")}</div> : changes.map((c) => (
              <div key={c.path}><div className="change-row"><Icon name="file" size={14} /><span className="tn" title={c.path}>{c.path}</span><span className="add">+{c.added}</span><span className="del">−{c.removed}</span><FileActions path={c.path} /></div></div>
            ))}
            {changes.length > 0 && onUndoAll && <button className={"btn sm" + (sure ? " danger" : "")} style={{ margin: "8px 0" }} onClick={() => { if (sure) { setSure(false); onUndoAll(); } else setSure(true); }}><Icon name="refresh" size={13} />{sure ? t("changes.undoAll.sure") : t("changes.undoAll")}</button>}
            {primary && (<><div className="rp-sub">{t("changes.git")}</div><GitSection root={primary} refreshKey={refreshKey} /></>)}
          </>
        )}
        {/* The terminal stays mounted so its history survives tab switches. */}
        <div style={{ display: tab === "terminal" ? "block" : "none", height: "100%" }}><Terminal root={primary} agentRuns={agentRuns} timeoutSecs={cmdTimeout} /></div>
      </div>
    </aside>
  );
}
