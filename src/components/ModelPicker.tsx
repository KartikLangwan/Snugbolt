import { useEffect, useState } from "react";
import { backend, inWeb, type Fit } from "../lib/backend";
import { Icon } from "../lib/icons";
import type { ProviderInfo } from "../lib/cloud";
import type { EngineStatus, Hardware, LocalModel } from "../lib/types";
import { tierOfFile } from "../lib/tiers";
import { useT } from "../lib/useT";
import type { Key } from "../i18n";
import { Popover } from "./Popover";
import { ModelCaps, useToolsOk } from "./ModelCaps";
import { InstallInline, installText } from "./EngineInstall";
import { isInstalling, useEngineStore } from "../lib/engineStore";
import { grade, scoreFor } from "../lib/toolTest";
import { useSettings } from "../lib/settings";

interface Props {
  engine: EngineStatus;
  models: LocalModel[];
  hw: Hardware | null;
  loadingId: string | null;
  onLoad: (m: LocalModel) => void;
  onUnload: () => void;
  onManage: () => void;
  onCancelLoad?: () => void;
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

/** "Qwen2.5-7B-Instruct-Q4_K_M.gguf" -> "Qwen2.5 7B Instruct · Q4_K_M": easier to read, the file name stays in the tooltip. */
export function prettyModel(file: string): string {
  const tier = tierOfFile(file);
  if (tier) return tier.name;
  const base = file.replace(/\.gguf$/i, "").replace(/-\d{5}-of-\d{5}$/i, "");
  const q = /[-_.](i?q\d[\w]*|f16|bf16|f32)$/i.exec(base);
  const name = (q ? base.slice(0, q.index) : base).replace(/[-_]+/g, " ").replace(/\s+/g, " ").trim();
  return q ? `${name} · ${q[1].toUpperCase()}` : name;
}

/** "Tools: good / weak / none" from the quick check, if this model was checked. */
export function ToolBadge({ id }: { id: string }) {
  const t = useT();
  useSettings(); // re-render when a score arrives
  const s = scoreFor(id);
  if (!s) return null;
  const g = grade(s);
  return <span className={"pill tiny " + (g === "good" ? "ok" : g === "weak" ? "warn" : "bad")} title={t("tooltest.help", { correct: s.correct, total: s.total })}>{t(`tooltest.${g}` as Key)}</span>;
}

function PickerCaps({ id, vision, tpl }: { id: string; vision?: boolean; tpl?: boolean | null }) { const tools = useToolsOk(id, tpl); return <ModelCaps tools={tools} vision={vision} />; }

export const fmtBytes = (n: number) => (n >= 1024 ** 3 ? `${(n / 1024 ** 3).toFixed(1)} GB` : `${Math.round(n / 1024 ** 2)} MB`);

export function ModelPicker({ engine, models, hw, loadingId, onLoad, onUnload, onManage, onCancelLoad, cloud = [], activeCloud = "", onPickCloud }: Props) {
  const t = useT();
  const [fits, setFits] = useState<Record<string, Fit>>({});
  useEffect(() => {
    if (!hw) return;
    void Promise.all(models.map(async (m) => [m.id, await backend.modelFit(m.size_bytes, hw.vram_mb * 1024 * 1024, hw.ram_mb * 1024 * 1024)] as const)).then((r) => setFits(Object.fromEntries(r)));
  }, [models, hw]);

  const usingCloud = activeCloud.includes("|");
  const activeInfo = usingCloud ? cloud.find((c) => activeCloud.startsWith(c.provider.id + "|")) : undefined;
  const remoteBadge = activeInfo?.lan ? t("badge.lan") : t("badge.cloud");
  const es = useEngineStore();
  const label = isInstalling(es) ? installText(t, es.install) : loadingId ? t("picker.loading") : usingCloud ? activeCloud.slice(activeCloud.indexOf("|") + 1) : engine.model ? prettyModel(engine.model) : t("picker.noModel");
  return (
    <Popover up align="right" width={340} trigger={({ open, toggle }) => (
      <button className={"chip model-chip" + (open ? " open" : "")} onClick={toggle} aria-haspopup="listbox">
        <span className={"dot " + (usingCloud ? "cloud" : engine.running ? "on" : "off")} />
        <span className="chip-t">{label}</span>{usingCloud && <span className={"pill tiny " + (activeInfo?.lan ? "ok" : "blue")}>{remoteBadge}</span>}
        <Icon name="chevronDown" size={14} />
      </button>
    )}>
      {(close) => (
        <div className="menu" role="listbox">
          {!engine.installed && <div className="menu-note"><InstallInline className="btn-primary sm" /></div>}
          {engine.installed && models.length === 0 && <div className="menu-note">{t("picker.empty")}</div>}
          {models.map((m) => {
            const active = !usingCloud && engine.running && engine.model === m.id;
            const f = fits[m.id] ? fitUi(fits[m.id], (hw?.vram_mb ?? 0) > 0) : null;
            return (
              <button key={m.path} role="option" aria-selected={active} className={"menu-item" + (active ? " active" : "")} disabled={!engine.installed || loadingId !== null} onClick={() => { close(); if (!active) onLoad(m); }}>
                <div className="mi-main"><div className="mi-title" title={m.id}>{prettyModel(m.id)}<PickerCaps id={m.id} vision={m.vision} tpl={m.tools} /></div><div className="mi-sub">{fmtBytes(m.size_bytes)}{active && engine.load_ms > 0 ? ` · ${t("picker.loaded", { ms: engine.load_ms })}` : ""}</div></div>
                <ToolBadge id={m.id} />
                {f && <span className={"pill " + f.cls}>{t(f.key)}</span>}
                {active && <Icon name="check" size={16} />}
              </button>
            );
          })}
          {cloud.filter((c) => (c.has_key || c.needs_key === false) && c.provider.models.length > 0).map((c) => (
            <div key={c.provider.id}>
              <div className="menu-sep" />
              <div className="menu-head"><Icon name={c.lan ? "cpu" : "globe"} size={13} />{c.provider.name}<span className={"pill tiny " + (c.lan ? "ok" : "blue")}>{c.lan ? t("badge.lan") : t("badge.cloud")}</span></div>
              {c.provider.models.map((m) => {
                const on = activeCloud === `${c.provider.id}|${m}`;
                return (
                  <button key={m} role="option" aria-selected={on} className={"menu-item" + (on ? " active" : "")} onClick={() => { close(); onPickCloud?.(c.provider.id, m); }}>
                    <div className="mi-main"><div className="mi-title">{m}</div><div className="mi-sub">{c.lan ? t("picker.lanSub") : t("picker.cloudSub")}</div></div>
                    {on && <Icon name="check" size={16} />}
                  </button>
                );
              })}
            </div>
          ))}
          <div className="menu-sep" />
          {loadingId && onCancelLoad && <button className="menu-item" onClick={() => { close(); onCancelLoad(); }}><Icon name="x" size={16} /><span>{t("picker.cancelLoad")}</span></button>}
          {engine.running && <button className="menu-item" onClick={() => { close(); onUnload(); }}><Icon name="x" size={16} /><span>{t("picker.unload")}</span></button>}
          {!inWeb && <button className="menu-item" onClick={() => { close(); onManage(); }}><Icon name="cpu" size={16} /><span>{t("picker.manage")}</span></button>}
        </div>
      )}
    </Popover>
  );
}
