import { useState } from "react";
import { Recommended } from "../components/Recommended";
import { Icon } from "../lib/icons";
import { backend } from "../lib/backend";
import { setSetting } from "../lib/settings";
import { toast, cleanError } from "../lib/toast";
import type { EngineStatus, Hardware } from "../lib/types";
import { useT } from "../lib/useT";

interface Props {
  hw: Hardware | null;
  engine: EngineStatus;
  onLoadModel: (fileName: string) => Promise<void>;
  onDone: () => void;
  onImported: () => Promise<void>;
}

export function Welcome({ hw, engine, onLoadModel, onDone, onImported }: Props) {
  const t = useT();
  const finish = () => { setSetting("welcomeDone", true); onDone(); };
  const [own, setOwn] = useState<string | null>(null); // progress text while the engine installs
  // "I have my own model": install only the engine (if needed), then add the user's .gguf and start it.
  const importOwn = async () => {
    try {
      const f = await backend.pickGguf();
      if (!f) return;
      if (!engine.installed) {
        setOwn(t("welcome.own.engine"));
        await backend.engineInstall("auto", (e) => setOwn(`${t("welcome.own.engine")} ${e.total > 1 ? Math.round((e.done / e.total) * 100) + "%" : ""}`));
      }
      setOwn(t("welcome.own.adding"));
      await backend.importModel(f);
      await onImported();
      setOwn(t("picker.loading"));
      await onLoadModel(f.split(/[\\/]/).pop() ?? f);
      finish();
    } catch (e) { toast.error(cleanError(e)); setOwn(null); }
  };
  const engineOnly = async () => {
    try {
      setOwn(t("welcome.own.engine"));
      await backend.engineInstall("auto", (e) => setOwn(`${t("welcome.own.engine")} ${e.total > 1 ? Math.round((e.done / e.total) * 100) + "%" : ""}`));
      await onImported();
      toast.ok(t("setup.done"));
      setOwn(null);
    } catch (e) { toast.error(cleanError(e)); setOwn(null); }
  };
  return (
    <div className="welcome">
      <div className="welcome-inner">
        <img src="/logo.png" alt="" className="welcome-logo" />
        <h1>{t("welcome.title")}</h1>
        <p className="muted">{t("welcome.sub")}</p>
        {hw && <div className="pc-chip"><b>{t("welcome.pc")}:</b> {hw.cpu_name || "CPU"} · {Math.round(hw.ram_mb / 1024)} GB RAM · {hw.gpu_name ? `${hw.gpu_name} (${Math.round(hw.vram_mb / 1024)} GB)` : t("models.noGpu")}</div>}
        <h3>{t("welcome.recommended")}</h3>
        <Recommended engineInstalled={engine.installed} onLoadModel={onLoadModel} onFinished={finish} />
        <div className="welcome-own">
          <button className="btn-primary big" disabled={own !== null} onClick={() => void importOwn()}>
            {own !== null ? <><span className="spin" />{own}</> : <><Icon name="folder" size={18} />{t("welcome.import")}</>}
          </button>
          <div className="welcome-foot">
            {!engine.installed && <button className="link-btn" disabled={own !== null} onClick={() => void engineOnly()}>{t("welcome.engineOnly")}</button>}
            <button className="link-btn" disabled={own !== null} onClick={finish}>{t("welcome.skip")}</button>
          </div>
        </div>
      </div>
    </div>
  );
}
