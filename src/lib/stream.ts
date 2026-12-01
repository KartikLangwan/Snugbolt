// Pure helpers that turn stored messages and live stream events into what the chat screen renders.
import type { Message } from "./backend";
import type { Item, StreamEvent, ToolCard, Source } from "./types";

let counter = 0;
export const nextKey = (p: string) => `${p}${++counter}`;

export function itemsFromMessages(msgs: Message[]): Item[] {
  const out: Item[] = [];
  for (const m of msgs) {
    if (m.role === "user") out.push({ kind: "user", key: `m${m.id}`, text: m.content, id: m.id });
    else if (m.role === "assistant") out.push({ kind: "ai", key: `m${m.id}`, text: m.content, origin: m.origin });
    else if (m.role === "think") out.push({ kind: "think", key: `m${m.id}`, text: m.content });
    else if (m.role === "tool") {
      try {
        const card = JSON.parse(m.content) as ToolCard;
        // A card left "running" or "pending" in storage means the app closed mid-task.
        if (card.status === "running" || card.status === "pending_approval") card.status = "error", card.output = card.output ?? "Interrupted.";
        out.push({ kind: "tool", key: `m${m.id}`, card });
      } catch { /* ignore a corrupt row */ }
    } else if (m.role === "summary") {
      try { out.push({ kind: "summary", key: `m${m.id}`, text: String(JSON.parse(m.content).text ?? "") }); } catch { /* ignore a corrupt row */ }
    } else if (m.role === "sources") {
      try { out.push({ kind: "sources", key: `m${m.id}`, items: JSON.parse(m.content) as Source[] }); } catch { /* ignore */ }
    }
  }
  return out;
}

/** `origin` marks new answer text as "local" or "cloud:Name" (shown as a badge). */
export function applyEvent(items: Item[], ev: StreamEvent, origin = "local"): Item[] {
  const last = items[items.length - 1];
  switch (ev.type) {
    case "saved": {
      // The newest user message now has a stored id, which is what "edit" needs.
      const i = items.map((x) => x.kind === "user").lastIndexOf(true);
      return i < 0 ? items : items.map((x, j) => (j === i && x.kind === "user" ? { ...x, id: ev.id, key: `m${ev.id}` } : x));
    }
    case "think":
      if (last && last.kind === "think" && last.live) return [...items.slice(0, -1), { ...last, text: last.text + ev.text }];
      return [...items, { kind: "think", key: nextKey("k"), text: ev.text, live: true }];
    case "token": {
      // The first answer token means the thinking phase is over.
      let base = items;
      const l0 = base[base.length - 1];
      if (l0 && l0.kind === "think" && l0.live) base = [...base.slice(0, -1), { ...l0, live: false }];
      const l = base[base.length - 1];
      if (l && l.kind === "ai" && l.live) return [...base.slice(0, -1), { ...l, text: l.text + ev.text }];
      return [...base, { kind: "ai", key: nextKey("a"), text: ev.text, live: true, origin }];
    }
    case "break":
      return last && (last.kind === "ai" || last.kind === "think") && last.live ? [...items.slice(0, -1), { ...last, live: false }] : items;
    case "tool": {
      const i = items.findIndex((x) => x.kind === "tool" && x.card.id === ev.card.id);
      if (i >= 0) return items.map((x, j) => (j === i ? { kind: "tool", key: x.key, card: ev.card } : x));
      return [...items, { kind: "tool", key: nextKey("t"), card: ev.card }];
    }
    case "sources":
      return [...items, { kind: "sources", key: nextKey("s"), items: ev.items }];
    case "done": {
      const idx = items.map((x) => x.kind === "ai").lastIndexOf(true);
      return items.map((x, j) => (j === idx && x.kind === "ai" ? { ...x, live: false, stats: { tps: ev.tps, tokens: ev.tokens, truncated: !!ev.truncated, context: ev.context || undefined } } : x.kind === "ai" || x.kind === "think" ? { ...x, live: false } : x));
    }
    case "notice": {
      const c = /^compacted:(\d+)\n([\s\S]*)$/.exec(ev.text);
      if (c) return [...items, { kind: "summary", key: nextKey("s"), text: c[2], count: Number(c[1]) }];
      return [...items, { kind: "notice", key: nextKey("n"), text: ev.text }];
    }
    case "retry":
      return [...items.map((x) => (x.kind === "ai" || x.kind === "think" ? { ...x, live: false } : x)), { kind: "notice", key: nextKey("n"), text: `retry:${ev.attempt}/${ev.max}:${ev.reason}` }];
    case "error":
      return [...items.map((x) => (x.kind === "ai" || x.kind === "think" ? { ...x, live: false } : x)), { kind: "error", key: nextKey("e"), text: ev.message }];
  }
}

export interface FileChange { path: string; added: number; removed: number }

/** Files changed by finished edit/write calls, newest state per path. */
export function changesFromItems(items: Item[]): FileChange[] {
  const map = new Map<string, FileChange>();
  for (const it of items) {
    if (it.kind !== "tool" || it.card.status !== "done" || !(it.card.name === "edit_file" || it.card.name === "write_file")) continue;
    const path = it.card.args.path ?? "";
    const d = it.card.diff ?? [];
    const prev = map.get(path) ?? { path, added: 0, removed: 0 };
    map.set(path, { path, added: prev.added + d.filter((l) => l.kind === "add").length, removed: prev.removed + d.filter((l) => l.kind === "del").length });
  }
  return [...map.values()];
}

export function groupByDay<T extends { updated_at: number }>(rows: T[], now = Date.now()): { key: "today" | "yesterday" | "earlier"; rows: T[] }[] {
  const startToday = new Date(now).setHours(0, 0, 0, 0);
  const day = 86_400_000;
  const g = { today: [] as T[], yesterday: [] as T[], earlier: [] as T[] };
  for (const r of rows) {
    const t = r.updated_at * 1000;
    (t >= startToday ? g.today : t >= startToday - day ? g.yesterday : g.earlier).push(r);
  }
  return (["today", "yesterday", "earlier"] as const).filter((k) => g[k].length).map((k) => ({ key: k, rows: g[k] }));
}
