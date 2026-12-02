// Browser end-to-end test of the first-run welcome flow (mock backend started as a fresh install).
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 840 } });
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });

await p.goto(URL + "/?fresh=1"); await p.waitForSelector(".welcome");
ok((await p.locator(".welcome").innerText()).includes("Welcome to Snugbolt"), "a fresh install opens the welcome screen");
await p.waitForSelector(".rec-card");
ok((await p.locator(".rec-card.best").innerText()).includes("Snugbolt Mid") && (await p.locator(".rec-card.best").innerText()).includes("Recommended"), "the best model for this PC is highlighted");
ok((await p.locator(".pc-chip").innerText()).includes("RAM"), "it shows the PC it detected");
await p.click(".rec-card.best .btn-primary");
await p.waitForSelector(".stage.now");
ok((await p.locator(".stage-list").innerText()).includes("Installing the engine"), "setup shows the engine step on a fresh install");
await p.waitForSelector(".modeswitch", { timeout: 20000 });
await p.waitForSelector(".model-chip .dot.on", { timeout: 10000 });
ok(true, "after setup the app opens with the model loaded");
await p.fill("textarea", "hello"); await p.keyboard.press("Enter"); await p.waitForSelector(".msg-actions", { timeout: 15000 });
ok(true, "chatting works right after setup");

// reopening: setup is remembered
await p.reload(); await p.waitForSelector(".modeswitch");
ok((await p.locator(".welcome").count()) === 0, "the welcome screen is not shown again once it was finished");

// skip path
const p2 = await b.newPage({ viewport: { width: 1360, height: 840 } });
await p2.goto(URL + "/?fresh=1"); await p2.waitForSelector(".welcome"); await p2.click("text=Skip for now"); await p2.waitForSelector(".modeswitch");
ok(await p2.locator(".setup").count() === 1, "skipping leaves a clear 'Set up' card in the chat");
ok((await p2.locator(".setup .btn-primary").innerText()).includes("Install engine"), "the setup card's button installs the engine (it does not open a model catalog)");

const p3 = await b.newPage({ viewport: { width: 1000, height: 700 } });
await p3.goto(URL + "/?crash=1"); await p3.waitForSelector(".crash");
ok((await p3.locator(".crash").innerText()).includes("Something went wrong"), "a render error shows the crash screen, not a blank window");
ok((await p3.locator(".crash button").count()) === 2, "the crash screen offers copy details and reload");

ok(errors.length === 0, "no console errors" + (errors.length ? ": " + errors[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
