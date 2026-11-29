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
  const ref = useRef<HTMLDivElement>(null);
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
      {open && <div className={`pop ${up ? "up" : "down"} ${align}`} style={{ width }}>{children(() => setOpen(false))}</div>}
    </div>
  );
}
