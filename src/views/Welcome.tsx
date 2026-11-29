import { Recommended } from "../components/Recommended";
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
  const importOwn = async () => {
    try {
      const f = await backend.pickGguf();
      if (f) { await backend.importModel(f); await onImported(); finish(); }
    } catch (e) { toast.error(cleanError(e)); }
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
        <div className="welcome-foot">
          <button className="link-btn" onClick={() => void importOwn()}>{t("welcome.import")}</button>
          <button className="link-btn" onClick={finish}>{t("welcome.skip")}</button>
        </div>
      </div>
    </div>
  );
}
