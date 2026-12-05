import { useState } from "react";
import { parsePrefs, setPref, STYLES, styleOf, type StyleId } from "../lib/modelPrefs";
import type { LocalModel, SelfTestReport, EngineStatus } from "../lib/types";
import { getSettings, setSetting, useSettings } from "../lib/settings";
import { parseScores } from "../lib/toolTest";
import { ToolBadge, fmtBytes, prettyModel } from "./ModelPicker";
import { backend } from "../lib/backend";
import { addImageFile, cancelDownload, deleteModel, dismissDownload, importModel, useEngineStore } from "../lib/engineStore";
import { Icon } from "../lib/icons";
import { toast, cleanError } from "../lib/toast";
import { useT } from "../lib/useT";
import type { Key } from "../i18n";
import { confirmDialog } from "../lib/confirm";
import { ProgressDetails } from "./ProgressDetails";
import { ModelCaps, useToolsOk } from "./ModelCaps";
import { HelpCard } from "./HelpCard";

/** Community builds with the refusal behaviour removed are named "abliterated", "uncensored" or "heretic". */
export const isUncensored = (id: string) => /abliterat|uncensor|heretic/i.test(id);

function SelfTestView({ report, onClose }: { report: SelfTestReport; onClose: () => void }) {
  const t = useT();
  const pct = report.total ? Math.round((report.correct / report.total) * 100) : 0;
  const misses = report.results.filter((r) => !r.ok);
  const name = (x: string | null | undefined) => x || t("selftest.noTool");
  return (
    <div className="selftest">
      <div className="row gap" style={{ justifyContent: "flex-start" }}>
        <span className={"pill " + (pct >= 90 ? "ok" : pct >= 70 ? "warn" : "bad")}>{t("selftest.score", { pct, correct: report.correct, total: report.total })}</span>
        <span className="muted">{t("selftest.details", { valid: report.valid_calls, calls: report.tool_calls, ms: report.avg_ms })}</span>
        <button className="icon-btn" style={{ marginLeft: "auto" }} onClick={onClose} aria-label={t("chat.edit.cancel")}><Icon name="x" size={14} /></button>
      </div>
      {misses.length > 0 && <ul className="selftest-misses">{misses.map((r, i) => <li key={i}><span>{r.prompt}</span><span className="muted">{r.error ?? t("selftest.miss", { want: r.expected.length ? r.expected.join(" / ") : t("selftest.noTool"), got: name(r.got) + (r.got && !r.valid ? ` (${t("selftest.badArgs")})` : "") })}</span></li>)}</ul>}
    </div>
  );
}

function ModelPrefsEditor({ m }: { m: LocalModel }) {
  const t = useT();
  const id = m.id;
  const s = useSettings(); // re-render when prefs change
  const all = parsePrefs(String(s.modelPrefs || "{}"));
  const pref = all[id] ?? {};
  const num = (v: string, min: number, max: number) => { const n = Number(v); return v === "" || Number.isNaN(n) ? undefined : Math.min(max, Math.max(min, n)); };
  const style = styleOf(pref);
  const field = (key: "temp" | "topP" | "topK" | "minP" | "repeat" | "maxTokens" | "ctx", label: Key, min: number, max: number, step: number, placeholder: string) => (
    <label key={key}>{t(label)}<input type="number" min={min} max={max} step={step} placeholder={placeholder} value={pref[key] ?? ""} data-testid={"mp-" + key} onChange={(e) => setPref(id, { [key]: num(e.target.value, min, max) })} /></label>
  );
  return (
    <div className="model-prefs" data-testid="model-prefs">
      <div className="mp-sec">
        <div className="mp-title">{t("mprefs.style")}</div>
        <div className="seg-mini" role="group" aria-label={t("mprefs.style")}>
          {(Object.keys(STYLES) as StyleId[]).map((k) => <button key={k} className={style === k ? "on" : ""} onClick={() => setPref(id, { ...STYLES[k] })} data-testid={"mp-style-" + k}>{t(`mprefs.style.${k}` as Key)}</button>)}
          <button onClick={() => setPref(id, { temp: undefined, topP: undefined, topK: undefined, minP: undefined, repeat: undefined })} data-testid="mp-style-reset">{t("mprefs.style.reset")}</button>
        </div>
        <div className="muted mp-help">{t(`mprefs.style.${style ?? "custom"}.help` as Key)}</div>
      </div>
      <div className="mp-grid">
        {field("temp", "set.temperature", 0, 2, 0.1, String(s.temperature))}
        {field("topP", "mprefs.topP", 0.05, 1, 0.05, "1")}
        {field("topK", "mprefs.topK", 1, 200, 1, "40")}
        {field("minP", "mprefs.minP", 0, 0.5, 0.01, "0.05")}
        {field("repeat", "mprefs.repeat", 0.8, 2, 0.05, "1.0")}
        {field("maxTokens", "mprefs.maxTokens", 16, 65536, 64, "∞")}
        {field("ctx", "set.context", 1024, 131072, 1024, String(s.context))}
      </div>
      {(m.thinks || m.effort) && (
        <div className="mp-sec" data-testid="mp-think">
          <div className="mp-title">{t(m.effort ? "mprefs.effort" : "mprefs.think")}</div>
          <div className="seg-mini" role="group">
            {m.effort
              ? (["auto", "low", "medium", "high"] as const).map((k) => <button key={k} className={(pref.effort ?? "auto") === k ? "on" : ""} onClick={() => setPref(id, { effort: k === "auto" ? undefined : k })}>{t(`tools.effort.${k}` as Key)}</button>)
              : (["auto", "on", "off"] as const).map((k) => <button key={k} className={(pref.think ?? "auto") === k ? "on" : ""} onClick={() => setPref(id, { think: k === "auto" ? undefined : k })}>{t(`tools.thinking.${k}` as Key)}</button>)}
          </div>
          <div className="muted mp-help">{t("mprefs.think.help")}</div>
        </div>
      )}
      <div className="mp-sec">
        <div className="mp-title">{t("mprefs.note")}</div>
        <textarea rows={2} maxLength={400} placeholder={t("mprefs.note.ph")} value={pref.note ?? ""} data-testid="mp-note" onChange={(e) => setPref(id, { note: e.target.value || undefined })} />
      </div>
      <div className="row gap" style={{ justifyContent: "space-between" }}>
        <span className="muted">{t("mprefs.help")}</span>
        {Object.keys(pref).length > 0 && <button className="btn sm" onClick={() => setPref(id, { ctx: undefined, temp: undefined, topP: undefined, topK: undefined, minP: undefined, repeat: undefined, maxTokens: undefined, think: undefined, effort: undefined, note: undefined })} data-testid="mp-reset-all">{t("mprefs.resetAll")}</button>}
      </div>
    </div>
  );
}

