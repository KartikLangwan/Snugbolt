import type { Item } from "./types";

export type TodoState = "todo" | "doing" | "done";
export interface TodoItem { state: TodoState; text: string }
export const MAX_TODOS = 12;

/** Same rules as the Rust side: `[ ]`, `[~]`, `[x]` first, an optional leading dash, long lines cut. */
export function parseTodo(text: string): TodoItem[] {
  const out: TodoItem[] = [];
  for (const raw of text.split("\n")) {
    const l = raw.trim().replace(/^[-*]\s*/, "").trim();
    if (!l) continue;
    let state: TodoState = "todo";
    let rest = l;
    if (/^\[[xX]\]/.test(l)) { state = "done"; rest = l.slice(3); }
    else if (l.startsWith("[~]")) { state = "doing"; rest = l.slice(3); }
    else if (l.startsWith("[ ]")) rest = l.slice(3);
    rest = rest.trim().slice(0, 120);
    if (rest) out.push({ state, text: rest });
    if (out.length >= MAX_TODOS) break;
  }
  return out;
}

/** The newest successful task list in the conversation (the model rewrites the whole list each time). */
export function latestTodo(items: Item[]): TodoItem[] {
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i];
    if (it.kind === "tool" && it.card.name === "todo" && it.card.status === "done") {
      const list = parseTodo(it.card.args.items ?? "");
      if (list.length) return list;
    }
  }
  return [];
}
