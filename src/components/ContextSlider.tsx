import { CTX_OPTIONS, fmtGb, kvBytes } from "../lib/resources";
import { useT } from "../lib/useT";

const k = (n: number) => `${Math.round(n / 1024)}k`;

/** Context window size as a slider that snaps to the usual sizes. The fill and the number animate; the colour warns when
 *  the extra memory is more than what is free. Used in the chat and in Settings, so both look and behave the same. */
export function ContextSlider({ value, onChange, modelBytes, freeMb, current }: { value: number; onChange: (n: number) => void; modelBytes?: number; freeMb?: number; /** the size the model runs with now (to show how much more memory this needs) */ current?: number }) {
  const t = useT();
  const opts = (CTX_OPTIONS as readonly number[]).includes(value) ? [...CTX_OPTIONS] : [...CTX_OPTIONS, value].sort((a, b) => a - b);
  const idx = Math.max(0, opts.indexOf(value));
  const kv = modelBytes ? kvBytes(modelBytes, value) : 0;
  const more = modelBytes && current && value > current ? kv - kvBytes(modelBytes, current) : 0;
  const tight = !!freeMb && more / 1024 ** 2 > Math.max(0, freeMb - 1024);
  const pct = opts.length > 1 ? (idx / (opts.length - 1)) * 100 : 0;
  return (
    <div className={"ctx-slider" + (tight ? " tight" : "")} data-testid="ctx-slider">
      <div className="cs-top"><span className="cs-value mono" key={value}>{k(value)}</span><span className="cs-tokens muted">{value.toLocaleString()} {t("ctx.tokens")}</span></div>
      <input type="range" min={0} max={opts.length - 1} step={1} value={idx} style={{ ["--p" as string]: `${pct}%` }} aria-label={t("ctx.raise")} aria-valuetext={k(value)}
        onChange={(e) => onChange(opts[Number(e.target.value)])} />
      <div className="cs-ticks" aria-hidden>{opts.map((o) => <span key={o} className={o === value ? "on" : ""}>{k(o)}</span>)}</div>
      {modelBytes ? <div className="cs-mem muted">{t("ctx.needs", { gb: fmtGb(kv) })}{tight ? ` · ${t("ctx.mayNotFit")}` : ""}</div> : null}
    </div>
  );
}
