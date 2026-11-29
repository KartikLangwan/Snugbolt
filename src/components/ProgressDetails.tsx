import { details } from "../lib/progress";
import { useT } from "../lib/useT";

/** "45.3% · 90 MB / 198 MB · 12.4 MB/s · 9 s left" under a progress bar. */
export function ProgressDetails({ done, total, rate }: { done: number; total: number; rate?: number }) {
  const t = useT();
  return <div className="muted progress-details mono" data-testid="progress-details">{details(done, total, rate ?? 0, (x) => t("progress.left", { t: x }))}</div>;
}
