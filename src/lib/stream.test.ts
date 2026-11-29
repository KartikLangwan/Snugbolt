import { describe, expect, it } from "vitest";
import { applyEvent, changesFromItems, groupByDay, itemsFromMessages } from "./stream";
import type { Item, ToolCard } from "./types";

const card = (over: Partial<ToolCard> = {}): ToolCard => ({ id: "c1", name: "read_file", args: { path: "a" }, status: "running", ...over });

describe("applyEvent", () => {
  it("streams tokens into one live assistant item, then closes it on break", () => {
    let items: Item[] = [];
    items = applyEvent(items, { type: "token", text: "Hel" });
    items = applyEvent(items, { type: "token", text: "lo" });
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ kind: "ai", text: "Hello", live: true });
    items = applyEvent(items, { type: "break" });
    expect(items[0]).toMatchObject({ live: false });
    items = applyEvent(items, { type: "token", text: "after" });
    expect(items).toHaveLength(2);
  });

  it("updates a tool card in place by id", () => {
    let items = applyEvent([], { type: "tool", card: card({ status: "pending_approval" }) });
    items = applyEvent(items, { type: "tool", card: card({ status: "done", output: "ok" }) });
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ kind: "tool", card: { status: "done", output: "ok" } });
  });

  it("done records speed and stops the live cursor; error appends a row", () => {
    let items = applyEvent([], { type: "token", text: "x" });
    items = applyEvent(items, { type: "done", tokens: 10, tps: 33.3, ms: 300 });
    expect(items[0]).toMatchObject({ live: false, stats: { tps: 33.3, tokens: 10 } });
    items = applyEvent(items, { type: "error", message: "No model is loaded." });
    expect(items[items.length - 1]).toMatchObject({ kind: "error", text: "No model is loaded." });
  });
});

describe("itemsFromMessages", () => {
  it("rebuilds user, assistant, tool and sources rows; interrupted cards become errors", () => {
    const base = { chat_id: 1, origin: "local", created_at: 1 };
    const items = itemsFromMessages([
      { id: 1, role: "user", content: "hi", ...base },
      { id: 2, role: "tool", content: JSON.stringify(card({ status: "running" })), ...base },
      { id: 3, role: "sources", content: JSON.stringify([{ title: "T", url: "https://x" }]), ...base },
      { id: 4, role: "assistant", content: "yo", ...base },
      { id: 5, role: "tool", content: "{not json", ...base },
    ]);
    expect(items.map((i) => i.kind)).toEqual(["user", "tool", "sources", "ai"]);
    expect(items[1]).toMatchObject({ card: { status: "error" } });
  });
});

describe("changesFromItems", () => {
  it("counts added and removed lines per file, only for finished edits", () => {
    const edit = (status: ToolCard["status"], id: string): Item => ({ kind: "tool", key: id, card: card({ id, name: "edit_file", args: { path: "src/a.rs" }, status, diff: [{ kind: "del", text: "x" }, { kind: "add", text: "y" }, { kind: "add", text: "z" }] }) });
    const ch = changesFromItems([edit("done", "1"), edit("rejected", "2"), edit("done", "3")]);
    expect(ch).toEqual([{ path: "src/a.rs", added: 4, removed: 2 }]);
  });
});

describe("groupByDay", () => {
  it("splits into today, yesterday and earlier", () => {
    const now = new Date(2026, 10, 29, 15).getTime();
    const s = (d: Date) => Math.floor(d.getTime() / 1000);
    const g = groupByDay([{ updated_at: s(new Date(2026, 10, 29, 9)) }, { updated_at: s(new Date(2026, 10, 28, 20)) }, { updated_at: s(new Date(2026, 9, 1)) }], now);
    expect(g.map((x) => x.key)).toEqual(["today", "yesterday", "earlier"]);
  });
});
