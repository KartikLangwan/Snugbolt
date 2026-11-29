import { useEffect } from "react";
import { Icon } from "../lib/icons";
import { useT } from "../lib/useT";

/** Shown once, before the first message goes to a cloud provider. */
export function CloudWarning({ provider, model, onResult }: { provider: string; model: string; onResult: (ok: boolean) => void }) {
  const t = useT();
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if (e.key === "Escape") onResult(false); };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [onResult]);
  return (
    <div className="modal-back" onClick={() => onResult(false)}>
      <div className="modal" role="dialog" aria-modal="true" aria-label={t("cloud.warn.title")} onClick={(e) => e.stopPropagation()}>
        <div className="modal-icon"><Icon name="globe" size={22} /></div>
        <h3>{t("cloud.warn.title")}</h3>
        <p>{t("cloud.warn.body", { provider, model })}</p>
        <ul className="modal-list">
          <li>{t("cloud.warn.l1")}</li>
          <li>{t("cloud.warn.l2")}</li>
          <li>{t("cloud.warn.l3")}</li>
        </ul>
        <div className="row gap" style={{ justifyContent: "flex-end" }}>
          <button className="btn" onClick={() => onResult(false)}>{t("cloud.warn.stay")}</button>
          <button className="btn-primary" autoFocus onClick={() => onResult(true)}>{t("cloud.warn.go")}</button>
        </div>
      </div>
    </div>
  );
}
