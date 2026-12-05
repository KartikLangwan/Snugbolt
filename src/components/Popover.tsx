import { useEffect, useRef, useState, type ReactNode } from "react";

interface Props {
  trigger: (o: { open: boolean; toggle: () => void }) => ReactNode;
  children: (close: () => void) => ReactNode;
  up?: boolean;
  align?: "left" | "right";
  width?: number;
}

/** Click-to-open menu that closes on outside click or Escape. */
export function Popover({ trigger, children, up = false, align = "left", width = 300 }: Props) {
  const [open, setOpen] = useState(false);
  const [room, setRoom] = useState<number | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  // The menu never grows past the free space above (or below) its button, so nothing is cut off at the window edge: it scrolls instead.
  useEffect(() => {
    if (!open || !ref.current) return;
    const r = ref.current.getBoundingClientRect();
    setRoom(Math.max(180, Math.floor(up ? r.top - 64 : window.innerHeight - r.bottom - 16)));
  }, [open, up]);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => { if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false); };
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => { document.removeEventListener("mousedown", onDown); document.removeEventListener("keydown", onKey); };
  }, [open]);
  return (
    <div className="popwrap" ref={ref}>
      {trigger({ open, toggle: () => setOpen((o) => !o) })}
      {open && <div className={`pop ${up ? "up" : "down"} ${align}`} style={{ width, ...(room ? { ["--pop-max" as string]: room + "px" } : {}) }}>{children(() => setOpen(false))}</div>}
    </div>
  );
}
