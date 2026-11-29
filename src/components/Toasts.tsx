import { Icon } from "../lib/icons";
import { dismiss, useToasts } from "../lib/toast";

export function Toasts() {
  const items = useToasts();
  if (items.length === 0) return null;
  return (
    <div className="toasts" role="status" aria-live="polite">
      {items.map((t) => (
        <div key={t.id} className={"toast " + t.kind}>
          <Icon name={t.kind === "error" ? "alert" : t.kind === "ok" ? "check" : "bolt"} size={16} />
          <div className="tt">{t.text}</div>
          <button className="icon-btn" aria-label="Close" onClick={() => dismiss(t.id)}><Icon name="x" size={14} /></button>
        </div>
      ))}
    </div>
  );
}
