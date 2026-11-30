import { cancelInstall, dismissInstallError, installEngine, isInstalling, uninstallEngine, useEngineStore } from "../lib/engineStore";
import { Icon } from "../lib/icons";
import type { InstallEvent } from "../lib/types";
import { useT } from "../lib/useT";
import { useState } from "react";
import { confirmDialog } from "../lib/confirm";
import { ProgressDetails } from "./ProgressDetails";

type T = ReturnType<typeof useT>;

/** What the engine install is doing right now, in words ("Downloading the engine… 45%"). */
export function installText(t: T, ev: InstallEvent | null): string {
  if (!ev) return t("install.working");
  if (ev.stage === "check") return t("install.check");
  const pct = ev.total > 1 ? Math.min(100, Math.round((ev.done / ev.total) * 100)) : null;
  if (pct === null) return t("install.working");
  if (ev.stage === "engine") return t("install.engine", { pct });
  if (ev.stage === "runtime") return t("install.runtime", { pct });
  if (ev.stage === "unpack") return t("install.unpack", { pct });
  return t("install.working");
}

const barWidth = (ev: InstallEvent | null) => (ev && ev.total > 1 ? `${Math.min(100, Math.round((ev.done / ev.total) * 100))}%` : "8%");

/** Install button with live progress, Cancel and the error, for the chat page and the model menu.
 *  The progress comes from the shared store, so it is the same on every screen. */
export function InstallInline({ choice = "auto", label, className = "btn-primary" }: { choice?: string; label?: string; className?: string }) {
  const t = useT();
  const es = useEngineStore();
  const busy = isInstalling(es);
  return (
    <div className="install-inline">
      {es.engine.broken && !busy && <div className="err-inline">{t("engine.broken")}</div>}
      <div className="row gap" style={{ justifyContent: "flex-start", flexWrap: "wrap" }}>
        <button className={className} disabled={busy} onClick={() => void installEngine(choice)}>
          {busy ? <><span className="spin" />{installText(t, es.install)}</> : <><Icon name="download" size={15} />{label ?? t("setup.install")}</>}
        </button>
        {busy && <button className="btn" onClick={() => void cancelInstall()}>{t("rec.cancel")}</button>}
      </div>
      {busy && <div className="bar"><i style={{ width: barWidth(es.install) }} /></div>}
      {busy && es.install && es.install.stage !== "check" && <ProgressDetails done={es.install.done} total={es.install.total} rate={es.install.rate} />}
      {es.installError && !busy && <div className="err-inline"><b>{t("install.failed")}</b><div>{es.installError}</div><button className="link-btn" onClick={dismissInstallError}>{t("models.dismiss")}</button></div>}
    </div>
  );
}

/** The engine card of Settings > AI & Models: status, type (CUDA / Vulkan / CPU), install, reinstall, uninstall. */
export function EngineCard() {
  const t = useT();
  const es = useEngineStore();
  const [choice, setChoice] = useState("auto");
  const busy = isInstalling(es);
  const e = es.engine;
  const status = !es.ready ? "…" : e.installed ? t("models.engine.ready", { v: e.version ?? "" }) : e.broken ? t("engine.broken") : t("models.engine.missing");
  return (
    <div className="set-card" data-testid="engine-card">
      <div className="sc-head"><Icon name="bolt" size={18} /><div><div className="label">{t("models.engine")}</div><div className="help">{status}</div></div>
        {e.installed && <span className="pill ok">{t("setup.done")}</span>}</div>
      <div className="sc-row">
        <select value={choice} onChange={(x) => setChoice(x.target.value)} disabled={busy} aria-label={t("models.engine.backend")}>
          <option value="auto">{t("models.engine.auto")}</option><option value="cuda">CUDA (NVIDIA)</option><option value="vulkan">Vulkan (AMD / Intel)</option><option value="cpu">CPU</option>
        </select>
        <button className="btn-primary" disabled={busy} onClick={() => void installEngine(choice)} data-testid="engine-install">
          {busy ? <><span className="spin" />{installText(t, es.install)}</> : <><Icon name="download" size={15} />{e.installed ? t("models.engine.reinstall") : t("setup.install")}</>}
        </button>
        {busy && <button className="btn" onClick={() => void cancelInstall()}>{t("rec.cancel")}</button>}
        {(e.installed || e.broken) && !busy && <button className="btn" onClick={() => void confirmDialog(t("engine.uninstall.confirm"), t("engine.uninstall")).then((yes) => { if (yes) void uninstallEngine(); })}><Icon name="trash" size={14} />{t("engine.uninstall")}</button>}
      </div>
      {busy && <div className="bar"><i style={{ width: barWidth(es.install) }} /></div>}
      {busy && es.install && es.install.stage !== "check" && <ProgressDetails done={es.install.done} total={es.install.total} rate={es.install.rate} />}
      {es.installError && !busy && <div className="err-inline"><b>{t("install.failed")}</b><div>{es.installError}</div></div>}
    </div>
  );
}
