import { describe, expect, it } from "vitest";
import { Rate, details, fmtDuration, fmtSize, percent } from "./progress";

describe("progress numbers", () => {
  it("measures speed over the recent seconds and resets for a new file", () => {
    const r = new Rate();
    r.push(0, 0); r.push(10_000_000, 1000); r.push(20_000_000, 2000);
    expect(Math.round(r.bytesPerSec / 1e6)).toBe(10);
    r.push(0, 3000); // a new file
    expect(r.bytesPerSec).toBe(0);
  });
  it("formats size, time and percent", () => {
    expect(fmtSize(1536 * 1024 * 1024)).toBe("1.50 GB");
    expect(fmtSize(5 * 1024 * 1024)).toBe("5.0 MB");
    expect(fmtDuration(45)).toBe("45 s");
    expect(fmtDuration(200)).toBe("3 min 20 s");
    expect(fmtDuration(3900)).toBe("1 h 5 min");
    expect(percent(50, 200)).toBe(25);
    expect(percent(5, 0)).toBeNull();
  });
  it("builds the details line, leaving out what is unknown", () => {
    const left = (t: string) => `${t} left`;
    expect(details(50 * 1024 ** 2, 200 * 1024 ** 2, 10 * 1024 ** 2, left)).toBe("25.0% · 50.0 MB / 200 MB · 10.0 MB/s · 15 s left");
    expect(details(5 * 1024 ** 2, 0, 0, left)).toBe("5.0 MB");
  });
});
