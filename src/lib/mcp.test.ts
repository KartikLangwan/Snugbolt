import { describe, expect, it } from "vitest";
import { joinArgs, splitArgs } from "./mcp";

describe("splitArgs", () => {
  it("splits on spaces and keeps quoted parts together", () => {
    expect(splitArgs('-y @scope/server "C:\\My Files" --flag')).toEqual(["-y", "@scope/server", "C:\\My Files", "--flag"]);
    expect(splitArgs("  a   b ")).toEqual(["a", "b"]);
    expect(splitArgs("")).toEqual([]);
    expect(splitArgs("--name ''")).toEqual(["--name", ""]);
  });
  it("round-trips through joinArgs", () => {
    const a = ["-y", "pkg", "/home/me/My Docs", "x"];
    expect(splitArgs(joinArgs(a))).toEqual(a);
  });
});
