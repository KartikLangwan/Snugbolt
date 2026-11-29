import { describe, expect, it } from "vitest";
import { latestTodo, parseTodo } from "./todo";
import type { Item } from "./types";

const card = (items: string, status = "done"): Item => ({ kind: "tool", key: "k" + Math.random(), card: { id: "i", name: "todo", args: { items }, status: status as never } });

describe("todo lists", () => {
  it("parses like the Rust side", () => {
    const t = parseTodo("- [x] read\n[~] edit\n[ ] test\nnotes\n\n[ ]");
    expect(t.map((x) => x.state)).toEqual(["done", "doing", "todo", "todo"]);
    expect(t[3].text).toBe("notes");
    expect(parseTodo("[ ] x\n".repeat(30))).toHaveLength(12);
  });
  it("uses the newest finished list", () => {
    const items = [card("[ ] a"), card("[x] a\n[~] b"), card("[ ] broken", "error")];
    expect(latestTodo(items).map((x) => x.text)).toEqual(["a", "b"]);
    expect(latestTodo([])).toEqual([]);
  });
});
