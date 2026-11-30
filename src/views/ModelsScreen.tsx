import { useEffect, useState } from "react";
import { fitUi, fmtBytes } from "../components/ModelPicker";
import { EngineCard } from "../components/EngineInstall";
import { ModelList, isUncensored } from "../components/ModelList";
import { ProgressDetails } from "../components/ProgressDetails";
import { Recommended } from "../components/Recommended";
import { backend, type Fit } from "../lib/backend";
import { cancelDownload, downloadModel, useEngineStore } from "../lib/engineStore";
import { Icon } from "../lib/icons";
import { toast, cleanError } from "../lib/toast";
import type { EngineStatus, Hardware, HfFile, HfModel, LocalModel } from "../lib/types";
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

export { isUncensored };

export function ModelsScreen(p: Props) {
  const t = useT();
  const { downloads } = useEngineStore();
  const [q, setQ] = useState("");
  const [results, setResults] = useState<HfModel[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchErr, setSearchErr] = useState("");
  const [openRepo, setOpenRepo] = useState<string | null>(null);
  const [files, setFiles] = useState<HfFile[]>([]);
  const [fits, setFits] = useState<Record<string, Fit>>({});

  const vram = (p.hw?.vram_mb ?? 0) * 1024 * 1024;
  const ram = (p.hw?.ram_mb ?? 8192) * 1024 * 1024;
  useEffect(() => { void Promise.all(files.map(async (f) => [f.name, await backend.modelFit(f.size_bytes, vram, ram)] as const)).then((r) => setFits((x) => ({ ...x, ...Object.fromEntries(r) }))); }, [files, vram, ram]);

  const search = async () => {
    setSearching(true); setSearchErr(""); setOpenRepo(null);
    try { setResults(await backend.hfSearch(q)); } catch (e) { setSearchErr(cleanError(e)); }
    setSearching(false);
  };
  useEffect(() => { void search(); /* initial popular list */ // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const openFiles = async (repo: string) => {
    if (openRepo === repo) { setOpenRepo(null); return; }
    setOpenRepo(repo); setFiles([]);
    try { setFiles(await backend.hfFiles(repo)); } catch (e) { setSearchErr(cleanError(e)); }
  };
  const download = async (repo: string, file: string) => {
    try { await downloadModel(repo, file); } catch (e) { if (!String(e).includes("cancelled")) toast.error(cleanError(e)); }
  };

  const pct = (e?: { done: number; total: number }) => (e && e.total > 1 ? Math.min(100, Math.round((e.done / e.total) * 100)) : 0);

  return (
    <div className="page-screen">
      <div className="page-top"><button className="icon-btn" onClick={p.onBack} aria-label={t("nav.back")} title={t("nav.back")}><Icon name="back" /></button><h1>{t("models.title")}</h1></div>
      <div className="page-scroll"><div className="page">
        <EngineCard />
        {p.hw && <div className="hw-line muted"><Icon name="cpu" size={14} />{t("models.hardware")}: {p.hw.cpu_name || "CPU"} · {Math.round(p.hw.ram_mb / 1024)} GB RAM · {p.hw.gpu_name ? `${p.hw.gpu_name} (${Math.round(p.hw.vram_mb / 1024)} GB)` : t("models.noGpu")}</div>}

        <ModelList engine={p.engine} models={p.models} loadingId={p.loadingId} onLoad={p.onLoad} onUnload={p.onUnload} onLoadByName={p.onLoadByName} onSearch={() => document.getElementById("hf-discover")?.scrollIntoView({ behavior: "smooth" })} />

        <section>
          <div className="sec-head"><h3>{t("welcome.recommended")}</h3></div>
          <Recommended compact engineInstalled={p.engine.installed} onLoadModel={p.onLoadByName} onFinished={() => void p.refresh()} onSearch={() => document.getElementById("hf-discover")?.scrollIntoView({ behavior: "smooth" })} />
        </section>

        <section>
          <div className="sec-head" id="hf-discover"><h3>{t("models.discover")}</h3></div>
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
                    const e = downloads[id];
                    const running = e?.state === "running";
                    const have = p.models.some((m) => m.id === f.name);
                    const fit = fits[f.name] ? fitUi(fits[f.name], vram > 0) : null;
                    return (
                      <div key={f.name} className="file-row">
                        <div className="mi-main"><div className="mi-title">{f.name}</div><div className="muted">{fmtBytes(f.size_bytes)}</div></div>
                        {fit && <span className={"pill " + fit.cls}>{t(fit.key)}</span>}
                        {running ? <button className="btn sm" onClick={() => void cancelDownload(id)}>{t("models.cancel")} {pct(e)}%</button>
                          : have ? <span className="pill ok"><Icon name="check" size={13} />{t("models.installed")}</span>
                          : <button className="btn-primary sm" onClick={() => void download(r.id, f.name)}><Icon name="download" size={14} />{t("models.download")}</button>}
                        {running && <div className="bar full"><i style={{ width: pct(e) + "%" }} /></div>}
                        {running && <div className="full"><ProgressDetails done={e.done} total={e.total} rate={e.rate} /></div>}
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
