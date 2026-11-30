import { describe, expect, it } from "vitest";
import { applyEvent, changesFromItems, groupByDay, itemsFromMessages } from "./stream";
import type { Item, ToolCard } from "./types";

const card = (over: Partial<ToolCard> = {}): ToolCard => ({ id: "c1", name: "read_file", args: { path: "a" }, status: "running", ...over });

describe("applyEvent: retries", () => {
  it("shows a retry as a status line and closes the live text before it", () => {
    let items: Item[] = [];
    items = applyEvent(items, { type: "token", text: "Let me" });
    items = applyEvent(items, { type: "retry", attempt: 1, max: 3, reason: "empty reply" });
    expect(items[0]).toMatchObject({ kind: "ai", live: false });
    expect(items[1]).toMatchObject({ kind: "notice", text: "retry:1/3:empty reply" });
    items = applyEvent(items, { type: "token", text: "Done." });
    expect(items[2]).toMatchObject({ kind: "ai", text: "Done.", live: true });
  });
});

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

import { attachmentBlocks, attachmentTokens, splitAttachments, withAttachments } from "./attachments";
import { chatToMarkdown, safeFileName } from "./exportChat";

describe("thinking", () => {
  it("streams reasoning into its own item, closes it at the first answer token, and stores it", () => {
    let items: Item[] = [];
    items = applyEvent(items, { type: "think", text: "hmm " });
    items = applyEvent(items, { type: "think", text: "ok" });
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ kind: "think", text: "hmm ok", live: true });
    items = applyEvent(items, { type: "token", text: "Answer" });
    expect(items.map((i) => i.kind)).toEqual(["think", "ai"]);
    expect(items[0]).toMatchObject({ live: false });
    expect(items[1]).toMatchObject({ text: "Answer", live: true });
    const stored = itemsFromMessages([{ id: 1, chat_id: 1, role: "think", content: "hmm ok", origin: "local", created_at: 1 }]);
    expect(stored[0]).toMatchObject({ kind: "think", text: "hmm ok" });
  });
});

describe("attachments", () => {
  const f = (name: string, text: string, truncated = false) => ({ name, text, truncated, chars: text.length });
  it("round-trips documents through the message text", () => {
    const msg = withAttachments("Summarize these", [f("notes.md", "# Hi\nline"), f("data.csv", "a,b\n1,2")]);
    const { text, files } = splitAttachments(msg);
    expect(text).toBe("Summarize these");
    expect(files.map((x) => x.name)).toEqual(["notes.md", "data.csv"]);
    expect(msg).toContain("# Hi\nline");
  });
  it("works with no text, odd names and truncated files", () => {
    const msg = withAttachments("", [f("we]ird\nname.txt", "x", true)]);
    const { text, files } = splitAttachments(msg);
    expect(text).toBe("");
    expect(files).toHaveLength(1);
    expect(msg).toContain("[file cut here]");
    expect(splitAttachments("plain message")).toEqual({ text: "plain message", files: [] });
  });
  it("keeps the document blocks when a message is edited", () => {
    const msg = withAttachments("old question", [f("a.md", "BODY")]);
    const edited = ["new question", attachmentBlocks(msg)].join("\n\n");
    expect(splitAttachments(edited)).toEqual({ text: "new question", files: [{ name: "a.md", chars: 4 }] });
    expect(attachmentBlocks("no documents here")).toBe("");
  });
  it("estimates tokens", () => {
    expect(attachmentTokens([f("a", "x".repeat(400))])).toBe(100);
  });
});

describe("export", () => {
  it("writes a readable markdown transcript without dumping attachment contents", () => {
    const md = chatToMarkdown("Rust help", [
      { kind: "user", key: "1", text: withAttachments("Look at this", [{ name: "a.rs", text: "SECRET BODY", truncated: false, chars: 11 }]) },
      { kind: "ai", key: "2", text: "Sure, here is **help**." },
      { kind: "sources", key: "3", items: [{ title: "Rust", url: "https://rust-lang.org" }] },
    ]);
    expect(md).toContain("# Rust help");
    expect(md).toContain("**You:** Look at this");
    expect(md).toContain("> Attached: a.rs");
    expect(md).not.toContain("SECRET BODY");
    expect(md).toContain("[Rust](https://rust-lang.org)");
  });
  it("makes safe file names", () => {
    expect(safeFileName('a/b:c*"d"')).toBe("a b c d .md".replace(" .md", ".md"));
    expect(safeFileName("   ")).toBe("chat.md");
  });
});
