import { useRef } from "react";
import { getSettings, setSetting } from "../lib/settings";

/** A thin handle to drag a side panel wider or narrower (double-click resets it). The width is remembered. */
export function Resizer({ setting, side, min, max, fallback, label, style }: { setting: "sidebarWidth" | "panelWidth"; side: "left" | "right"; min: number; max: number; fallback: number; label: string; style?: React.CSSProperties }) {
  const start = useRef<{ x: number; w: number } | null>(null);
  const clamp = (w: number) => Math.round(Math.min(max, Math.max(min, w)));
  const onDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    start.current = { x: e.clientX, w: Number(getSettings()[setting]) || fallback };
    document.body.classList.add("resizing");
  };
  const onMove = (e: React.PointerEvent) => {
    if (!start.current) return;
    const dx = e.clientX - start.current.x;
    setSetting(setting, clamp(start.current.w + (side === "left" ? dx : -dx)));
  };
  const onUp = () => { start.current = null; document.body.classList.remove("resizing"); };
  const onKey = (e: React.KeyboardEvent) => {
    const step = e.key === "ArrowLeft" ? -16 : e.key === "ArrowRight" ? 16 : 0;
    if (step) { e.preventDefault(); setSetting(setting, clamp((Number(getSettings()[setting]) || fallback) + (side === "left" ? step : -step))); }
  };
  return (
    <div className={"resizer " + side} style={style} role="separator" aria-orientation="vertical" aria-label={label} tabIndex={0}
      onPointerDown={onDown} onPointerMove={onMove} onPointerUp={onUp} onPointerCancel={onUp} onKeyDown={onKey}
      onDoubleClick={() => setSetting(setting, fallback)} />
  );
}
