import { useEffect, useRef, useState } from "react";
import { Icon, type IconName } from "../lib/icons";
import { useT } from "../lib/useT";

/** One entry of the app menu: an action, a submenu, or a line between groups. */
export type MenuEntry =
  | { label: string; icon?: IconName; shortcut?: string; checked?: boolean; disabled?: boolean; run: () => void }
  | { label: string; icon?: IconName; sub: MenuEntry[] }
  | "sep";

export interface MenuGroup { id: string; label: string; items: MenuEntry[] }

/** The app menu behind the ☰ button (File, Edit, View, Go, Help), like a desktop app's menu bar. Hover or click a group to see
 *  its items; Esc or a click outside closes it. Items keep the focus where it was, so Edit > Copy works on the selected text. */
export function AppMenu({ groups }: { groups: MenuGroup[] }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [group, setGroup] = useState<string | null>(null);
  const [sub, setSub] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => { if (ref.current && !ref.current.contains(e.target as Node)) close(); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); close(); } };
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", key, true);
    return () => { document.removeEventListener("mousedown", down); document.removeEventListener("keydown", key, true); };
  }, [open]);
  const close = () => { setOpen(false); setGroup(null); setSub(null); };
  // Moving the mouse diagonally towards an open submenu crosses other items: switch only after a short pause there,
  // and cancel the switch when the mouse reaches the open menu.
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const later = (f: () => void) => { clearTimeout(timer.current); timer.current = setTimeout(f, 220); };
  const cancel = () => clearTimeout(timer.current);
  useEffect(() => () => clearTimeout(timer.current), []);
  const keep = (e: React.MouseEvent) => e.preventDefault(); // do not take the focus away from the text box

  const list = (items: MenuEntry[], level: number) => (
    <div className={"am-list" + (level > 1 ? " am-sub" : "")} role="menu" onMouseEnter={cancel}>
      {items.map((it, i) => {
        if (it === "sep") return <div key={"s" + i} className="am-sep" role="separator" />;
        if ("sub" in it) {
          const on = sub === it.label;
          return (
            <div key={it.label} className={"am-item has-sub" + (on ? " on" : "")} role="menuitem" aria-haspopup="menu" aria-expanded={on} onMouseEnter={() => later(() => setSub(it.label))} onMouseDown={keep} onClick={() => setSub(on ? null : it.label)}>
              <span className="am-ic">{it.icon && <Icon name={it.icon} size={14} />}</span><span className="am-l">{it.label}</span><Icon name="chevronRight" size={13} />
              {on && list(it.sub, level + 1)}
            </div>
          );
        }
        return (
          <button key={it.label} className="am-item" role={it.checked === undefined ? "menuitem" : "menuitemcheckbox"} aria-checked={it.checked} disabled={it.disabled}
            onMouseEnter={() => level === 1 && later(() => setSub(null))} onMouseDown={keep} onClick={() => { close(); it.run(); }}>
            <span className="am-ic">{it.checked ? <Icon name="check" size={14} /> : it.icon && <Icon name={it.icon} size={14} />}</span>
            <span className="am-l">{it.label}</span>{it.shortcut && <kbd className="am-k">{it.shortcut}</kbd>}
          </button>
        );
      })}
    </div>
  );

  return (
    <div className="am" ref={ref}>
      <button className={"icon-btn" + (open ? " on" : "")} onMouseDown={keep} onClick={() => (open ? close() : (setOpen(true), setGroup(groups[0]?.id ?? null)))} aria-haspopup="menu" aria-expanded={open} aria-label={t("menu.title")} title={t("menu.title")} data-testid="app-menu"><Icon name="menu" /></button>
      {open && (
        <div className="am-pop" role="menubar">
          <div className="am-groups">
            {groups.map((g) => (
              <div key={g.id} className={"am-item am-group" + (group === g.id ? " on" : "")} role="menuitem" aria-haspopup="menu" aria-expanded={group === g.id}
                onMouseEnter={() => later(() => { setGroup(g.id); setSub(null); })} onMouseDown={keep} onClick={() => setGroup(g.id)} data-testid={"menu-" + g.id}>
                <span className="am-l">{g.label}</span><Icon name="chevronRight" size={13} />
              </div>
            ))}
          </div>
          {group && list(groups.find((g) => g.id === group)?.items ?? [], 1)}
        </div>
      )}
    </div>
  );
}