interface Props {
  engine: EngineStatus;
  models: LocalModel[];
  loadingId: string | null;
  onLoad: (m: LocalModel) => void;
  onUnload: () => Promise<void> | void;
  /** If given, a model the user imports is started right away (which also runs the quick tool check on it). */
  onLoadByName?: (fileName: string) => Promise<void>;
  /** Where "Search Hugging Face" goes (shown in the empty state). */
  onSearch?: () => void;
}

const pctOf = (done: number, total: number) => (total > 1 ? Math.min(100, Math.round((done / total) * 100)) : 0);

/** Downloads that are running or failed right now. The same on every screen (shared store). */
export function DownloadsNow() {
  const t = useT();
  const { downloads } = useEngineStore();
  const items = Object.values(downloads);
  if (items.length === 0) return null;
  return (
    <div className="set-card" data-testid="downloads-now">
      <div className="label">{t("models.downloadsNow")}</div>
      {items.map((d) => (
        <div key={d.id} className="file-row">
          <div className="mi-main"><div className="mi-title mono" title={d.id}>{d.id.split("/").pop()}</div>{d.state === "error" && <div className="err-inline">{d.error}</div>}</div>
          {d.state === "running"
            ? <button className="btn sm" onClick={() => void cancelDownload(d.id)}>{t("models.cancel")} {pctOf(d.done, d.total)}%</button>
            : <button className="btn sm" onClick={() => dismissDownload(d.id)}>{t("models.dismiss")}</button>}
          {d.state === "running" && <div className="bar full"><i style={{ width: pctOf(d.done, d.total) + "%" }} /></div>}
          {d.state === "running" && <div className="full"><ProgressDetails done={d.done} total={d.total} rate={d.rate} /></div>}
        </div>
      ))}
    </div>
  );
}

function ModelCapsFor({ id, vision, tpl, thinks, effort }: { id: string; vision?: boolean; tpl?: boolean | null; thinks?: boolean; effort?: boolean }) { const tools = useToolsOk(id, tpl); return <ModelCaps tools={tools} vision={vision} thinks={thinks} effort={effort} />; }

