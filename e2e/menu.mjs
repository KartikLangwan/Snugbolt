// Browser end-to-end test: the app menu (☰ File / Edit / View / Go / Help) and its keyboard shortcuts (mock backend).
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 860 } });
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
const setting = (k) => p.evaluate((key) => JSON.parse(localStorage.getItem("snugbolt.settings.v1") || "{}")[key], k);
const pick = async (group, label) => { await p.click("[data-testid=app-menu]"); await p.hover(`[data-testid=menu-${group}]`); await p.click(`.am-list .am-item:has-text("${label}")`); await p.waitForTimeout(200); };

await p.goto(URL); await p.waitForSelector(".empty-hero");
await p.click("[data-testid=app-menu]");
ok((await p.locator(".am-group").allInnerTexts()).join(",") === "File,Edit,View,Go,Help", "the ☰ menu has File, Edit, View, Go and Help");
await p.hover("[data-testid=menu-view]"); await p.waitForSelector(".am-list .am-item:has-text('Full screen')");
ok((await p.locator(".am-list .am-k").allInnerTexts()).includes("F11"), "items show their shortcuts (Full screen: F11)");
await p.keyboard.press("Escape");
ok((await p.locator(".am-pop").count()) === 0, "Esc closes the menu");

await pick("view", "Zoom in");
ok((await setting("textSize")) === "large", "View > Zoom in makes the text larger");
await p.keyboard.press("Control+0");
ok((await setting("textSize")) === "normal", "Ctrl+0 goes back to the actual size");
await p.keyboard.press("Control+=");
ok((await setting("textSize")) === "large", "Ctrl+= zooms in too");
await p.keyboard.press("Control+0");

await p.click("[data-testid=app-menu]"); await p.hover("[data-testid=menu-view]"); await p.hover(".am-item.has-sub"); await p.click(".am-sub .am-item:has-text('Dark')");
ok((await setting("theme")) === "dark", "View > Theme > Dark switches the theme");
await p.click("[data-testid=app-menu]"); await p.hover("[data-testid=menu-view]"); await p.hover(".am-item.has-sub"); await p.click(".am-sub .am-item:has-text('System')");

await pick("view", "Sidebar");
ok((await p.locator(".sidebar").count()) === 0, "View > Sidebar hides the sidebar");
ok((await p.locator(".floating-bar [data-testid=app-menu]").count()) === 1, "with the sidebar hidden, the menu is still there");
await p.keyboard.press("Control+b"); await p.waitForSelector(".sidebar");
ok(true, "Ctrl+B brings the sidebar back");

await pick("help", "Shortcuts");
ok((await p.locator(".settings-overlay").count()) === 1 && (await p.locator(".settings").innerText()).includes("Ctrl+Shift+B"), "Help > Shortcuts lists the new shortcuts too");
await p.keyboard.press("Escape"); await p.waitForSelector(".empty-hero");

// Code mode: the View items open the side panel tabs.
await p.keyboard.press("Control+2"); await p.waitForSelector("[data-testid=projects]");
await p.keyboard.press("Control+`"); await p.waitForTimeout(300);
ok((await p.locator(".rp-tabs button.on").innerText()).includes("Terminal"), "Ctrl+` opens the Terminal tab");
await p.keyboard.press("Control+Shift+G"); await p.waitForTimeout(300);
ok((await p.locator(".rp-tabs button.on").innerText()).includes("Changes"), "Ctrl+Shift+G opens Changes");
await p.keyboard.press("Control+j"); await p.waitForTimeout(300);
ok((await p.locator(".screen-slot:not([hidden]) .rp-wrap").count()) === 0, "Ctrl+J hides the side panel");
await p.keyboard.press("Control+j"); await p.waitForTimeout(300);
ok((await p.locator(".screen-slot:not([hidden]) .rp-wrap").count()) === 1, "and shows it again");
await pick("file", "Export chat");
ok((await p.locator(".toast").last().innerText()).includes("nothing to export"), "File > Export on an empty session says there is nothing yet");

// Edit > Copy keeps working on the selected text (the menu does not take the focus).
await p.keyboard.press("Control+1"); await p.waitForSelector(".empty-hero");
await p.fill(".composer textarea", "hello menu"); await p.focus(".composer textarea"); await p.keyboard.press("Control+a");
await p.click("[data-testid=app-menu]");
ok(await p.evaluate(() => document.activeElement?.tagName === "TEXTAREA"), "opening the menu keeps the focus in the message box");
await p.keyboard.press("Escape");

ok(errors.length === 0, "no page errors" + (errors.length ? ": " + errors.slice(0, 3).join(" | ") : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
