// Browser end-to-end test: context window menu, low-memory notice, capability icons in the model list.
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 900 } });
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
await p.goto(URL); await p.waitForSelector(".empty-hero");
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3 4B')"); await p.waitForSelector(".model-chip .dot.on");
ok((await p.locator("[data-testid=ctx-meter]").count()) === 1, "the context meter is there as soon as a model runs");
ok((await p.locator("[data-testid=ctx-meter]").innerText()).includes("8k"), "it shows the current window (8k)");
await p.click("[data-testid=ctx-meter]");
const menu = await p.locator("[data-testid=ctx-menu]").innerText();
ok(menu.includes("32k") && menu.includes("128k") && menu.includes("GB"), "the menu offers bigger sizes with the memory each needs");
await p.click("[data-testid=ctx-menu] .menu-item:has-text('32k')");
await p.waitForFunction(() => document.querySelector("[data-testid=ctx-meter]")?.textContent?.includes("32k"), null, { timeout: 10000 });
await p.waitForSelector(".model-chip .dot.on");
ok(true, "choosing 32k restarts the model with the bigger window");
// the same number shows in Settings
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay"); await p.click(".nav-item:has-text('AI & Models')");
ok((await p.locator(".setting:has-text('Context length') select").inputValue()) === "32768", "a size chosen in the chat is the one Settings shows");
await p.keyboard.press("Escape"); await p.waitForSelector(".empty-hero, .thread, .chat-layout");
// low memory: cause is the context window, one click lowers it
await p.evaluate(() => { window.__freeMb = 700; });
await p.click("text=New chat");
await p.waitForSelector("[data-testid=res-notes]", { timeout: 20000 });
const note = await p.locator("[data-testid=res-notes]").innerText();
ok(note.includes("Low memory") && note.includes("context window"), "low memory is reported with its cause");
await p.click("[data-testid=res-notes] button:has-text('Lower context')");
await p.waitForFunction(() => !document.querySelector("[data-testid=ctx-meter]")?.textContent?.includes("32k"), null, { timeout: 10000 });
ok(true, "one click lowers the context window");
// Settings: context select with the memory estimate
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay"); await p.click(".nav-item:has-text('AI & Models')");
ok((await p.locator(".setting:has-text('Context length') select").count()) === 1, "Settings has a context size select");
ok((await p.locator(".setting:has-text('Context length')").innerText()).includes("extra memory"), "with the memory it costs");
ok((await p.locator("[data-testid=model-list] .cap.vision").count()) >= 1, "the model list shows capability icons");
ok(errors.length === 0, "no console errors" + (errors.length ? ": " + errors[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
