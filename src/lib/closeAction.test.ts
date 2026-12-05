import { describe, expect, it } from "vitest";
import { closeActionOf } from "./settings";

describe("close button", () => {
  it("quits by default, keeps the old tray switch for people who never chose, and honours a choice", () => {
    expect(closeActionOf({ closeAction: "", closeToTray: false })).toBe("quit");
    expect(closeActionOf({ closeAction: "", closeToTray: true })).toBe("tray");
    expect(closeActionOf({ closeAction: "minimize", closeToTray: true })).toBe("minimize");
    expect(closeActionOf({ closeAction: "quit", closeToTray: true })).toBe("quit");
    expect(closeActionOf({ closeAction: "nonsense", closeToTray: false })).toBe("quit");
  });
});
