// Browser end-to-end test: engine install + model management (mock backend started as a fresh install).
// Run: npm run build && npx vite preview --port 4173 &  node e2e/engine.mjs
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
await p.click("text=Skip for now"); await p.waitForSelector(".setup");

// 1. "Install engine" installs; it does not open a catalog. Progress is visible and survives switching screens.
await p.click(".setup .btn-primary");
await p.waitForSelector(".setup .install-inline .spin");
ok((await p.locator(".welcome, .page-screen").count()) === 0, "Install engine does not open the model catalog or the welcome screen");
ok(/Checking|Downloading|Installing/.test(await p.locator(".setup .install-inline").innerText()), "the install shows what it is doing");
await p.waitForSelector("[data-testid=progress-details]", { timeout: 5000 });
ok(/%/.test(await p.locator("[data-testid=progress-details]").innerText()), "the install shows a percentage with sizes, speed and time left");
await p.keyboard.press("Control+4");
await p.waitForSelector(".settings-overlay");
await p.click(".nav-item:has-text('AI & Models')");
await p.waitForSelector("[data-testid=engine-card]");
ok(/Checking|Downloading|Installing|Unpacking/.test(await p.locator("[data-testid=engine-card]").innerText()) || (await p.locator("[data-testid=engine-card]").innerText()).includes("Installed"), "the same install is visible in Settings > AI & Models");
await p.waitForFunction(() => document.querySelector("[data-testid=engine-card]")?.innerText.includes("Installed"), null, { timeout: 15000 });
ok(true, "the engine shows as installed in Settings when the install finishes");
await p.keyboard.press("Escape");
await p.waitForSelector(".setup");
ok((await p.locator(".setup").innerText()).includes("Browse models") && (await p.locator(".setup .step.done").count()) === 1, "the chat page knows the engine is installed without a restart");

// 2. Models page in Settings: shows downloaded and imported models, with delete.
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay");
await p.click(".nav-item:has-text('AI & Models')");
ok((await p.locator("[data-testid=model-card]").count()) === 0, "no models yet");
ok((await p.locator("[data-testid=open-models-folder]").count()) === 1, "the model list has an Open models folder button");
await p.evaluate(() => { window.__pickGguf = "/home/me/my-own-model.gguf"; });
await p.click("[data-testid=model-list] .btn.sm:has-text('Import')");
await p.waitForSelector("[data-testid=confirm-cancel]"); // "Does it come with an image file?": this one is a text-only model
await p.click("[data-testid=confirm-cancel]");
await p.waitForSelector("[data-testid=model-card]");
ok((await p.locator("[data-testid=model-card]").innerText()).includes("imported"), "an imported model appears right away in Settings");
await p.click(".rec-card .btn-primary, .rec-card .btn");
await p.waitForSelector("[data-testid=downloads-now]", { timeout: 5000 }).catch(() => {});
await p.waitForFunction(() => document.querySelectorAll("[data-testid=model-card]").length === 2, null, { timeout: 15000 });
ok(true, "a downloaded model appears in the same list when its download finishes");
await p.waitForSelector(".rec-card:has(.pill.ok:has-text('Installed')) .btn-primary:has-text('Use this model')", { timeout: 15000 }).catch(() => {});
ok((await p.locator(".rec-card:has(.pill.ok:has-text('Installed')) .btn-primary:has-text('Use this model')").count()) >= 1, "a recommended model that is on the PC says Installed / Use, not Download");
await p.click("[data-testid=model-card]:has-text('my-own-model') [data-testid=model-delete]");
await p.waitForSelector("[data-testid=confirm]");
await p.click("[data-testid=confirm-cancel]");
await p.waitForTimeout(300);
ok((await p.locator("[data-testid=model-card]").count()) === 2 && (await p.locator("[data-testid=confirm]").count()) === 0, "Cancel in the delete question keeps the model");
await p.click("[data-testid=model-card]:has-text('my-own-model') [data-testid=model-delete]");
await p.keyboard.press("Escape");
await p.waitForTimeout(300);
ok((await p.locator("[data-testid=model-card]").count()) === 2, "Esc also keeps the model");
await p.click("[data-testid=model-card]:has-text('my-own-model') [data-testid=model-delete]");
await p.click("[data-testid=confirm-ok]");
await p.waitForFunction(() => document.querySelectorAll("[data-testid=model-card]").length === 1, null, { timeout: 5000 });
ok(true, "removing a model takes it out of the list");
await p.keyboard.press("Escape");
await p.click(".model-chip"); 
ok((await p.locator(".menu-item[role=option]").count()) === 1, "the model menu in the chat matches the list");
await p.keyboard.press("Escape");

// 3. Uninstall the engine: everything says "not installed" again.
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay");
await p.click(".nav-item:has-text('AI & Models')");
await p.click("[data-testid=engine-card] .btn:has-text('Uninstall engine')");
await p.click("[data-testid=confirm-ok]");
await p.waitForFunction(() => document.querySelector("[data-testid=engine-card]")?.innerText.includes("Not installed"), null, { timeout: 5000 });
ok(true, "uninstalling the engine is shown at once");

ok(errors.length === 0, "no console errors" + (errors.length ? ": " + errors[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
