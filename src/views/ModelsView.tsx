import { useEffect, useState } from "react";
import { backend, type Fit } from "../lib/backend";
import { useT } from "../lib/useT";
import type { Key } from "../i18n";

const GB = 1024 ** 3;
// Sample entries only (Phase 3 replaces these with live Hugging Face results).
const SAMPLES = [
  { name: "Example-3B-Instruct", sub: "GGUF · Q4 · 2.0 GB", bytes: 2.0 * GB },
  { name: "Example-7B-Chat", sub: "GGUF · Q4 · 4.5 GB", bytes: 4.5 * GB },
  { name: "Example-9B", sub: "GGUF · Q4 · 5.5 GB", bytes: 5.5 * GB },
  { name: "Example-32B", sub: "GGUF · Q4 · 19 GB", bytes: 19 * GB },
];
// Sample hardware: the target PC (6 GB GPU, 16 GB RAM). Phase 2 reads the real values.
const VRAM = 6 * GB;
const RAM = 16 * GB;

const FIT_UI: Record<Fit, { key: Key; cls: string }> = {
  gpu: { key: "models.fit.gpu", cls: "ok" },
  tight: { key: "models.fit.tight", cls: "warn" },
  partial: { key: "models.fit.partial", cls: "warn" },
  too_big: { key: "models.fit.tooBig", cls: "bad" },
};

export function ModelsView() {
  const t = useT();
  const [fits, setFits] = useState<Fit[]>([]);
  useEffect(() => { void Promise.all(SAMPLES.map((s) => backend.modelFit(s.bytes, VRAM, RAM))).then(setFits); }, []);

  return (
    <div className="page">
      <div className="row">
        <input className="search" disabled placeholder={t("models.search")} aria-label={t("models.search")} />
        <button className="btn" disabled style={{ whiteSpace: "nowrap" }}>{t("models.import")}</button>
      </div>
      <div className="banner" style={{ margin: 0 }}>{t("models.sample")} · {t("models.searchSoon")}</div>
      {SAMPLES.map((s, i) => {
        const f = fits[i] ? FIT_UI[fits[i]] : null;
        return (
          <div key={s.name} className="card row">
            <div>
              <div className="model-name">{s.name} {f && <span className={"pill " + f.cls}>{t(f.key)}</span>}</div>
              <div className="muted">{s.sub}</div>
            </div>
            <button className="btn-primary" disabled>{t("models.download")}</button>
          </div>
        );
      })}
    </div>
  );
}
