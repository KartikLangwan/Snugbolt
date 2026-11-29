// Personas (saved roles) and memory notes are folded into the instructions sent with every message.

export interface Persona { id: string; name: string; prompt: string }

export const DEFAULT_PERSONAS: Persona[] = [
  { id: "translator", name: "Translator", prompt: "Translate whatever I write into the language I ask for. Reply with the translation only." },
  { id: "reviewer", name: "Code reviewer", prompt: "Review code for bugs, clarity and safety. Be specific and concise." },
  { id: "simple", name: "Explain simply", prompt: "Explain things in simple words with one short example." },
];

export function parsePersonas(json: string): Persona[] {
  if (!json) return DEFAULT_PERSONAS;
  try {
    const v = JSON.parse(json);
    if (!Array.isArray(v)) return DEFAULT_PERSONAS;
    return v.filter((p) => p && typeof p.id === "string" && typeof p.name === "string" && typeof p.prompt === "string").slice(0, 30);
  } catch { return DEFAULT_PERSONAS; }
}

export function parseMemory(json: string): string[] {
  try {
    const v = JSON.parse(json || "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string" && x.trim()).map((x) => x.trim().slice(0, 200)).slice(0, 40) : [];
  } catch { return []; }
}

export interface InstructionSources {
  customInstructions: string;
  personas: string;
  activePersona: string;
  memoryOn: boolean;
  memory: string;
}

export const MAX_INSTRUCTION_CHARS = 2400;

export function buildInstructions(s: InstructionSources): string {
  const parts: string[] = [];
  if (s.customInstructions.trim()) parts.push(s.customInstructions.trim().slice(0, 1000));
  const persona = parsePersonas(s.personas).find((p) => p.id === s.activePersona);
  if (persona && persona.prompt.trim()) parts.push(`Role (${persona.name}): ${persona.prompt.trim().slice(0, 1000)}`);
  const notes = s.memoryOn ? parseMemory(s.memory) : [];
  if (notes.length) parts.push("What to remember about the user:\n" + notes.map((n) => `- ${n}`).join("\n"));
  return parts.join("\n\n").slice(0, MAX_INSTRUCTION_CHARS);
}
