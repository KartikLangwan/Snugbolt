import { useEffect, useState } from "react";
import { parsePrefs, setPref } from "../lib/modelPrefs";
import type { SelfTestReport } from "../lib/types";
import { getSettings, setSetting, useSettings } from "../lib/settings";
import { parseScores } from "../lib/toolTest";
import { ToolBadge, fitUi, fmtBytes, prettyModel } from "../components/ModelPicker";
import { Recommended } from "../components/Recommended";
import { backend, type Fit } from "../lib/backend";
import { Icon } from "../lib/icons";
import { toast } from "../lib/toast";
import type { DownloadEvent, EngineStatus, Hardware, HfFile, HfModel, InstallEvent, LocalModel } from "../lib/types";
import { useT } from "../lib/useT";

interface Props {
  engine: EngineStatus;
  models: LocalModel[];
  hw: Hardware | null;
  loadingId: string | null;
  onLoad: (m: LocalModel) => void;
  onUnload: () => Promise<void> | void;
  onBack: () => void;
  refresh: () => Promise<void>;
  onLoadByName: (fileName: string) => Promise<void>;
}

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

function ModelPrefsEditor({ id }: { id: string }) {
  const t = useT();
  const s = useSettings(); // re-render when prefs change
  const pref = parsePrefs(String(s.modelPrefs || "{}"))[id] ?? {};
  const num = (v: string, min: number, max: number) => { const n = Number(v); return v === "" || Number.isNaN(n) ? undefined : Math.min(max, Math.max(min, n)); };
  return (
    <div className="model-prefs">
      <label>{t("set.context")}<input type="number" min={1024} max={131072} step={1024} placeholder={String(s.context)} value={pref.ctx ?? ""} onChange={(e) => setPref(id, { ctx: num(e.target.value, 1024, 131072) })} /></label>
      <label>{t("set.temperature")}<input type="number" min={0} max={2} step={0.1} placeholder={String(s.temperature)} value={pref.temp ?? ""} onChange={(e) => setPref(id, { temp: num(e.target.value, 0, 2) })} /></label>
      <span className="muted">{t("mprefs.help")}</span>
    </div>
  );
}

