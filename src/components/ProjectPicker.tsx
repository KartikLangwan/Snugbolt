import { Icon } from "../lib/icons";
import { useT } from "../lib/useT";
import { Popover } from "./Popover";

/** "C:\\work\\my-app" -> "my-app" */
export const projectName = (p: string) => p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;

interface Props {
  /** The project this session works in ("" = none yet). */
  value: string;
  projects: string[];
  /** The session already has messages: picking another project starts a new session there. */
  locked: boolean;
  /** An older session (from before projects) that works in every added folder. */
  legacy?: boolean;
  onPick: (path: string) => void;
  onAdd: () => void;
  onRemove: (path: string) => void;
  onOpenFolder: (path: string) => void;
}

/** Code mode, next to the message box: which project the agent works in, and a quick switch to another one. */
export function ProjectPicker({ value, projects, locked, legacy, onPick, onAdd, onRemove, onOpenFolder }: Props) {
  const t = useT();
  const label = legacy ? t("project.all") : value ? projectName(value) : t("project.none");
  return (
    <Popover up width={340} trigger={({ open, toggle }) => (
      <button className={"chip project-chip" + (open ? " open" : "") + (!value && !legacy ? " warn" : "")} onClick={toggle} title={legacy ? t("project.allHelp") : value || t("project.none")} data-testid="project-chip">
        <Icon name="folder" size={14} /><span className="chip-t">{label}</span><Icon name="chevronDown" size={14} />
      </button>
    )}>
      {(close) => (
        <div className="menu" role="listbox" aria-label={t("project.title")}>
          <div className="menu-head"><Icon name="folder" size={13} />{t("project.title")}</div>
          {projects.length === 0 && <div className="menu-note">{t("project.empty")}</div>}
          {projects.map((p) => {
            const on = !legacy && p === value;
            return (
              <div key={p} className={"menu-item project-row" + (on ? " active" : "")} role="option" aria-selected={on}>
                <button className="pr-main" onClick={() => { close(); if (!on) onPick(p); }} title={locked && !on ? t("project.newSessionHelp") : p}>
                  <div className="mi-main"><div className="mi-title">{projectName(p)}</div><div className="mi-sub" title={p}>{p}</div></div>
                  {on ? <Icon name="check" size={16} /> : locked && <span className="pill tiny">{t("project.newSession")}</span>}
                </button>
                <button className="icon-btn sm" onClick={() => { close(); onOpenFolder(p); }} title={t("project.openFolder")} aria-label={t("project.openFolder")}><Icon name="folderOpen" size={13} /></button>
                <button className="icon-btn sm" onClick={() => { close(); onRemove(p); }} title={t("project.remove")} aria-label={t("project.remove")}><Icon name="x" size={13} /></button>
              </div>
            );
          })}
          <div className="menu-sep" />
          <button className="menu-item" onClick={() => { close(); onAdd(); }} data-testid="project-add"><Icon name="plus" size={16} /><span>{t("project.add")}</span></button>
        </div>
      )}
    </Popover>
  );
}
