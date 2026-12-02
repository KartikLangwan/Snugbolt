// Snugbolt's own model tiers. Mirrors crates/snugbolt-core/src/tiers.rs (same file prefixes and names): a file that belongs to a
// tier is shown under the tier's name everywhere, and its real file name stays in the tooltip.
export type TierId = "lite" | "mid" | "high";
const TIERS: { id: TierId; name: string; prefix: string }[] = [
  { id: "lite", name: "Snugbolt Lite", prefix: "ministral-3-3b-instruct" },
  { id: "mid", name: "Snugbolt Mid", prefix: "qwen3.5-9b-" },
  { id: "high", name: "Snugbolt High", prefix: "gpt-oss-20b" },
];

/** The tier a saved model file belongs to (uncensored builds start with "huihui" and never match). */
export function tierOfFile(file: string): { id: TierId; name: string } | null {
  const l = file.trim().toLowerCase();
  const t = TIERS.find((x) => l.startsWith(x.prefix));
  return t ? { id: t.id, name: t.name } : null;
}
