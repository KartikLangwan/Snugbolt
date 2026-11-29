// Scripted replies for Phase 1 so the UI can be reviewed before the local engine exists (Phase 2).
// This is NOT a model. The UI says so in a banner.

export interface DemoStep { kind: "search"; results: number }
export interface DemoReply { steps: DemoStep[]; text: string; sources: number }

const NEEDS_SEARCH = /\b(latest|today|price|version|news|current|weather|score)\b/i;

export function demoReply(prompt: string, searchOn: boolean): DemoReply {
  if (searchOn && NEEDS_SEARCH.test(prompt)) {
    return {
      steps: [{ kind: "search", results: 3 }],
      text: "This is where the answer streams in, built only from the text the search returned. If the sources don't say, Snugbolt will tell you it doesn't know.",
      sources: 2,
    };
  }
  return {
    steps: [],
    text: "Hello! This is a scripted demo reply. Once a local model is loaded, answers will stream from your own PC and nothing will leave it.",
    sources: 0,
  };
}

export async function* streamText(text: string, signal: AbortSignal): AsyncGenerator<string> {
  const words = text.split(" ");
  for (let i = 0; i < words.length; i++) {
    if (signal.aborted) return;
    await new Promise((r) => setTimeout(r, 28));
    yield (i ? " " : "") + words[i];
  }
}
