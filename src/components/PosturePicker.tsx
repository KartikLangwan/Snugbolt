import { Icon } from "../lib/icons";
import type { Posture } from "../lib/types";
import { useT } from "../lib/useT";
import { Popover } from "./Popover";

const ORDER: Posture[] = ["plan", "ask", "accept_edits", "full", "locked"];
const TONE: Record<Posture, string> = { plan: "ok", ask: "blue", accept_edits: "warn", full: "bad", locked: "ok" };

export function PosturePicker({ value, onChange }: { value: Posture; onChange: (p: Posture) => void }) {
  const t = useT();
  return (
    <Popover up width={320} trigger={({ open, toggle }) => (
      <button className={"chip posture-chip " + TONE[value] + (open ? " open" : "")} onClick={toggle} title={t(`posture.${value}.desc` as const)}>
        <Icon name="shield" size={14} /><span className="chip-t">{t(`posture.${value}` as const)}</span><Icon name="chevronDown" size={14} />
      </button>
    )}>
      {(close) => (
        <div className="menu">
          {ORDER.map((p) => (
            <button key={p} className={"menu-item" + (p === value ? " active" : "")} onClick={() => { onChange(p); close(); }}>
              <span className={"dot " + TONE[p]} />
              <div className="mi-main"><div className="mi-title">{t(`posture.${p}` as const)}</div><div className="mi-sub">{t(`posture.${p}.desc` as const)}</div></div>
              {p === value && <Icon name="check" size={16} />}
            </button>
          ))}
        </div>
      )}
    </Popover>
  );
}
