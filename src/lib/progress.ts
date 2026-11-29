// Download numbers people can trust: percentage, bytes done / total, speed and time left.
// Speed is measured over the last few seconds (not since the start), so the time left follows the real connection.

export class Rate {
  private s: { t: number; done: number }[] = [];
  private ema = 0;
  /** Add a reading. A smaller `done` than before means a new file started: the speed starts over. */
  push(done: number, now = Date.now()): number {
    const last = this.s[this.s.length - 1];
    if (last && done < last.done) { this.s = []; this.ema = 0; }
    this.s.push({ t: now, done });
    while (this.s.length > 2 && now - this.s[0].t > 5000) this.s.shift();
    const first = this.s[0];
    const dt = (now - first.t) / 1000;
    if (dt >= 0.5 && done >= first.done) {
      const inst = (done - first.done) / dt;
      this.ema = this.ema ? this.ema * 0.6 + inst * 0.4 : inst;
    }
    return this.ema;
  }
  get bytesPerSec() { return this.ema; }
  reset() { this.s = []; this.ema = 0; }
}

export function fmtSize(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(2)} GB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(n >= 100 * 1024 ** 2 ? 0 : 1)} MB`;
  return `${Math.max(0, Math.round(n / 1024))} KB`;
}
export const fmtRate = (bps: number) => `${fmtSize(bps)}/s`;

export function fmtDuration(sec: number): string {
  const s = Math.max(1, Math.round(sec));
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min ${s % 60 ? `${s % 60} s` : ""}`.trim();
  return `${Math.floor(s / 3600)} h ${Math.round((s % 3600) / 60)} min`;
}

export const percent = (done: number, total: number): number | null => (total > 1 ? Math.min(100, Math.floor((done / total) * 1000) / 10) : null);

/** "45.3% · 90.1 MB of 198 MB · 12.4 MB/s · 9 s left" (parts that are not known are left out). */
export function details(done: number, total: number, bps: number, left: (t: string) => string): string {
  const p = percent(done, total);
  const parts: string[] = [];
  if (p !== null) parts.push(`${p.toFixed(1)}%`);
  parts.push(total > 1 ? `${fmtSize(done)} / ${fmtSize(total)}` : fmtSize(done));
  if (bps > 0) parts.push(fmtRate(bps));
  if (bps > 0 && total > done && total > 1) parts.push(left(fmtDuration((total - done) / bps)));
  return parts.join(" · ");
}
