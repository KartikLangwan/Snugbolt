// Browser end-to-end test: answer styles and model settings. The chat menu offers Fast / Balanced / Deep and the thinking or effort
// rows only for a model that has them; each model has its own sampling choices, defaults and note (mock backend).
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 900 } });
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
const pick = async (name) => { await p.click(".model-chip"); await p.click(`.menu-item:has-text('${name}')`); await p.waitForSelector(`.model-chip:has-text('${name}') .dot.on`); };
const plus = () => p.click(".cr-left .icon-btn");
const sendHi = async () => { await p.fill("textarea", "hello"); await p.keyboard.press("Enter"); await p.waitForSelector(".composer .send:not(.stop)", { timeout: 20000 }); };
await p.goto(URL); await p.waitForSelector(".empty-hero");

// A model with a thinking switch: styles + the Thinking row; Deep turns thinking on.
await pick("Qwen3 4B");
await plus();
ok((await p.locator("[data-testid=mode-row]").count()) === 1 && (await p.locator("[data-testid=think-row]").count()) === 1, "a model with a thinking switch shows the answer style and the Thinking row");
ok((await p.locator("[data-testid=effort-row]").count()) === 0, "and no effort row");
await p.click("[data-testid=mode-deep]"); await p.keyboard.press("Escape");
await sendHi();
ok((await p.evaluate(() => window.__lastSend?.think)) === "on", "Deep sends thinking on");
await plus(); await p.click("[data-testid=mode-fast]"); await p.keyboard.press("Escape");
await sendHi();
ok((await p.evaluate(() => window.__lastSend?.think)) === "off", "Fast sends thinking off");
await plus(); await p.click("[data-testid=mode-balanced]"); await p.keyboard.press("Escape");

// A model without any of it: neither row.
await pick("Llama 3.2");
await plus();
ok((await p.locator("[data-testid=mode-row]").count()) === 0 && (await p.locator("[data-testid=think-row]").count()) === 0, "a model with no thinking setting shows neither the answer style nor Thinking");
await p.keyboard.press("Escape");

// A model with an effort setting: styles + effort, no Thinking row (it always reasons).
await pick("Snugbolt High");
await plus();
ok((await p.locator("[data-testid=mode-row]").count()) === 1 && (await p.locator("[data-testid=effort-row]").count()) === 1 && (await p.locator("[data-testid=think-row]").count()) === 0, "an effort model shows the answer style and the effort row only");
await p.click("[data-testid=mode-deep]"); await p.keyboard.press("Escape");
await sendHi();
ok((await p.evaluate(() => window.__lastSend?.effort)) === "high", "Deep sends effort high");
await plus(); await p.click("[data-testid=mode-balanced]"); await p.keyboard.press("Escape");

// Model settings: style presets, sampling values, a default effort and a note, all sent with the message.
await pick("Qwen3 4B");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay"); await p.click(".nav-item:has-text('AI & Models')");
await p.click("[data-testid=model-card]:has-text('Qwen3 4B') button[aria-label='Settings for this model']");
await p.waitForSelector("[data-testid=model-prefs]");
await p.click("[data-testid=mp-style-precise]");
ok((await p.inputValue("[data-testid=mp-temp]")) === "0.2" && (await p.inputValue("[data-testid=mp-topK]")) === "20", "a ready-made style fills temperature, Top P and Top K");
ok((await p.locator("[data-testid=model-prefs] .mp-help").first().innerText()).includes("Steady"), "and explains itself");
await p.fill("[data-testid=mp-topK]", "55"); await p.fill("[data-testid=mp-maxTokens]", "512");
await p.fill("[data-testid=mp-note]", "Answer in short sentences.");
ok((await p.locator("[data-testid=mp-think]").count()) === 1, "a model with a thinking switch offers a default for it");
await p.click("[data-testid=mp-think] button:has-text('Off')");
await p.keyboard.press("Escape"); await p.waitForSelector(".empty-hero, .chat-layout");
await sendHi();
const sent = await p.evaluate(() => window.__lastSend);
ok(sent.topK === 55 && sent.maxTokens === 512 && sent.topP === 0.8 && sent.modelNote === "Answer in short sentences.", "the model's own sampling choices and note are sent: " + JSON.stringify({ topK: sent.topK, maxTokens: sent.maxTokens, topP: sent.topP, note: sent.modelNote }));
ok(sent.think === "off", "the model's default (thinking off) applies when the chat says Auto");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings-overlay"); await p.click(".nav-item:has-text('AI & Models')");
await p.click("[data-testid=model-card]:has-text('Qwen3 4B') button[aria-label='Settings for this model']");
await p.click("[data-testid=mp-reset-all]");
ok((await p.inputValue("[data-testid=mp-topK]")) === "" && (await p.inputValue("[data-testid=mp-note]")) === "", "Reset this model clears them all");
ok((await p.locator("[data-testid=model-card]:has-text('Llama') [data-testid=mp-think]").count()) === 0, "a model without a thinking switch offers no default for it");
// A narrow window: the sidebar is a drawer over the chat, closed until asked for, and the message box keeps its buttons.
const n = await b.newPage({ viewport: { width: 480, height: 860 } });
await n.goto(URL); await n.waitForSelector(".empty-hero");
ok((await n.locator(".sidebar").count()) === 0, "in a narrow window the sidebar starts closed");
const box = await n.locator(".composer").boundingBox();
ok(box && box.x >= 0 && box.x + box.width <= 480, "and the message box fits the window");
await n.click(".floating-bar .icon-btn.floating");
await n.waitForSelector(".app.narrow .sidebar");
ok((await n.locator(".drawer-back").count()) === 1, "the sidebar opens as a drawer over the chat");
await n.click(".drawer-back", { position: { x: 440, y: 400 } });
ok((await n.locator(".sidebar").count()) === 0, "a click outside closes it");
await n.close();
ok(errors.length === 0, "no console errors" + (errors.length ? ": " + errors[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
