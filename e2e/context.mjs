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
ok((await p.locator("[data-testid=ctx-meter]").innerText()).includes("20k"), "it shows the window chosen for this PC (20k on 16 GB with a 6 GB card)");
await p.click("[data-testid=ctx-meter]");
const menu = await p.locator("[data-testid=ctx-menu]").innerText();
ok(menu.includes("32k") && menu.includes("128k") && menu.includes("GB"), "the slider shows its sizes and the memory the chosen one needs");
ok((await p.locator("[data-testid=ctx-menu] input[type=range]").count()) === 1, "the context size is a slider");
await p.locator("[data-testid=ctx-menu] input[type=range]").fill("5");
ok((await p.locator("[data-testid=ctx-menu] .cs-value").innerText()) === "32k", "moving the slider shows the chosen size");
await p.click("[data-testid=ctx-apply]");
await p.waitForFunction(() => document.querySelector("[data-testid=ctx-meter]")?.textContent?.includes("32k"), null, { timeout: 10000 });
await p.waitForSelector(".model-chip .dot.on");
ok(true, "choosing 32k restarts the model with the bigger window");
// heat: the guard names the part and says the model was slowed down on purpose
ok((await p.locator("[data-testid=temp-chip]").count()) === 1, "the meter shows the temperature");
await p.evaluate(() => { window.__gpuTemp = 86; });
await p.waitForSelector("[data-testid=hot-note]", { timeout: 15000 });
const heat = await p.locator("[data-testid=hot-note]").innerText();
ok(heat.includes("86") && heat.includes("graphics card") && heat.includes("slowed down"), "above the limit a note says which part is hot and that the model was slowed down");
await p.evaluate(() => { window.__gpuTemp = 62; });
await p.waitForFunction(() => !document.querySelector("[data-testid=hot-note]"), null, { timeout: 15000 });
ok(true, "the note goes away when it has cooled");
// the same number shows in Settings
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay"); await p.click(".nav-item:has-text('AI & Models')");
ok((await p.locator(".setting:has-text('Context length') .cs-value").innerText()) === "32k", "a size chosen in the chat is the one Settings shows");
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
ok((await p.locator(".setting:has-text('Context length') input[type=range]").count()) === 1, "Settings has the same context slider");
ok((await p.locator(".setting:has-text('Context length')").innerText()).includes("extra memory"), "with the memory it costs");
ok((await p.locator("[data-testid=model-list] .cap.vision").count()) >= 1, "the model list shows capability icons");
ok(errors.length === 0, "no console errors" + (errors.length ? ": " + errors[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
