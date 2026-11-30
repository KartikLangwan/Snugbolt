import { assess, fmtGb } from "../lib/resources";
import { grade, scoreFor } from "../lib/toolTest";
import { useSettings } from "../lib/settings";
import { Icon } from "../lib/icons";
import type { LocalModel, SystemUsage, ThermalStatus } from "../lib/types";
import { useT } from "../lib/useT";

const k = (n: number) => `${Math.round(n / 1024)}k`;

/** Honest warnings above the message box: low memory (and whether the context window or the model is the cause) and a model that cannot use tools in Code mode. */
export function ResourceNotice({ usage, thermal, model, ctx, isCode, onSetCtx, onManage }: { usage: SystemUsage | null; thermal?: ThermalStatus | null; model?: LocalModel; ctx: number; isCode: boolean; onSetCtx: (n: number) => void; onManage: () => void }) {
  const t = useT();
  useSettings(); // re-render when a tool check finishes
  if (!model) return null;
  const a = usage ? assess(usage.ram_free_mb, usage.ram_total_mb, model.size_bytes, ctx) : null;
  const sc = scoreFor(model.id);
  const noTools = isCode && !!sc && grade(sc) === "none";
  const hot = thermal?.hot ? thermal : null;
  if ((!a || a.level === "ok") && !noTools && !hot) return null;
  return (
    <div className="res-notes" data-testid="res-notes">
      {a && a.level === "low" && (
        <div className="res-note warn" role="alert">
          <Icon name="alert" size={15} />
          <div>
            <b>{t("res.low", { free: fmtGb(a.freeMb * 1024 ** 2) })}</b>{" "}
            {a.cause === "context" ? t("res.cause.context", { ctx: k(ctx), kv: a.kvGb.toFixed(1) }) : t("res.cause.model", { size: fmtGb(model.size_bytes) })}
            <div className="row gap" style={{ justifyContent: "flex-start", marginTop: 6 }}>
              {a.cause === "context" && a.fixCtx && <button className="btn sm" onClick={() => onSetCtx(a.fixCtx!)}>{t("res.lowerCtx", { n: k(a.fixCtx) })}</button>}
              {a.cause === "model" && <button className="btn sm" onClick={onManage}>{t("res.smaller")}</button>}
            </div>
          </div>
        </div>
      )}
      {hot && (
        <div className="res-note warn" role="alert" data-testid="hot-note">
          <Icon name="alert" size={15} />
          <div><b>{t(hot.hot === "gpu" ? "heat.gpu" : "heat.cpu", { c: (hot.hot === "gpu" ? hot.gpu_c : hot.cpu_c) ?? 0, limit: hot.hot === "gpu" ? hot.gpu_limit : hot.cpu_limit })}</b> {t("heat.slowed")}</div>
        </div>
      )}
      {noTools && <div className="res-note warn" role="alert"><Icon name="wrench" size={15} /><div>{t("res.noTools")}</div></div>}
    </div>
  );
}
