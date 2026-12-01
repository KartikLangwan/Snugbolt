import type { Key } from "../i18n";

type T = (key: Key, vars?: Record<string, string | number>) => string;

/** Errors the app's engine side sends in English, matched to their translated text. Unknown errors are shown as they are. */
const RULES: { re: RegExp; key: Key; vars?: (m: RegExpMatchArray) => Record<string, string> }[] = [
  { re: /^Another answer is still being written/, key: "err.busy" },
  { re: /^No model is loaded\./, key: "err.noModel" },
  { re: /^No API key saved for (.+)\. Add it in Settings > Cloud\.$/, key: "err.noKey", vars: (m) => ({ name: m[1] }) },
  { re: /^That cloud provider was removed/, key: "err.providerGone" },
  { re: /^This model cannot see pictures\./, key: "err.noVision" },
  { re: /^This session works in (.+), which is no longer in your projects/, key: "err.projectGone", vars: (m) => ({ project: m[1] }) },
  { re: /^This conversation is too long for the model's context window/, key: "err.tooLong" },
  { re: /^The local engine stopped while answering/, key: "err.engineStopped" },
  { re: /^The model is still loading/, key: "err.stillLoading" },
  { re: /^The model ran out of memory/, key: "err.outOfMemory" },
];

export function localizeError(text: string, t: T): string {
  for (const r of RULES) {
    const m = text.match(r.re);
    if (m) return t(r.key, r.vars?.(m));
  }
  return text;
}
