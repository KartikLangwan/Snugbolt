import { useEffect, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import type { FileChange } from "../lib/stream";
import type { Entry } from "../lib/types";
import { useT } from "../lib/useT";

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

export function RightPanel({ roots, changes, refreshKey }: { roots: string[]; changes: FileChange[]; refreshKey: number }) {
  const t = useT();
  const [tab, setTab] = useState<"files" | "changes">("files");
  return (
    <aside className="rightpanel">
      <div className="rp-tabs" role="tablist">
        <button role="tab" aria-selected={tab === "files"} className={tab === "files" ? "on" : ""} onClick={() => setTab("files")}>{t("code.files")}</button>
        <button role="tab" aria-selected={tab === "changes"} className={tab === "changes" ? "on" : ""} onClick={() => setTab("changes")}>{t("code.changes")}{changes.length > 0 && <span className="count">{changes.length}</span>}</button>
      </div>
      <div className="rp-body">
        {tab === "files" && (roots.length === 0 ? <div className="empty-note">{t("code.noFiles")}</div> : roots.map((r) => (
          <div key={r + refreshKey}>
            <div className="rp-root"><Icon name="folderOpen" size={14} /><span>{r.split(/[\\/]/).pop()}</span></div>
            <Tree root={r} rel="." depth={0} />
          </div>
        )))}
        {tab === "changes" && (changes.length === 0 ? <div className="empty-note">{t("code.noChanges")}</div> : changes.map((c) => (
          <div key={c.path} className="change-row"><Icon name="file" size={14} /><span className="tn">{c.path}</span><span className="add">+{c.added}</span><span className="del">−{c.removed}</span></div>
        )))}
      </div>
    </aside>
  );
}
