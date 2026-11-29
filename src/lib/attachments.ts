// Documents attached to a message travel inside the message text, in a simple fenced block, so they are
// stored with the chat and the model sees the full text. The UI strips them out and shows file chips.

export interface Attachment { name: string; text: string; truncated: boolean; chars: number }

export const MAX_TOTAL_CHARS = 60_000;
export const MAX_FILES = 5;

const BLOCK = /\n*\[\[file: ([^\]\n]+)\]\]\n([\s\S]*?)\n\[\[\/file\]\]/g;

export function withAttachments(text: string, files: Attachment[]): string {
  const blocks = files.map((f) => `[[file: ${f.name.replace(/[\]\n]/g, "_")}]]\n${f.text}${f.truncated ? "\n[file cut here]" : ""}\n[[/file]]`);
  return [text.trim(), ...blocks].filter(Boolean).join("\n\n");
}

export function splitAttachments(content: string): { text: string; files: { name: string; chars: number }[] } {
  const files: { name: string; chars: number }[] = [];
  const text = content.replace(BLOCK, (_m, name: string, body: string) => {
    files.push({ name, chars: body.length });
    return "";
  }).trim();
  return { text, files };
}

export const estimateTokens = (s: string) => Math.ceil(s.length / 4);

/** Rough size check against the model's context window (about 4 characters per token). */
export function attachmentTokens(files: Attachment[]): number {
  return Math.ceil(files.reduce((n, f) => n + f.text.length, 0) / 4);
}

export function totalChars(files: Attachment[]): number {
  return files.reduce((n, f) => n + f.text.length, 0);
}

/** The raw attachment blocks of a message (so an edited message keeps its documents). */
export function attachmentBlocks(content: string): string {
  return (content.match(BLOCK) ?? []).map((b) => b.trim()).join("\n\n");
}
