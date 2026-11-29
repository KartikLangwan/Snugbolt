import { useEffect, useMemo, useRef, useState } from "react";
import { Icon, type IconName } from "../lib/icons";
import { useT } from "../lib/useT";

export interface PaletteItem { id: string; label: string; hint?: string; icon: IconName; group: "actions" | "chats"; run: () => void }

/** Ctrl+K: type to run any action or jump to a chat. */
export function CommandPalette({ open, onClose, items }: { open: boolean; onClose: () => void; items: PaletteItem[] }) {
  const t = useT();
  const [q, setQ] = useState("");
  const [i, setI] = useState(0);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => { if (open) { setQ(""); setI(0); setTimeout(() => ref.current?.focus(), 0); } }, [open]);
  // Escape closes the palette from anywhere, even before the input has focus.
  useEffect(() => {
    if (!open) return;
    const onEsc = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); onClose(); } };
    window.addEventListener("keydown", onEsc);
    return () => window.removeEventListener("keydown", onEsc);
  }, [open, onClose]);

  const shown = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const hit = (it: PaletteItem) => words.every((w) => (it.label + " " + (it.hint ?? "")).toLowerCase().includes(w));
    const a = items.filter((x) => x.group === "actions" && hit(x));
    const c = items.filter((x) => x.group === "chats" && hit(x));
    return [...a, ...c].slice(0, 14);
  }, [q, items]);
  useEffect(() => setI(0), [q]);

  if (!open) return null;
  const run = (it: PaletteItem) => { onClose(); it.run(); };
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") { e.preventDefault(); onClose(); }
    else if (e.key === "ArrowDown") { e.preventDefault(); setI((x) => Math.min(x + 1, Math.max(0, shown.length - 1))); }
    else if (e.key === "ArrowUp") { e.preventDefault(); setI((x) => Math.max(x - 1, 0)); }
    else if (e.key === "Enter") { e.preventDefault(); if (shown[i]) run(shown[i]); }
  };
  return (
    <div className="palette-backdrop" onMouseDown={onClose} role="presentation">
      <div className="palette" role="dialog" aria-label="Command palette" onMouseDown={(e) => e.stopPropagation()}>
        <div className="palette-input"><Icon name="search" size={16} /><input ref={ref} value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={onKey} placeholder={t("palette.placeholder")} aria-label={t("palette.placeholder")} /></div>
        <div className="palette-list" role="listbox">
          {shown.length === 0 && <div className="empty-note">{t("palette.empty")}</div>}
          {shown.map((it, idx) => (
            <button key={it.id} role="option" aria-selected={idx === i} className={"palette-item" + (idx === i ? " on" : "")} onMouseEnter={() => setI(idx)} onClick={() => run(it)}>
              <Icon name={it.icon} size={16} /><span className="pl">{it.label}</span>{it.hint && <span className="muted ph">{it.hint}</span>}
              <span className="pg">{it.group === "chats" ? t("palette.chats") : ""}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
