import { useState } from "react";
import { backend, type UpdateInfo } from "../lib/backend";
import { openExternal } from "../lib/external";
import { Icon } from "../lib/icons";
import { cleanError } from "../lib/toast";
import { useT } from "../lib/useT";
import { Rate, percent } from "../lib/progress";
import { ProgressDetails } from "./ProgressDetails";

/** A newer version is on GitHub: update now, later (asked again at the next start), or skip this version. */
export function UpdateDialog({ info, portable, onLater, onSkip }: { info: UpdateInfo; portable: boolean; onLater: () => void; onSkip: () => void }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [prog, setProg] = useState<{ done: number; total: number; rate: number } | null>(null);
  const [rate] = useState(() => new Rate());
  const canInstall = !!info.installer && !portable;
  const now = async () => {
    if (!canInstall) { void openExternal(info.url); onLater(); return; }
    setBusy(true); setErr("");
    try { await backend.updateInstall(info.installer!, info.installer_size ?? 0, (e) => setProg({ done: e.done, total: e.total, rate: rate.push(e.done) })); } catch (e) { setErr(cleanError(e)); setBusy(false); }
  };
  return (
    <div className="modal-back" role="dialog" aria-modal="true" aria-label={t("update.title")}>
      <div className="modal update-modal">
        <div className="um-head"><img src="/logo.png" alt="" /><div><h2>{t("update.title")}</h2><div className="muted">{t("update.versions", { from: info.current, to: info.latest.replace(/^v/, "") })}</div></div></div>
        {info.notes && <div className="um-notes">{info.notes.replace(/[#*`]/g, "").trim()}</div>}
        {portable && <p className="muted">{t("update.portable")}</p>}
        {busy && prog && <><div className="bar"><i style={{ width: `${percent(prog.done, prog.total) ?? 8}%` }} /></div><ProgressDetails done={prog.done} total={prog.total} rate={prog.rate} /></>}
        {err && <div className="err-inline">{err}</div>}
        <div className="um-actions">
          <button className="btn-primary" disabled={busy} onClick={() => void now()}>{busy ? <><span className="spin" />{t("update.downloading")}</> : <><Icon name="download" size={15} />{canInstall ? t("update.now") : t("update.open")}</>}</button>
          <button className="btn" disabled={busy} onClick={onLater}>{t("update.later")}</button>
          <button className="link-btn" disabled={busy} onClick={onSkip}>{t("update.skip")}</button>
        </div>
      </div>
    </div>
  );
}
