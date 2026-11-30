// Is there enough memory for the model and its context window? Rough numbers, shown with "about".

export const CTX_OPTIONS = [4096, 8192, 16384, 32768, 65536, 131072] as const;
const GB = 1024 ** 3;

/** Memory the context window (KV cache) needs: about 50 KB per token for every GB of model file. An estimate, not a measurement. */
export const kvBytes = (modelBytes: number, ctx: number): number => Math.round(ctx * 50_000 * (modelBytes / GB));

export const fmtGb = (bytes: number): string => `${(bytes / GB).toFixed(bytes >= 10 * GB ? 0 : 1)} GB`;

export interface Assessment {
  level: "ok" | "low";
  /** Why memory is short: the context window, or the model itself. */
  cause: "context" | "model" | "none";
  /** A smaller context that would fit, when lowering it helps. */
  fixCtx?: number;
  freeMb: number;
  kvGb: number;
}

/** `freeMb` is what is free now (the model is already loaded). Low when under 1.5 GB (or 8% of the memory) is left. */
export function assess(freeMb: number, totalMb: number, modelBytes: number, ctx: number): Assessment {
  const kv = kvBytes(modelBytes, ctx);
  const low = freeMb < Math.max(1536, totalMb * 0.08);
  if (!low) return { level: "ok", cause: "none", freeMb, kvGb: kv / GB };
  const kvMb = kv / 1024 ** 2;
  const cause = kvMb >= modelBytes / 1024 ** 2 * 0.25 && ctx > 4096 ? "context" : "model";
  let fixCtx: number | undefined;
  if (cause === "context") for (const c of [...CTX_OPTIONS].reverse()) if (c < ctx && freeMb + (kv - kvBytes(modelBytes, c)) / 1024 ** 2 >= 1536) { fixCtx = c; break; }
  return { level: "low", cause, fixCtx, freeMb, kvGb: kv / GB };
}
