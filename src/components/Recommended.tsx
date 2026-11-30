import { useCallback, useEffect, useRef, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { downloadIds, fmtSize, runSetup, savedName, type SetupProgress, type SetupStage } from "../lib/setup";
import { downloadModel, getEngineState, importModel, installEngine, refresh, useEngineStore } from "../lib/engineStore";
import { cleanError, toast } from "../lib/toast";
import { openExternal } from "../lib/external";
import type { RecommendResult, RecPick } from "../lib/types";
import { useT } from "../lib/useT";
import { ProgressDetails } from "./ProgressDetails";
import { fitUi } from "./ModelPicker";
import { ModelCaps } from "./ModelCaps";
import type { Key } from "../i18n";

interface Props {
  engineInstalled: boolean;
  /** Refresh the engine and model lists, then start the model with this file name. */
  onLoadModel: (fileName: string) => Promise<void>;
  onFinished: () => void;
  compact?: boolean;
  /** Opens the search for any model on Hugging Face (shown in empty slots when given). */
  onSearch?: () => void;
}

type Cat = "fast" | "everyday" | "quality" | "vision" | "coding" | "uncensored";
const CATS: { id: Cat; label: Key; has: (p: RecPick) => boolean }[] = [
  { id: "fast", label: "rec.cat.fast", has: (p) => p.role !== "uncensored" && p.role !== "code" && (p.moe || p.role === "fast") },
  { id: "everyday", label: "rec.cat.everyday", has: (p) => p.role === "general" },
  { id: "quality", label: "rec.cat.quality", has: (p) => p.role === "quality" },
  { id: "vision", label: "rec.cat.vision", has: (p) => p.role !== "uncensored" && !!p.mmproj },
  { id: "coding", label: "rec.cat.coding", has: (p) => p.role === "code" },
  { id: "uncensored", label: "rec.cat.uncensored", has: (p) => p.role === "uncensored" },
];

const STAGES: SetupStage[] = ["engine", "model", "vision", "load"];

/** "Recommended for your PC": picks models that fit, and sets one up with a single click. */
export function Recommended({ engineInstalled, onLoadModel, onFinished, compact, onSearch }: Props) {
  const t = useT();
  const [rec, setRec] = useState<RecommendResult | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [running, setRunning] = useState<RecPick | null>(null);
  const [progress, setProgress] = useState<SetupProgress | null>(null);
  const [failed, setFailed] = useState("");
  const [more, setMore] = useState(false);
  const [cat, setCat] = useState<Cat>("fast");
  const [noVision, setNoVision] = useState<Set<string>>(new Set());
  const cancelled = useRef(false);
  const es = useEngineStore();
  // After the user left this screen, the setup still finishes in the background but must not pull them back.
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  const load = useCallback(() => {
    setLoading(true); setError("");
    backend.recommendModels().then(setRec).catch((e) => setError(cleanError(e))).finally(() => setLoading(false));
  }, []);
  useEffect(load, [load]);

  const start = async (pick0: RecPick) => {
    const pick: RecPick = noVision.has(pick0.repo) ? { ...pick0, mmproj: null } : pick0;
    cancelled.current = false;
    setRunning(pick); setFailed(""); setProgress({ stage: engineInstalled ? "model" : "engine", done: 0, total: 0 });
    try {
      await runSetup(pick, engineInstalled, {
        engineInstalled: async () => { await refresh(); return getEngineState().engine.installed; },
        engineInstall: async (on) => { if (!(await installEngine("auto", on))) throw new Error(getEngineState().installError || t("install.failed")); },
        downloadModel: (repo, file, on, saveAs) => downloadModel(repo, file, saveAs, on),
        loadModel: onLoadModel,
        cancelled: () => cancelled.current,
      }, setProgress);
      if (alive.current) { setRunning(null); onFinished(); }
    } catch (e) {
      if (!cancelled.current) setFailed(cleanError(e));
      else setRunning(null);
    }
  };
  const use = async (p: RecPick) => { try { await onLoadModel(savedName(p)); onFinished(); } catch (e) { toast.error(cleanError(e)); } };
  const cancel = () => { cancelled.current = true; void backend.cancelInstall(); if (running) for (const id of downloadIds(running)) void backend.cancelDownload(id); void backend.cancelLoad(); setRunning(null); };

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
        {progress && !failed && progress.stage !== "load" && progress.stage !== "done" && <ProgressDetails done={progress.done} total={progress.total} rate={progress.rate} />}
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

  // Organised by the app (Rust `recommend`): "Best for your PC", then Standard and Uncensored models in three
  // tiers each: Lightest, Balanced, Best. Everything else is under "More choices".
  const byRepo = (r: string | null | undefined) => rec.picks.find((p) => p.repo === r);
  const bestPc = byRepo(rec.default_repo);
  const slots = (list: (string | null)[]) => [0, 1, 2].map((i) => byRepo(list[i] ?? null));
  const std = slots(rec.standard ?? []);
  const unc = slots(rec.uncensored ?? []);
  const toggleVision = (repo: string) => setNoVision((cur) => { const n = new Set(cur); if (n.has(repo)) n.delete(repo); else n.add(repo); return n; });
  const whyBest = (p: RecPick): string => (p.est_tps != null ? t("rec.why.cpu", { n: Math.max(1, Math.round(p.est_tps)) }) : p.fit === "tight" ? t("rec.why.tight") : t("rec.why.gpu")) + (p.tools ? ` · ${t("rec.why.tools")}` : "");
  const card = (p: RecPick, label: string | null, isBest = false) => {
    const f = fitUi(p.fit, rec.hardware.vram_mb > 0);
    const withVision = !!p.mmproj && !noVision.has(p.repo);
    const size = p.size_bytes + (withVision ? p.mmproj!.size : 0);
    const onPc = es.models.find((m) => m.id === savedName(p));
    const installed = !!onPc && (!withVision || !!onPc.vision); // already downloaded (with its picture add-on if wanted)
    return (
      <div key={(isBest ? "best-" : "") + p.repo} className={"rec-card" + (isBest ? " best" : "")} data-testid={isBest ? "rec-best" : "rec-tier"}>
        <div className="rc-top"><span className="rc-role">{label ?? t(`rec.role.${p.role}` as Key)}</span>{isBest && <span className="pill blue"><Icon name="bolt" size={12} />{t("rec.badge")}</span>}</div>
        <div className="rc-name">{p.label}<ModelCaps tools={p.tools} vision={!!p.mmproj} moe={p.moe} efficient={p.efficient} /></div>
        <div className="muted rc-note">{p.note}</div>
        {isBest && <div className="rec-why">{whyBest(p)}</div>}
        <div className="rc-meta">{installed && <span className="pill ok"><Icon name="check" size={12} />{t("rec.installed")}</span>}<span className={"pill " + f.cls}>{t(f.key)}</span>{p.role === "uncensored" && <span className="pill unc">{t("model.uncensored")}</span>}<span className="muted">{t("rec.size", { size: fmtSize(size) })}</span></div>
        <div className="rc-speed muted">{p.est_tps != null ? t("rec.speed.cpu", { n: Math.max(1, Math.round(p.est_tps)) }) : p.fit === "too_big" ? t("rec.speed.none") : t("rec.speed.gpu")}</div>
        {p.mmproj && <label className="rc-vision"><input type="checkbox" checked={withVision} onChange={() => toggleVision(p.repo)} /> {t("rec.vision", { size: fmtSize(p.mmproj.size) })}</label>}
        {installed
          ? <button className="btn-primary" onClick={() => void use(p)}><Icon name="bolt" size={15} />{t("rec.use")}</button>
          : <button className={isBest ? "btn-primary" : "btn"} onClick={() => void start(p)} disabled={p.fit === "too_big"}><Icon name="download" size={15} />{isBest ? t("rec.start") : t("rec.download")}</button>}
      </div>
    );
  };
  const help = (key: string, label?: string) => (
    <div key={key} className="rec-card help" data-testid="rec-empty">
      {label && <div className="rc-top"><span className="rc-role">{label}</span></div>}
      <div className="rc-name">{t("rec.help.title")}</div>
      <div className="muted rc-note">{t("rec.help.text")}</div>
      <div className="row gap" style={{ justifyContent: "flex-start", flexWrap: "wrap" }}>
        {onSearch && <button className="btn sm" onClick={onSearch}><Icon name="search" size={13} />{t("rec.help.search")}</button>}
        <button className="btn sm" onClick={() => void importModel().then((f) => { if (f) void refresh(); })}><Icon name="plus" size={13} />{t("rec.help.import")}</button>
        <button className="link-btn" onClick={() => void openExternal("https://kartiklangwan.runs-on.dev")}>{t("rec.help.site")}</button>
      </div>
    </div>
  );
  // First view: only three top models: the best for this PC, a light fast one, and the best uncensored one.
  // The whole catalog (both groups, three tiers each, filters) opens under "More options".
  const top: { p: RecPick; label: string | null; best?: boolean }[] = [];
  const add = (p: RecPick | undefined, label: string | null, best = false) => { if (p && !top.some((x) => x.p.repo === p.repo)) top.push({ p, label, best }); };
  add(bestPc, null, true);
  add(std[0] ?? std[1], t("rec.tier.lightest"));
  add(unc[2] ?? unc[1] ?? unc[0], t("rec.group.uncensored"));
  for (const x of [std[2], std[1], unc[0]]) if (top.length < 3) add(x, null);
  return (
    <div className={"rec" + (compact ? " compact" : "")}>
      <div className="rec-grid" data-testid="rec-top">{top.map((x) => card(x.p, x.label, !!x.best))}{Array.from({ length: Math.max(0, 3 - top.length) }, (_, i) => help("top-empty" + i))}</div>
      {top.some((x) => x.p.role === "uncensored") && <div className="unc-note"><Icon name="alert" size={15} /><span>{t("rec.uncensored.note")}</span></div>}
      <button className="link-btn more-btn" onClick={() => setMore((m) => !m)} data-testid="rec-more"><Icon name={more ? "chevronDown" : "chevronRight"} size={13} />{t("rec.moreOptions")}</button>
      {more && (
        <div data-testid="rec-all">
          <div className="rec-cats" role="tablist">{CATS.map((c) => <button key={c.id} role="tab" aria-selected={cat === c.id} className={"btn sm" + (cat === c.id ? " on" : "")} onClick={() => setCat(c.id)} data-testid={"cat-" + c.id}>{t(c.label)} <span className="count">{rec.picks.filter(c.has).length}</span></button>)}</div>
          <div className="muted rec-cat-help">{t(`rec.cat.${cat}.help` as Key)}</div>
          {cat === "uncensored" && <div className="unc-note"><Icon name="alert" size={15} /><span>{t("rec.uncensored.note")}</span></div>}
          <div className="rec-grid">
            {[...rec.picks.filter((p) => CATS.find((c) => c.id === cat)!.has(p))].sort((a, b) => a.size_bytes - b.size_bytes).map((p) => card(p, null))}
            {rec.picks.filter((p) => CATS.find((c) => c.id === cat)!.has(p)).length === 0 && help("cat-empty")}
          </div>
        </div>
      )}
    </div>
  );
}