export function ModelsScreen(p: Props) {
  const t = useT();
  const [prefsOpen, setPrefsOpen] = useState<string | null>(null);
  const [backendChoice, setBackendChoice] = useState("auto");
  const [reinstall, setReinstall] = useState(false);
  const [install, setInstall] = useState<InstallEvent | null>(null);
  const [installErr, setInstallErr] = useState("");
  const [q, setQ] = useState("");
  const [results, setResults] = useState<HfModel[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchErr, setSearchErr] = useState("");
  const [openRepo, setOpenRepo] = useState<string | null>(null);
  const [files, setFiles] = useState<HfFile[]>([]);
  const [dl, setDl] = useState<Record<string, DownloadEvent>>({});
  const [fits, setFits] = useState<Record<string, Fit>>({});
  const [bench, setBench] = useState<{ gen: string; prompt: string } | "running" | null>(null);

  const vram = (p.hw?.vram_mb ?? 0) * 1024 * 1024;
  const ram = (p.hw?.ram_mb ?? 8192) * 1024 * 1024;
  useEffect(() => { void Promise.all(files.map(async (f) => [f.name, await backend.modelFit(f.size_bytes, vram, ram)] as const)).then((r) => setFits((x) => ({ ...x, ...Object.fromEntries(r) }))); }, [files, vram, ram]);

  const doInstall = async () => {
    setInstallErr("");
    setInstall({ stage: "check", done: 0, total: 0 });
    try { if (p.engine.running) await p.onUnload(); await backend.engineInstall(backendChoice, setInstall); await p.refresh(); setReinstall(false); toast.ok(t("setup.done")); } catch (e) { setInstallErr(String(e)); }
    setInstall(null);
  };
  const search = async () => {
    setSearching(true); setSearchErr(""); setOpenRepo(null);
    try { setResults(await backend.hfSearch(q)); } catch (e) { setSearchErr(String(e)); }
    setSearching(false);
  };
  useEffect(() => { void search(); /* initial popular list */ // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const openFiles = async (repo: string) => {
    if (openRepo === repo) { setOpenRepo(null); return; }
    setOpenRepo(repo); setFiles([]);
    try { setFiles(await backend.hfFiles(repo)); } catch (e) { setSearchErr(String(e)); }
  };
  const download = async (repo: string, file: string) => {
    const id = `${repo}/${file}`;
    try { await backend.downloadModel(repo, file, (e) => setDl((x) => ({ ...x, [id]: e }))); await p.refresh(); } catch (e) { if (!String(e).includes("cancelled")) toast.error(String(e)); }
  };
  const remove = async (m: LocalModel) => {
    if (!m.external && !window.confirm(t("models.confirmDelete"))) return;
    try {
      if (p.engine.model === m.id) await p.onUnload(); // a loaded file is locked on Windows
      await backend.deleteModel(m.path);
    } catch (e) { toast.error(String(e)); }
    await p.refresh();
  };
  // An imported model is started right away, which also runs the quick tool check on it.
  const importFile = async () => {
    const f = await backend.pickGguf();
    if (!f) return;
    try {
      await backend.importModel(f);
      await p.refresh();
      const name = f.split(/[\\/]/).pop() ?? f;
      toast.ok(t("models.imported.ok"));
      if (p.engine.installed && p.loadingId === null) await p.onLoadByName(name);
    } catch (e) { setSearchErr(String(e)); }
  };

  const [selfTest, setSelfTest] = useState<{ done: number; total: number } | SelfTestReport | null>(null);
  const runSelfTest = async () => {
    setSelfTest({ done: 0, total: 30 });
    try {
      const id = p.engine.model;
      await backend.selfTest((e) => {
        setSelfTest(e.type === "progress" ? { done: e.done, total: e.total } : e.report);
        if (e.type === "done" && id) { const all = parseScores(getSettings().toolScores); all[id] = { correct: e.report.correct, total: e.report.total, at: Date.now() }; setSetting("toolScores", JSON.stringify(all)); }
      });
    } catch (e) { setSelfTest(null); if (!String(e).includes("cancelled")) toast.error(String(e)); }
  };
  const runBench = async () => {
    setBench("running");
    try { const b = await backend.benchmark(); setBench({ gen: b.gen_tps.toFixed(1), prompt: b.prompt_tps.toFixed(0) }); }
    catch (e) { setBench(null); toast.error(String(e)); }
  };

  const pct = (e?: DownloadEvent) => (e && e.total > 1 ? Math.min(100, Math.round((e.done / e.total) * 100)) : 0);
  const stageLabel = install ? `${t("models.installing")} ${install.total > 1 ? Math.round((install.done / install.total) * 100) + "%" : ""}` : "";

  return (
    <div className="page-screen">
      <div className="page-top"><button className="icon-btn" onClick={p.onBack} aria-label={t("nav.back")} title={t("nav.back")}><Icon name="back" /></button><h1>{t("models.title")}</h1></div>
      <div className="page-scroll"><div className="page">
        <section className="card">
          <div className="row">
            <div><div className="card-title">{t("models.engine")}</div>
              <div className="muted">{p.engine.installed ? t("models.engine.ready", { v: p.engine.version ?? "" }) : t("models.engine.missing")}</div></div>
            <div className="row gap">
              {(!p.engine.installed || reinstall) && (
                <select value={backendChoice} onChange={(e) => setBackendChoice(e.target.value)} aria-label={t("models.engine.backend")} disabled={!!install}>
                  <option value="auto">{t("models.engine.auto")}</option><option value="cuda">CUDA (NVIDIA)</option><option value="vulkan">Vulkan</option><option value="cpu">CPU</option>
                </select>
              )}
              {(!p.engine.installed || reinstall) && <button className="btn-primary" disabled={!!install} onClick={() => void doInstall()}><Icon name="download" size={16} />{install ? stageLabel : p.engine.installed ? t("models.engine.reinstall") : t("setup.install")}</button>}
              {p.engine.installed && !reinstall && <><span className="pill ok"><Icon name="check" size={13} />{t("setup.done")}</span><button className="btn sm" onClick={() => setReinstall(true)}>{t("models.engine.reinstall")}</button></>}
            </div>
          </div>
          {install && <div className="bar"><i style={{ width: install.total > 1 ? `${Math.round((install.done / install.total) * 100)}%` : "8%" }} /></div>}
          {installErr && <div className="err-inline">{installErr}</div>}
          {p.hw && (
            <div className="hw-line muted"><Icon name="cpu" size={14} />{t("models.hardware")}: {p.hw.cpu_name || "CPU"} · {Math.round(p.hw.ram_mb / 1024)} GB RAM · {p.hw.gpu_name ? `${p.hw.gpu_name} (${Math.round(p.hw.vram_mb / 1024)} GB)` : t("models.noGpu")}</div>
          )}
        </section>

        <section>
          <div className="sec-head"><h3>{t("models.installed")}</h3><button className="btn sm" onClick={() => void importFile()}><Icon name="plus" size={14} />{t("models.import")}</button></div>
          {p.models.length === 0 && <div className="empty-note">{t("models.noneInstalled")}</div>}
          {p.models.map((m) => {
            const active = p.engine.running && p.engine.model === m.id;
            return (
              <div key={m.path} className="card model-card">
              <div className="row model-row">
                <div className="mi-main"><div className="mi-title" title={m.id}>{prettyModel(m.id)}{isUncensored(m.id) && <span className="pill unc tiny">{t("model.uncensored")}</span>}<ToolBadge id={m.id} />{m.vision && <span className="vis-mark" title={t("model.vision")}><Icon name="eye" size={13} /> {t("model.vision")}</span>}</div><div className="muted">{fmtBytes(m.size_bytes)}{m.external ? ` · ${t("models.imported")}` : ""} · <span className="mono">{m.id}</span></div></div>
                <div className="row gap">
                  {active ? <button className="btn sm" onClick={p.onUnload}>{t("models.unload")}</button>
                    : <button className="btn-primary sm" disabled={!p.engine.installed || p.loadingId !== null} onClick={() => p.onLoad(m)}>{p.loadingId === m.id ? t("picker.loading") : t("models.load")}</button>}
                  {active && <span className="pill ok">{t("models.loaded")}</span>}
                  {active && <button className="btn sm" disabled={bench === "running"} onClick={() => void runBench()}><Icon name="bolt" size={13} />{bench === "running" ? t("bench.running") : t("bench.run")}</button>}
                  {active && (selfTest && "done" in selfTest
                    ? <button className="btn sm" onClick={() => void backend.cancelChat()}><span className="spin sm" />{t("selftest.running", { done: selfTest.done, total: selfTest.total })}</button>
                    : <button className="btn sm" disabled={bench === "running"} onClick={() => void runSelfTest()} title={t("selftest.help")}><Icon name="check" size={13} />{t("selftest.run")}</button>)}
                  {active && bench && bench !== "running" && <span className="pill blue" title={t("bench.result", bench)}>{bench.gen} tok/s</span>}
                  <button className={"icon-btn" + (prefsOpen === m.id ? " active" : "")} onClick={() => setPrefsOpen((o) => (o === m.id ? null : m.id))} aria-expanded={prefsOpen === m.id} aria-label={t("mprefs.title")} title={t("mprefs.title")}><Icon name="settings" size={16} /></button>
                  <button className="icon-btn" onClick={() => void remove(m)} aria-label={m.external ? t("models.remove") : t("models.delete")} title={m.external ? t("models.remove") : t("models.delete")}><Icon name="trash" size={16} /></button>
                </div>
              </div>
              {prefsOpen === m.id && <ModelPrefsEditor id={m.id} />}
              {active && selfTest && "results" in selfTest && <SelfTestView report={selfTest} onClose={() => setSelfTest(null)} />}
              </div>
            );
          })}
        </section>

        <section>
          <div className="sec-head"><h3>{t("welcome.recommended")}</h3></div>
          <Recommended compact engineInstalled={p.engine.installed} onLoadModel={p.onLoadByName} onFinished={() => void p.refresh()} />
        </section>

        <section>
          <div className="sec-head"><h3>{t("models.discover")}</h3></div>
          <form className="searchrow" onSubmit={(e) => { e.preventDefault(); void search(); }}>
            <label className="searchbox big"><Icon name="search" size={16} /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("models.search")} aria-label={t("models.search")} /></label>
            <button className="btn-primary" type="submit" disabled={searching}>{t("models.searchBtn")}</button>
          </form>
          <div className="muted hint">{t("models.hint")}</div>
          {searchErr && <div className="err-inline">{searchErr}</div>}
          {results?.map((r) => (
            <div key={r.id} className="card hf">
              <button className="hf-head" onClick={() => void openFiles(r.id)}>
                <div className="mi-main"><div className="mi-title">{r.id}{isUncensored(r.id) && <span className="pill unc tiny">{t("model.uncensored")}</span>}{/(^|[-_.\/])(a\d+(\.\d+)?b|moe)([-_.]|$)/i.test(r.id) && <span className="pill moe tiny">MoE</span>}</div><div className="muted">{t("models.downloads", { n: r.downloads.toLocaleString() })} · ♥ {r.likes} · {r.updated}</div></div>
                <Icon name={openRepo === r.id ? "chevronDown" : "chevronRight"} size={16} />
              </button>
              {openRepo === r.id && (
                <div className="hf-files">
                  <div className="muted">{t("models.files")}</div>
                  {files.map((f) => {
                    const id = `${r.id}/${f.name}`;
                    const e = dl[id];
                    const running = e?.state === "running";
                    const have = p.models.some((m) => m.id === f.name);
                    const fit = fits[f.name] ? fitUi(fits[f.name], vram > 0) : null;
                    return (
                      <div key={f.name} className="file-row">
                        <div className="mi-main"><div className="mi-title">{f.name}</div><div className="muted">{fmtBytes(f.size_bytes)}</div></div>
                        {fit && <span className={"pill " + fit.cls}>{t(fit.key)}</span>}
                        {running ? <button className="btn sm" onClick={() => void backend.cancelDownload(id)}>{t("models.cancel")} {pct(e)}%</button>
                          : have || e?.state === "done" ? <span className="pill ok"><Icon name="check" size={13} />{t("models.installed")}</span>
                          : <button className="btn-primary sm" onClick={() => void download(r.id, f.name)}><Icon name="download" size={14} />{t("models.download")}</button>}
                        {running && <div className="bar full"><i style={{ width: pct(e) + "%" }} /></div>}
                        {e?.state === "error" && <div className="err-inline full">{e.error}</div>}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          ))}
        </section>
      </div></div>
    </div>
  );
}
