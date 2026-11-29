// A short chat title from the first message, without asking the model. (A model-written title would need an
// extra generation, and with one engine slot that also throws away the prompt cache for the next answer.)

const FILLER = /^(hi|hello|hey|please|pls|can you|could you|would you|will you|i want you to|i need you to|i want to|help me|tell me|kindly)\b[\s,!.:]*/i;

export function titleFrom(text: string, fallback: string, max = 48): string {
  let t = text
    .replace(/\[\[image: [^\]]+\]\]/g, " ")
    .replace(/```[\s\S]*?(```|$)/g, " ")
    .replace(/\[\[file: [^\]\n]+\]\][\s\S]*?\[\[\/file\]\]/g, " ")
    .replace(/[`*_#>]+/g, "")
    .replace(/\s+/g, " ")
    .trim();
  for (let i = 0; i < 3; i++) t = t.replace(FILLER, "");
  const first = t.split(/(?<=[.!?])\s|\n/)[0]?.trim() ?? "";
  t = (first.length >= 8 ? first : t).replace(/[.!?,;:\s]+$/, "");
  if (!t) return fallback;
  if (t.length > max) {
    const cut = t.slice(0, max);
    const sp = cut.lastIndexOf(" ");
    t = (sp > max * 0.5 ? cut.slice(0, sp) : cut) + "…";
  }
  return t.charAt(0).toUpperCase() + t.slice(1);
}
