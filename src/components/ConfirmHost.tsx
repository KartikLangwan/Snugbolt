import { useEffect, useRef } from "react";
import { useConfirm } from "../lib/confirm";
import { useT } from "../lib/useT";

/** Renders the question asked by `confirmDialog`. Esc, the backdrop and Cancel all mean "no". */
export function ConfirmHost() {
  const t = useT();
  const c = useConfirm();
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!c) return;
    cancel.current?.focus(); // the safe choice has the focus
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); c.resolve(false); } };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [c]);
  if (!c) return null;
  return (
    <div className="modal-back" role="alertdialog" aria-modal="true" aria-label={c.text} onMouseDown={(e) => { if (e.target === e.currentTarget) c.resolve(false); }}>
      <div className="modal confirm-modal" data-testid="confirm">
        <p className="confirm-text">{c.text}</p>
        <div className="row gap" style={{ justifyContent: "flex-end" }}>
          <button ref={cancel} className="btn" onClick={() => c.resolve(false)} data-testid="confirm-cancel">{t("confirm.cancel")}</button>
          <button className={c.danger ? "btn danger-fill" : "btn-primary"} onClick={() => c.resolve(true)} data-testid="confirm-ok">{c.ok}</button>
        </div>
      </div>
    </div>
  );
}