/** Every model on this PC (downloaded and imported): load, unload, speed test, settings, show in folder, delete. */
export function ModelList(p: Props) {
  const t = useT();
  const [prefsOpen, setPrefsOpen] = useState<string | null>(null);
  const [bench, setBench] = useState<{ gen: string; prompt: string } | "running" | null>(null);
  const [selfTest, setSelfTest] = useState<{ done: number; total: number } | SelfTestReport | null>(null);

  const remove = async (m: LocalModel) => {
    if (!(await confirmDialog(m.external ? t("models.confirmRemove") : t("models.confirmDelete"), m.external ? t("models.remove") : t("models.delete")))) return;
    await deleteModel(m);
  };
  const importFile = async () => {
    const f = await importModel();
    if (!f) return;
    toast.ok(t(p.onLoadByName ? "models.imported.ok" : "models.imported.ok2"));
    if (p.onLoadByName && p.engine.installed && p.loadingId === null) {
      try { await p.onLoadByName(f.split(/[\\/]/).pop() ?? f); } catch (e) { toast.error(cleanError(e)); }
    }
  };
  const runSelfTest = async () => {
    setSelfTest({ done: 0, total: 30 });
    try {
      const id = p.engine.model;
      await backend.selfTest((e) => {
        setSelfTest(e.type === "progress" ? { done: e.done, total: e.total } : e.report);
        if (e.type === "done" && id) { const all = parseScores(getSettings().toolScores); all[id] = { correct: e.report.correct, total: e.report.total, at: Date.now() }; setSetting("toolScores", JSON.stringify(all)); }
      });
    } catch (e) { setSelfTest(null); if (!String(e).includes("cancelled")) toast.error(cleanError(e)); }
  };
  const runBench = async () => {
    setBench("running");
    try { const b = await backend.benchmark(); setBench({ gen: b.gen_tps.toFixed(1), prompt: b.prompt_tps.toFixed(0) }); }
    catch (e) { setBench(null); toast.error(cleanError(e)); }
  };

  return (
    <section data-testid="model-list">
      <div className="sec-head"><h3>{t("models.installed")}</h3><div className="row gap"><button className="btn sm" data-testid="open-models-folder" onClick={() => void backend.openModelsFolder().catch((e) => toast.error(cleanError(e)))}><Icon name="folderOpen" size={14} />{t("models.openFolder")}</button><button className="btn sm" onClick={() => void importFile()}><Icon name="plus" size={14} />{t("models.import")}</button></div></div>
      <DownloadsNow />
      {p.models.length === 0 && <><div className="empty-note">{t("models.noneInstalled")}</div><div className="rec-grid"><HelpCard onSearch={p.onSearch} testId="models-empty" /></div></>}
      {p.models.map((m) => {
        const active = p.engine.running && p.engine.model === m.id;
        return (
          <div key={m.path} className="card model-card" data-testid="model-card">
            <div className="row model-row">
              <div className="mi-main"><div className="mi-title" title={m.path}>{prettyModel(m.id)}{isUncensored(m.id) && <span className="pill unc tiny">{t("model.uncensored")}</span>}<ModelCapsFor id={m.id} vision={m.vision} tpl={m.tools} thinks={m.thinks} effort={m.effort} /><ToolBadge id={m.id} /></div><div className="muted">{fmtBytes(m.size_bytes)} · {m.external ? t("models.imported") : t("models.downloaded")} · <span className="mono">{m.id}</span></div></div>
              <div className="row gap">
                {active ? <button className="btn sm" onClick={() => void p.onUnload()}>{t("models.unload")}</button>
                  : <button className="btn-primary sm" disabled={!p.engine.installed || p.loadingId !== null} onClick={() => p.onLoad(m)}>{p.loadingId === m.id ? t("picker.loading") : t("models.load")}</button>}
                {active && <span className="pill ok">{t("models.loaded")}</span>}
                {active && <button className="btn sm" disabled={bench === "running"} onClick={() => void runBench()}><Icon name="bolt" size={13} />{bench === "running" ? t("bench.running") : t("bench.run")}</button>}
                {active && (selfTest && "done" in selfTest
                  ? <button className="btn sm" onClick={() => void backend.cancelChat()}><span className="spin sm" />{t("selftest.running", { done: selfTest.done, total: selfTest.total })}</button>
                  : <button className="btn sm" disabled={bench === "running"} onClick={() => void runSelfTest()} title={t("selftest.help")}><Icon name="check" size={13} />{t("selftest.run")}</button>)}
                {active && bench && bench !== "running" && <span className="pill blue" title={t("bench.result", bench)}>{bench.gen} tok/s</span>}
                <button className={"icon-btn" + (prefsOpen === m.path ? " active" : "")} onClick={() => setPrefsOpen((o) => (o === m.path ? null : m.path))} aria-expanded={prefsOpen === m.path} aria-label={t("mprefs.title")} title={t("mprefs.title")}><Icon name="settings" size={16} /></button>
                {m.external && <button className="icon-btn" onClick={() => void addImageFile(m.path)} aria-label={t("models.mmproj.button")} title={t(m.vision ? "models.mmproj.change" : "models.mmproj.button")} data-testid="model-image-file"><Icon name="image" size={16} /></button>}
                <button className="icon-btn" onClick={() => void backend.revealModel(m.path).catch((e) => toast.error(cleanError(e)))} aria-label={t("models.showFolder")} title={t("models.showFolder")}><Icon name="folderOpen" size={16} /></button>
                <button className="icon-btn" onClick={() => void remove(m)} aria-label={m.external ? t("models.remove") : t("models.delete")} title={m.external ? t("models.remove") : t("models.delete")} data-testid="model-delete"><Icon name="trash" size={16} /></button>
              </div>
            </div>
            {prefsOpen === m.path && <ModelPrefsEditor m={m} />}
            {active && selfTest && "results" in selfTest && <SelfTestView report={selfTest} onClose={() => setSelfTest(null)} />}
          </div>
        );
      })}
    </section>
  );
}
