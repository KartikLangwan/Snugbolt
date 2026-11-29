import { useCallback, useEffect, useRef, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { useSettings } from "../lib/settings";
import { fmtSize, runSetup, type SetupProgress, type SetupStage } from "../lib/setup";
import { cleanError } from "../lib/toast";
import type { RecommendResult, RecPick } from "../lib/types";
import { useT } from "../lib/useT";
import { fitUi } from "./ModelPicker";
import type { Key } from "../i18n";

interface Props {
  engineInstalled: boolean;
  /** Refresh the engine and model lists, then start the model with this file name. */
  onLoadModel: (fileName: string) => Promise<void>;
  onFinished: () => void;
  compact?: boolean;
}

const STAGES: SetupStage[] = ["engine", "model", "vision", "load"];

/** "Recommended for your PC": picks models that fit, and sets one up with a single click. */
export function Recommended({ engineInstalled, onLoadModel, onFinished, compact }: Props) {
  const t = useT();
  const s = useSettings();
  const [rec, setRec] = useState<RecommendResult | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [running, setRunning] = useState<RecPick | null>(null);
  const [progress, setProgress] = useState<SetupProgress | null>(null);
  const [failed, setFailed] = useState("");
  const [more, setMore] = useState(false);
  const [noVision, setNoVision] = useState<Set<string>>(new Set());
  const cancelled = useRef(false);

  const load = useCallback(() => {
    setLoading(true); setError("");
    backend.recommendModels(s.hfToken).then(setRec).catch((e) => setError(cleanError(e))).finally(() => setLoading(false));
  }, [s.hfToken]);
  useEffect(load, [load]);

  const start = async (pick0: RecPick) => {
    const pick: RecPick = noVision.has(pick0.repo) ? { ...pick0, mmproj: null } : pick0;
    cancelled.current = false;
    setRunning(pick); setFailed(""); setProgress({ stage: engineInstalled ? "model" : "engine", done: 0, total: 0 });
    try {
      await runSetup(pick, engineInstalled, {
        engineInstall: (on) => backend.engineInstall("auto", on),
        downloadModel: (repo, file, on, saveAs) => backend.downloadModel(repo, file, s.hfToken, on, saveAs),
        loadModel: onLoadModel,
      }, setProgress);
      setRunning(null);
      onFinished();
    } catch (e) {
      if (!cancelled.current) setFailed(cleanError(e));
      else setRunning(null);
    }
  };
  const cancel = () => { cancelled.current = true; void backend.cancelInstall(); void backend.cancelDownload(running ? `${running.repo}/${running.file}` : ""); setRunning(null); };

  if (running) {
    const idx = progress ? STAGES.indexOf(progress.stage === "done" ? "load" : progress.stage) : 0;
    const pct = progress && progress.total > 1 ? Math.min(100, Math.round((progress.done / progress.total) * 100)) : 0;
    return (
      <div className="setup-run">
        <div className="setup-title">{running.label}</div>
        <ol className="stage-list">
          {STAGES.filter((st) => st !== "vision" || running.mmproj).filter((st) => st !== "engine" || !engineInstalled).map((st) => {
            const i = STAGES.indexOf(st);
            const state = failed && i === idx ? "bad" : progress?.stage === "done" || i < idx ? "done" : i === idx ? "now" : "todo";
            return (
              <li key={st} className={"stage " + state}>
                <span className="n">{state === "done" ? <Icon name="check" size={13} /> : state === "bad" ? <Icon name="alert" size={13} /> : state === "now" ? <span className="spin" /> : ""}</span>
                <span>{t(`setup.stage.${st}` as Key)}{state === "now" && pct > 0 && st !== "load" ? ` ${pct}%` : ""}</span>
              </li>
            );
          })}
        </ol>
        {progress && progress.total > 1 && !failed && <div className="bar"><i style={{ width: pct + "%" }} /></div>}
        {failed && <div className="err-inline"><b>{t("setup.failed")}</b><div>{failed}</div></div>}
        <div className="row gap" style={{ justifyContent: "flex-start", marginTop: 12 }}>
          {failed && <button className="btn-primary" onClick={() => void start(running)}>{t("setup.resume")}</button>}
          <button className="btn" onClick={cancel}>{t("rec.cancel")}</button>
        </div>
      </div>
    );
  }

  if (loading) return <div className="rec-loading"><span className="spin" />{t("rec.loading")}</div>;
  if (error || !rec) return <div className="err-inline">{error || t("rec.error")} <button className="btn sm" onClick={load}>{t("rec.retry")}</button></div>;

  // Headline cards: the pick for this PC, the fastest, and the most capable that still runs.
  const usable = rec.picks.filter((p) => p.fit !== "too_big" && p.role !== "code");
  const perWord = (p: RecPick) => p.size_bytes * (p.active_b / Math.max(p.total_b, 0.1));
  const fastest = [...usable].sort((a, b) => perWord(a) - perWord(b))[0];
  const smartest = [...usable].filter((p) => p.fit !== "partial" || (p.est_tps ?? 99) >= 5).sort((a, b) => b.rank - a.rank)[0];
  const main = rec.picks.filter((p) => p.repo === rec.default_repo || p === fastest || p === smartest);
  const rest = rec.picks.filter((p) => !main.includes(p));
  const toggleVision = (repo: string) => setNoVision((cur) => { const n = new Set(cur); if (n.has(repo)) n.delete(repo); else n.add(repo); return n; });
  const card = (p: RecPick, big: boolean) => {
    const f = fitUi(p.fit, rec.hardware.vram_mb > 0);
    const isDefault = p.repo === rec.default_repo;
    const withVision = !!p.mmproj && !noVision.has(p.repo);
    const size = p.size_bytes + (withVision ? p.mmproj!.size : 0);
    const tag = isDefault ? t("rec.badge") : p === fastest ? t("rec.fastest") : p === smartest ? t("rec.smartest") : null;
    return (
      <div key={p.repo} className={"rec-card" + (isDefault ? " best" : "")}>
        <div className="rc-top"><span className="rc-role">{t(`rec.role.${p.role}` as Key)}</span>{tag && <span className={"pill " + (isDefault ? "blue" : "")}><Icon name="bolt" size={12} />{tag}</span>}</div>
        <div className="rc-name">{p.label}</div>
        <div className="muted rc-note">{p.note}</div>
        <div className="rc-meta"><span className={"pill " + f.cls}>{t(f.key)}</span>{p.moe && <span className="pill moe" title={t("rec.moe.help", { active: p.active_b, total: p.total_b })}>MoE</span>}<span className="muted">{t("rec.size", { size: fmtSize(size) })}</span></div>
        <div className="rc-speed muted">{p.est_tps != null ? t("rec.speed.cpu", { n: Math.max(1, Math.round(p.est_tps)) }) : p.fit === "too_big" ? t("rec.speed.none") : t("rec.speed.gpu")}</div>
        {p.mmproj && <label className="rc-vision"><input type="checkbox" checked={withVision} onChange={() => toggleVision(p.repo)} /> {t("rec.vision", { size: fmtSize(p.mmproj.size) })}</label>}
        <button className={isDefault || big ? "btn-primary" : "btn"} onClick={() => void start(p)} disabled={p.fit === "too_big"}><Icon name="download" size={15} />{isDefault ? t("rec.start") : t("rec.download")}</button>
      </div>
    );
  };
  return (
    <div className={"rec" + (compact ? " compact" : "")}>
      <div className="rec-grid">{main.map((p) => card(p, false))}</div>
      {rest.length > 0 && (
        <>
          <button className="link-btn more-btn" onClick={() => setMore((m) => !m)}><Icon name={more ? "chevronDown" : "chevronRight"} size={13} />{t("welcome.more")}</button>
          {more && <div className="rec-grid">{rest.map((p) => card(p, false))}</div>}
        </>
      )}
    </div>
  );
}
