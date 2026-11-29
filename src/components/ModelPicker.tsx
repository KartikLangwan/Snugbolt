import { useEffect, useState } from "react";
import { backend, type Fit } from "../lib/backend";
import { Icon } from "../lib/icons";
import type { ProviderInfo } from "../lib/cloud";
import type { EngineStatus, Hardware, LocalModel } from "../lib/types";
import { useT } from "../lib/useT";
import type { Key } from "../i18n";
import { Popover } from "./Popover";

interface Props {
  engine: EngineStatus;
  models: LocalModel[];
  hw: Hardware | null;
  loadingId: string | null;
  onLoad: (m: LocalModel) => void;
  onUnload: () => void;
  onManage: () => void;
  /** Cloud providers that have a key. Secondary to local models. */
  cloud?: ProviderInfo[];
  /** "providerId|model" when a cloud model is selected. */
  activeCloud?: string;
  onPickCloud?: (provider: string, model: string) => void;
}

export const FIT_UI: Record<Fit, { key: Key; cls: string }> = {
  gpu: { key: "model.fit.gpu", cls: "ok" },
  tight: { key: "model.fit.tight", cls: "warn" },
  partial: { key: "model.fit.partial", cls: "warn" },
  too_big: { key: "model.fit.tooBig", cls: "bad" },
};

/** On a PC without a graphics card "partial" is simply how every model runs, so it is not a warning. */
export function fitUi(fit: Fit, hasGpu: boolean): { key: Key; cls: string } {
  return fit === "partial" && !hasGpu ? { key: "model.fit.cpu", cls: "ok" } : FIT_UI[fit];
}

export const fmtBytes = (n: number) => (n >= 1024 ** 3 ? `${(n / 1024 ** 3).toFixed(1)} GB` : `${Math.round(n / 1024 ** 2)} MB`);

export function ModelPicker({ engine, models, hw, loadingId, onLoad, onUnload, onManage, cloud = [], activeCloud = "", onPickCloud }: Props) {
  const t = useT();
  const [fits, setFits] = useState<Record<string, Fit>>({});
  useEffect(() => {
    if (!hw) return;
    void Promise.all(models.map(async (m) => [m.id, await backend.modelFit(m.size_bytes, hw.vram_mb * 1024 * 1024, hw.ram_mb * 1024 * 1024)] as const)).then((r) => setFits(Object.fromEntries(r)));
  }, [models, hw]);

  const usingCloud = activeCloud.includes("|");
  const label = loadingId ? t("picker.loading") : usingCloud ? activeCloud.slice(activeCloud.indexOf("|") + 1) : engine.model ?? t("picker.noModel");
  return (
    <Popover up align="right" width={340} trigger={({ open, toggle }) => (
      <button className={"chip model-chip" + (open ? " open" : "")} onClick={toggle} aria-haspopup="listbox">
        <span className={"dot " + (usingCloud ? "cloud" : engine.running ? "on" : "off")} />
        <span className="chip-t">{label}</span>{usingCloud && <span className="pill blue tiny">{t("badge.cloud")}</span>}
        <Icon name="chevronDown" size={14} />
      </button>
    )}>
      {(close) => (
        <div className="menu" role="listbox">
          {!engine.installed && <button className="menu-item" onClick={() => { close(); onManage(); }}><Icon name="download" size={16} /><span>{t("picker.installEngine")}</span></button>}
          {engine.installed && models.length === 0 && <div className="menu-note">{t("picker.empty")}</div>}
          {models.map((m) => {
            const active = !usingCloud && engine.running && engine.model === m.id;
            const f = fits[m.id] ? fitUi(fits[m.id], (hw?.vram_mb ?? 0) > 0) : null;
            return (
              <button key={m.id} role="option" aria-selected={active} className={"menu-item" + (active ? " active" : "")} disabled={!engine.installed || loadingId !== null} onClick={() => { close(); if (!active) onLoad(m); }}>
                <div className="mi-main"><div className="mi-title">{m.id.replace(/\.gguf$/i, "")}{m.vision && <span className="vis-mark" title={t("model.vision")} aria-label={t("model.vision")}><Icon name="eye" size={13} /></span>}</div><div className="mi-sub">{fmtBytes(m.size_bytes)}{active && engine.load_ms > 0 ? ` · ${t("picker.loaded", { ms: engine.load_ms })}` : ""}</div></div>
                {f && <span className={"pill " + f.cls}>{t(f.key)}</span>}
                {active && <Icon name="check" size={16} />}
              </button>
            );
          })}
          {cloud.filter((c) => c.has_key && c.provider.models.length > 0).map((c) => (
            <div key={c.provider.id}>
              <div className="menu-sep" />
              <div className="menu-head"><Icon name="globe" size={13} />{c.provider.name}<span className="pill blue tiny">{t("badge.cloud")}</span></div>
              {c.provider.models.map((m) => {
                const on = activeCloud === `${c.provider.id}|${m}`;
                return (
                  <button key={m} role="option" aria-selected={on} className={"menu-item" + (on ? " active" : "")} onClick={() => { close(); onPickCloud?.(c.provider.id, m); }}>
                    <div className="mi-main"><div className="mi-title">{m}</div><div className="mi-sub">{t("picker.cloudSub")}</div></div>
                    {on && <Icon name="check" size={16} />}
                  </button>
                );
              })}
            </div>
          ))}
          <div className="menu-sep" />
          {engine.running && <button className="menu-item" onClick={() => { close(); onUnload(); }}><Icon name="x" size={16} /><span>{t("picker.unload")}</span></button>}
          <button className="menu-item" onClick={() => { close(); onManage(); }}><Icon name="cpu" size={16} /><span>{t("picker.manage")}</span></button>
        </div>
      )}
    </Popover>
  );
}
