// Browser end-to-end test: the AI browser panel and its Settings (mock backend).
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 840 } });
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
await p.goto(URL); await p.waitForSelector(".empty-hero");
ok((await p.locator("[data-testid=panel-toggle]").count()) === 0, "with the AI browser off, Chat has no side panel");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay");
await p.click(".nav-item:has-text('AI browser')");
ok((await p.locator("[data-testid=sw-aiBrowser]").getAttribute("aria-checked")) === "false", "the AI browser is off by default");
await p.click("[data-testid=sw-aiBrowser]");
ok((await p.locator("[data-testid=sw-aiBrowser]").getAttribute("aria-checked")) === "true", "it can be turned on");
await p.keyboard.press("Escape"); await p.waitForSelector(".empty-hero");
if ((await p.locator("[data-testid=browser-panel]").count()) === 0) await p.click("[data-testid=panel-toggle]");
await p.waitForSelector("[data-testid=browser-panel]");
ok((await p.locator("[data-testid=browser-panel]").count()) === 1, "Chat now has a Browser panel next to it");
ok((await p.locator(".rp-tabs button").count()) === 1, "in Chat the panel shows only the browser tab");
await p.fill(".bp-addr", "example.com"); await p.keyboard.press("Enter");
await p.waitForSelector("[data-testid=browser-shot]", { timeout: 8000 });
ok(true, "typing an address opens the page and shows it as a picture");
ok((await p.locator(".bp-foot").innerText()).includes("Example Domain"), "the page title is shown under it");
// Tabs: a strip above the address bar, like a real browser.
ok((await p.locator("[data-testid=browser-tab]").count()) === 1, "an open page shows as one tab");
await p.click("[data-testid=browser-newtab]"); await p.waitForTimeout(500);
await p.fill(".bp-addr", "github.com"); await p.keyboard.press("Enter"); await p.waitForTimeout(1500);
ok((await p.locator("[data-testid=browser-tab]").count()) === 2, "+ opens a second tab");
ok((await p.locator(".bp-tab.on").innerText()).includes("github.com"), "the new tab is the active one and shows its page");
await p.click("[data-testid=browser-tab] >> nth=0"); await p.waitForTimeout(1500);
ok((await p.locator(".bp-tab.on").innerText()).includes("example.com"), "clicking a tab switches to it");
await p.hover("[data-testid=browser-tab] >> nth=1"); await p.click("[data-testid=browser-tab] >> nth=1 >> .bp-tab-x"); await p.waitForTimeout(1500);
ok((await p.locator("[data-testid=browser-tab]").count()) === 1, "a tab can be closed");
// The page picture can be used directly: click, scroll, type.
await p.click("[data-testid=browser-shot]", { position: { x: 60, y: 40 } });
await p.mouse.wheel(0, 300); await p.keyboard.type("a");
await p.waitForTimeout(300);
{ const ev = await p.evaluate(() => (window.__browserInput ?? []).map((e) => e.kind)); ok(ev.includes("click") && ev.includes("scroll") && ev.includes("key"), "clicking, scrolling and typing on the page are sent to it: " + ev.join(",")); }
{ const c = await p.evaluate(() => (window.__browserInput ?? []).find((e) => e.kind === "click")); ok(c && c.x > 60 && c.y > 40, "a click lands at the matching page point (the page is laid out wider than the panel)"); }
// The AI at work: a line says what it did, a cursor shows where it clicked.
ok((await p.locator("[data-testid=browser-activity]").innerText()).includes("example.com"), "the panel shows the address the browser is on");
await p.evaluate(() => { window.__browserAction = { kind: "click", label: "See prices", x: 120, y: 60, at: Date.now() }; });
await p.waitForSelector("[data-testid=browser-cursor]", { timeout: 5000 });
ok((await p.locator("[data-testid=browser-activity]").innerText()).includes("AI clicked “See prices”"), "when the AI clicks, the panel says so");
{ const b0 = await p.locator("[data-testid=browser-cursor]").boundingBox(); const im = await p.locator("[data-testid=browser-shot]").boundingBox(); ok(b0 && im && b0.x > im.x && b0.y > im.y && b0.x < im.x + im.width, "and an AI cursor appears on the page where it clicked"); }
await p.evaluate(() => { window.__browserAction = { kind: "open", label: "https://example.com/prices", x: null, y: null, at: Date.now() }; });
await p.waitForFunction(() => document.querySelector("[data-testid=browser-activity]")?.textContent?.includes("AI opened example.com/prices"), null, { timeout: 5000 });
ok(true, "opening a page shows its address in the activity line");
await p.click("[data-testid=browser-close]");
await p.waitForFunction(() => !document.querySelector("[data-testid=browser-shot]"), null, { timeout: 5000 });
ok(true, "Close empties the panel");
// helper model (sub-agent)
await p.click("text=New chat").catch(() => {});
await p.click(".cr-left .icon-btn"); 
ok((await p.locator("[data-testid=menu-helper]").count()) === 0, "without a chosen helper model the menu has no helper switch");
ok((await p.locator("[data-testid=menu-browser]").count()) === 1, "the + menu has the AI browser switch");
await p.keyboard.press("Escape");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay"); await p.click(".nav-item:has-text('AI & Models')");
await p.selectOption("[data-testid=helper-select]", { index: 1 });
await p.keyboard.press("Escape"); await p.waitForSelector(".empty-hero, .chat-layout");
await p.click(".cr-left .icon-btn");
ok((await p.locator("[data-testid=menu-helper]").count()) === 1, "once a helper model is chosen the + menu offers it");
await p.click("[data-testid=menu-helper]");
ok((await p.locator(".toggle-chip:has-text('Helper')").count()) === 1, "switching it on shows a Helper chip");
ok(errors.length === 0, "no console errors" + (errors.length ? ": " + errors[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
