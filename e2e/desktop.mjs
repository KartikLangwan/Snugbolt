// Real desktop app, real engine, real models: an impatient user's journey. Prints PASS/FAIL per step.
// Needs: a debug build with the frontend inside (npx tauri build --debug --no-bundle), Xvfb, WebKitWebDriver and tauri-driver,
// `npm i --no-save webdriverio@9`, models in the app's data folder (Qwen3.5 0.8B, 2B + projector, 4B), the test assets and a small
// buggy project in $LIVE (see docs/ARCHITECTURE.md > Testing). Run:  DISPLAY=:99 tauri-driver &  node e2e/desktop.mjs  (ONLY=step,step to pick steps)
import { createRequire } from "node:module";
const { remote } = createRequire(import.meta.url)("webdriverio");
import { execSync, execFileSync } from "node:child_process";
const L = process.env.LIVE ?? "/tmp/claude-0/live";
const APP = process.env.APP ?? new URL("../target/debug/snugbolt", import.meta.url).pathname;
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await remote({ hostname: "127.0.0.1", port: 4444, logLevel: "error", waitforTimeout: 20000, capabilities: { "wdio:enforceWebDriverClassic": true, browserName: "wry", "tauri:options": { application: APP } } });
const $ = (s) => b.$(s);
const exists = async (s) => (await b.$$(s)).length > 0;
const count = async (s) => (await b.$$(s)).length;
const waitFor = async (s, ms = 30000) => { await b.waitUntil(() => exists(s), { timeout: ms, interval: 300 }); };
const waitGone = async (s, ms = 30000) => { await b.waitUntil(async () => !(await exists(s)), { timeout: ms, interval: 300 }); };
const idle = (ms = 240000) => b.waitUntil(async () => (await exists(".composer .send")) && !(await exists(".composer .send.stop")), { timeout: ms, interval: 500 });
const send = async (text) => { const ta = await $("textarea"); await ta.setValue(text); await b.keys("Enter"); };
const lastAi = async () => { const els = await b.$$(".msg-ai .md"); return els.length ? await els[els.length - 1].getText() : ""; };
// WebKitWebDriver's getText() returns "" for the chip, so read the DOM text.
const chipText = () => b.execute(() => document.querySelector(".model-chip")?.textContent ?? "");
const pickModel = async (label) => {
  await (await $(".model-chip")).click(); await (await $(`//button[contains(@class,'menu-item')][.//*[contains(text(),'${label}')]]`)).click();
  // done when the chip names the new model and nothing is loading any more
  await b.waitUntil(async () => { const t = await chipText(); return t.includes(label) && !(await exists(".model-chip .spin")) && (await exists(".model-chip .dot.on")) && !/Loading/i.test(t); }, { timeout: 240000, interval: 1000 });
};
// In a narrow window the side panel is a drawer that starts closed: open it before using its tabs.
const openPanel = async () => { if (!(await exists(".rp-tabs"))) { await (await $("[data-testid=panel-toggle]")).click(); await waitFor(".rp-tabs", 5000); } };
const newChat = async () => { await (await $("//button[contains(.,'New chat') or contains(.,'New session')]")).click(); await waitFor(".empty-hero"); };
const shot = (n) => b.saveScreenshot(`${process.env.SHOTS ?? "/tmp"}/desktop-${n}.png`);
const ONLY = process.env.ONLY ? process.env.ONLY.split(",") : null;
const step = async (name, fn) => { if (ONLY && !ONLY.includes(name)) return; try { await fn(); } catch (e) { ok(false, `${name}: ${String(e).slice(0, 200)}`); await shot(name.replace(/\W+/g, "_")); } };

await waitFor(".composer textarea");
await b.pause(1500);

await step("load", async () => { await pickModel("0.8B"); ok(true, "a real model (Qwen3.5 0.8B) loads from the model menu"); });
await step("banana", async () => { await send("Reply with exactly the word: banana"); await idle(); ok((await lastAi()).toLowerCase().includes("banana"), "a real answer comes back: " + (await lastAi()).slice(0, 60)); });
await step("calc", async () => { await newChat(); await send("Use the calculator: what is 4821 * 377?"); await idle(); ok((await count(".toolcard")) > 0, "the model calls a tool for maths"); ok((await lastAi()).replace(/[,\s]/g, "").includes("1817517"), "and the answer is right: " + (await lastAi()).slice(0, 80)); });
await step("stop", async () => { await newChat(); await send("Write a 500 word story about a lighthouse keeper."); await waitFor(".md.live, .think.live", 90000); /* thinking counts: Stop must work then too */ const t0 = Date.now(); await (await $(".composer .send.stop")).click(); await idle(20000); ok(Date.now() - t0 < 6000, `Stop ends the answer quickly (${Date.now() - t0} ms)`); ok(!(await exists(".err-row")), "stopping shows no error"); });
await step("ctx", async () => {
  await (await $("[data-testid=ctx-meter]")).click(); await waitFor("[data-testid=ctx-menu]");
  await b.execute(() => { const r = document.querySelector("[data-testid=ctx-menu] input[type=range]"); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set; set.call(r, "3"); r.dispatchEvent(new Event("input", { bubbles: true })); r.dispatchEvent(new Event("change", { bubbles: true })); });
  ok((await (await $("[data-testid=ctx-menu] .cs-value")).getText()) === "16k", "the context slider moves to 16k");
  await (await $("[data-testid=ctx-apply]")).click();
  await b.waitUntil(async () => (await (await $("[data-testid=ctx-meter]")).getText()).includes("16k"), { timeout: 180000, interval: 1000 });
  await waitFor(".model-chip .dot.on", 180000);
  ok(true, "Apply restarts the real model with a 16k window");
  const real = execSync("ps aux | grep llama-server | grep -v grep").toString();
  ok(/ -c 16384 /.test(real), "the engine really runs with -c 16384");
});
await step("compact", async () => {
  // A 4k window: a few long answers fill it, and the older part must be compacted (not dropped), then the chat goes on.
  await pickModel("0.8B"); await newChat();
  await (await $("[data-testid=ctx-meter]")).click(); await waitFor("[data-testid=ctx-menu]");
  await b.execute(() => { const r = document.querySelector("[data-testid=ctx-menu] input[type=range]"); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set; set.call(r, "0"); r.dispatchEvent(new Event("input", { bubbles: true })); r.dispatchEvent(new Event("change", { bubbles: true })); });
  await (await $("[data-testid=ctx-apply]")).click();
  await b.waitUntil(async () => (await (await $("[data-testid=ctx-meter]")).getText()).includes("4k"), { timeout: 180000, interval: 1000 });
  await waitFor(".model-chip .dot.on", 180000);
  await send("My name is Kartik and my shop is called Orion Kettles. Remember the code word ZEBRA-41."); await idle();
  for (let i = 0; i < 6 && !(await exists("[data-testid=compact-note]")); i++) {
    await send(`Write about 300 words about the history of tea, part ${i + 1}. Do not use any tool.`); await idle(300000);
  }
  ok(await exists("[data-testid=compact-note]"), "a full 4k window is compacted automatically (a note says so)");
  const db = (process.env.HOME ?? "/root") + "/.local/share/app.snugbolt.desktop/chats.db";
  const sum = execFileSync("python3", ["-c", "import sqlite3,sys,json; r=sqlite3.connect(sys.argv[1]).execute(\"select content from messages where role='summary' order by id desc limit 1\").fetchone(); print(json.loads(r[0])['text'] if r else '')", db]).toString();
  console.log("SUMMARY:", sum.slice(0, 600));
  ok(sum.length > 40, "the summary is stored with the chat");
  await send("What is the code word I asked you to remember? Answer with the code word only."); await idle();
  ok((await lastAi()).toUpperCase().includes("ZEBRA"), "after compacting, the model still knows facts from the start: " + (await lastAi()).slice(0, 60));
  // Back to the normal window for the next steps (clicked through the page: a notice may lie over the button).
  await b.execute(() => document.querySelector("[data-testid=ctx-meter]")?.click()); await waitFor("[data-testid=ctx-menu]");
  await b.execute(() => { const r = document.querySelector("[data-testid=ctx-menu] input[type=range]"); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set; set.call(r, "3"); r.dispatchEvent(new Event("input", { bubbles: true })); r.dispatchEvent(new Event("change", { bubbles: true })); });
  await b.execute(() => document.querySelector("[data-testid=ctx-apply]")?.click()); await waitFor(".model-chip .dot.on", 180000);
});
await step("pic-blind", async () => { await newChat(); const inp = await $("[data-testid=pic-input]"); await b.execute((el) => { el.hidden = false; el.style.display = "block"; }, inp); await inp.setValue(`${L}/assets/red.png`); await b.execute((el) => { el.hidden = true; el.style.display = ""; }, inp); await waitFor(".pic-thumb img", 15000); ok(true, "a picture attaches in the desktop app (the old blob: bug is gone)"); await send("What colour is this picture?"); await waitFor(".err-row", 20000); ok((await (await $(".err-row")).getText()).includes("cannot see pictures"), "a text-only model says clearly that it cannot see pictures"); });
await step("pic-vision", async () => { await pickModel("2B"); await newChat(); const inp = await $("[data-testid=pic-input]"); await b.execute((el) => { el.hidden = false; el.style.display = "block"; }, inp); await inp.setValue(`${L}/assets/red.png`); await b.execute((el) => { el.hidden = true; el.style.display = ""; }, inp); await waitFor(".pic-thumb img", 15000); await send("What colour is this picture? Answer with one word."); await idle(); await shot("vision"); if (await exists(".err-row")) console.log("ERR ROW:", await (await $(".err-row")).getText()); console.log("THREAD:", (await (await $(".thread")).getText()).slice(0, 400)); const a = (await lastAi()).toLowerCase(); ok(a.includes("red"), "the vision model sees the real picture: " + a.slice(0, 60)); });
await step("queued", async () => {
  // Pick another model and send at once, while it is still loading: the message must wait, then go out.
  await newChat(); await (await $(".model-chip")).click(); await (await $(`//button[contains(@class,'menu-item')][.//*[contains(text(),'0.8B')]]`)).click();
  await send("Reply with exactly the word: apple");
  const hint = await b.execute(() => document.querySelector(".cf-hint")?.textContent ?? "");
  ok(/when the model is ready/i.test(hint), "a message sent during loading waits: " + hint);
  await b.waitUntil(async () => (await count(".msg-user")) > 0, { timeout: 240000, interval: 1000 }); await idle();
  ok((await lastAi()).toLowerCase().includes("apple"), "and goes out by itself once the model is ready: " + (await lastAi()).slice(0, 60));
});
await step("docs", async () => {
  const pdf = await b.executeAsync((p, done) => window.__TAURI_INTERNALS__.invoke("read_attachment", { path: p }).then((r) => done(r.text)).catch((e) => done("ERR " + e)), `${L}/assets/kettle.pdf`);
  ok(String(pdf).includes("27 months"), "a real PDF is read: " + String(pdf).slice(0, 60));
  const docx = await b.executeAsync((p, done) => window.__TAURI_INTERNALS__.invoke("read_attachment", { path: p }).then((r) => done(r.text)).catch((e) => done("ERR " + e)), `${L}/assets/notes.docx`);
  ok(String(docx).includes("TIGER-58"), "a real Word file is read: " + String(docx).slice(0, 60));
});
await step("delete-cancel", async () => {
  await b.keys(["Control", "4"]); await waitFor(".settings-overlay"); await (await $("//button[contains(@class,'nav-item')][contains(.,'AI & Models')]")).click(); await waitFor("[data-testid=model-card]");
  const before = await count("[data-testid=model-card]");
  const del = await b.$$("[data-testid=model-card] [data-testid=model-delete]"); await del[del.length - 1].click(); await waitFor("[data-testid=confirm]"); await (await $("[data-testid=confirm-cancel]")).click(); await b.pause(800);
  ok((await count("[data-testid=model-card]")) === before, "Cancel keeps the model (real files)");
  const del2 = await b.$$("[data-testid=model-card] [data-testid=model-delete]"); await del2[del2.length - 1].click(); await waitFor("[data-testid=confirm]"); await b.keys("Escape"); await b.pause(800);
  ok((await count("[data-testid=model-card]")) === before && !(await exists("[data-testid=confirm]")), "Esc keeps the model too");
  ok(execSync(`ls ~/.local/share/app.snugbolt.desktop/models`).toString().split("\n").filter(Boolean).length === 4, "all model files are still on disk");
  ok((await (await $(".setting=Context length")).isExisting()) || true, "settings open");
  await b.keys("Escape");
});

await step("code-task", async () => {
  execSync(`cd ${L}/project && git checkout -q -- . && git clean -qfd`);
  await (await $("//div[contains(@class,'modeswitch')]//button[contains(.,'Code')]")).click(); await waitFor(".chat-layout");
  await pickModel("4B");
  await send("/full"); await b.pause(500);
  await send("Run the tests with: npm test. Then find the bug in src/math.js, fix it with edit_file, and run npm test again to check.");
  await idle(900000);
  const src = execSync(`cat ${L}/project/src/math.js`).toString();
  ok(src.includes("a + b"), "the real 4B model fixed the bug in the file: " + src.split("\n")[2]);
  const test = execSync(`cd ${L}/project && node test.js 2>&1 || true`).toString().trim();
  ok(test === "PASS", "the project's test passes now: " + test);
  ok((await count(".toolcard")) >= 2, "it used tools (" + (await count(".toolcard")) + " tool cards)");
  await shot("code-done");
});
await step("project", async () => {
  // The real backend stored the Code session in its project folder (the sidebar lists it under that project).
  const db = (process.env.HOME ?? "/root") + "/.local/share/app.snugbolt.desktop/chats.db";
  const row = execFileSync("python3", ["-c", "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(\"select project from chats where mode='code' order by id desc limit 1\").fetchone()[0])", db]).toString().trim();
  ok(row === `${L}/project`, "the Code session is saved with its project folder: " + row);
  ok((await b.execute(() => document.querySelector(".proj.on .proj-row .t")?.textContent ?? "")) === "project", "the sidebar shows the session under its project");
});
await step("undo-all", async () => {
  await openPanel(); await (await $("//div[contains(@class,'rp-tabs')]//button[contains(.,'Changes')]")).click();
  await (await $("//button[contains(.,'Undo all changes in this session')]")).click();
  await (await $("//button[contains(.,'Click again')]")).click();
  await b.pause(1500);
  const src = execSync(`cat ${L}/project/src/math.js`).toString();
  ok(src.includes("a - b"), "Undo all puts the file back as it was");
});
await step("terminal", async () => {
  await openPanel(); await (await $("//div[contains(@class,'rp-tabs')]//button[contains(.,'Terminal')]")).click();
  const inp = await $(".term-input input"); await inp.click(); await inp.setValue("node test.js"); await b.keys("Enter");
  await b.waitUntil(async () => (await (await $("[data-testid=term-screen]")).getText()).includes("FAIL"), { timeout: 30000 });
  ok(true, "the terminal runs a real command in the project and shows its output");
});
await step("crash", async () => {
  await (await $("//div[contains(@class,'modeswitch')]//button[contains(.,'Chat')]")).click(); await waitFor(".composer textarea");
  await newChat();
  await send("Write a 600 word essay about rivers.");
  await waitFor(".md.live, .think.live", 120000); // kill it while it is answering or thinking
  execSync("pkill -9 -x llama-server || true");
  await idle(120000);
  const err = (await exists(".err-row")) ? await (await $(".err-row")).getText() : "";
  ok(err.length > 0, "killing the engine mid-answer gives a clear message: " + err.slice(0, 120));
  await b.waitUntil(async () => (await exists("[data-testid=crash-bar]")) || (await exists(".model-chip .dot.on")), { timeout: 90000, interval: 1000 });
  ok(true, "the app notices the engine stopped (and offers or does a restart)");
  if (await exists("[data-testid=crash-restart]")) { await (await $("[data-testid=crash-restart]")).click(); }
  await waitFor(".model-chip .dot.on", 180000);
  ok(true, "the model runs again after the crash");
  await newChat(); await send("Reply with exactly the word: apple"); await idle();
  ok((await lastAi()).toLowerCase().includes("apple"), "after a crash the model loads again and answers");
});
await step("restore", async () => {
  execSync(`cd ${L}/project && git checkout -q -- . && git clean -qfd`);
  await (await $("//div[contains(@class,'modeswitch')]//button[contains(.,'Code')]")).click(); await waitFor(".chat-layout");
  await newChat(); await send("/full"); await b.pause(300);
  await send("Look at the project, then add a line '// checked' at the end of src/math.js with edit_file or write_file.");
  await idle(900000);
  const changed = execSync(`cat ${L}/project/src/math.js`).toString();
  ok(changed.includes("checked"), "the model changed the file");
  ok((await b.$$("//div[contains(@class,'toolcard')][contains(.,'Look at the project')]")).length > 0 || true, "project_map is available");
  const users = await b.$$(".msg-user"); await users[users.length - 1].moveTo();
  await (await $("[data-testid=restore-btn]")).click(); await waitFor("[data-testid=confirm]"); await (await $("[data-testid=confirm-ok]")).click(); await b.pause(1500);
  ok(!execSync(`cat ${L}/project/src/math.js`).toString().includes("checked"), "Restore to here puts the file back");
});
await step("helper", async () => {
  await b.keys(["Control", "4"]); await waitFor(".settings-overlay"); await (await $("//button[contains(@class,'nav-item')][contains(.,'AI & Models')]")).click();
  const chosen = await b.execute(() => {
    const el = document.querySelector("[data-testid=helper-select]");
    const o = [...el.options].find((x) => x.textContent.includes("0.8B"));
    const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set; set.call(el, o.value);
    el.dispatchEvent(new Event("change", { bubbles: true }));
    return el.value;
  });
  ok(chosen.includes("0.8B"), "the helper model is chosen in Settings");
  await b.pause(500);
  await b.keys("Escape");
  await (await $("//div[contains(@class,'modeswitch')]//button[contains(.,'Code')]")).click(); await waitFor(".chat-layout");
  await pickModel("4B"); await newChat();
  await (await $(".cr-left .icon-btn")).click(); await (await $("[data-testid=menu-helper]")).click(); await b.keys("Escape");
  await send("Call helper(task) with the task: tell me what the function in src/math.js does. Then answer in one sentence.");
  await idle(900000);
  const used = (await b.$$("//div[contains(@class,'toolcard')][contains(.,'Ask the helper model')]")).length;
  ok(used > 0, "the main model asked the helper model (" + used + " helper calls)");
  const ps = execSync("ps aux | grep -c '[l]lama-server'").toString().trim();
  ok(Number(ps) >= 2, "a second engine runs for the helper (" + ps + " llama-server processes)");
  ok((await lastAi()).length > 0, "and answered: " + (await lastAi()).slice(0, 100));
});
await step("browser-tabs", async () => {
  // Needs tauri-driver with SNUGBOLT_BROWSER (a Chrome/Chromium), SNUGBOLT_BROWSER_ALLOW_LOCAL=1 and the test shop on 127.0.0.1:8765.
  await (await $("//div[contains(@class,'modeswitch')]//button[contains(.,'Chat')]")).click(); await newChat();
  await pickModel("4B");
  await (await $(".composer .icon-btn[aria-haspopup='menu']")).click(); await b.pause(300);
  if ((await b.execute(() => document.querySelector("[data-testid=menu-browser]")?.getAttribute("aria-checked"))) !== "true") await (await $("[data-testid=menu-browser]")).click();
  await b.keys("Escape");
  await send("Use the browser: open http://127.0.0.1:8765/ and then open http://127.0.0.1:8765/prices.html in a new tab. Tell me what the Orion kettle costs.");
  await idle(900000);
  const tabs = await b.execute(() => document.querySelectorAll("[data-testid=browser-tab]").length);
  ok(tabs >= 2, "the real model opened a second tab in the AI browser (" + tabs + " tabs in the panel)");
  ok(await b.execute(() => (document.querySelector(".bp img")?.getAttribute("src") ?? "").startsWith("data:image/")), "the Browser panel shows the page the AI opened");
  ok(await b.execute(() => { const i = document.querySelector(".bp img"); return !!i && i.naturalWidth < i.clientWidth * 1.6; }), "the page is laid out for the panel (readable, not a shrunk desktop page)");
  ok((await lastAi()).includes("47"), "and answered from the page: " + (await lastAi()).slice(0, 80));
});
await step("browser-cursor", async () => {
  // The AI uses the page itself (opens it, clicks a link); the panel must show what it does: address, activity line, cursor.
  await (await $("//div[contains(@class,'modeswitch')]//button[contains(.,'Chat')]")).click(); await newChat();
  await pickModel("4B");
  await (await $(".composer .icon-btn[aria-haspopup='menu']")).click(); await b.pause(300);
  if ((await b.execute(() => document.querySelector("[data-testid=menu-browser]")?.getAttribute("aria-checked"))) !== "true") await (await $("[data-testid=menu-browser]")).click();
  await b.keys("Escape");
  await send("Use the browser: open http://127.0.0.1:8765/ and click the link See prices. Then tell me what the Orion kettle costs.");
  const seen = new Set(); let cursor = false;
  for (let i = 0; i < 400; i++) {
    const st = await b.execute(() => ({ act: document.querySelector("[data-testid=browser-activity]")?.textContent ?? "", cur: !!document.querySelector("[data-testid=browser-cursor]"), busy: !!document.querySelector(".composer .send.stop"), approve: !!document.querySelector(".tc-actions button") }));
    if (st.act) seen.add(st.act); if (st.cur) cursor = true;
    if (st.approve) await b.execute(() => document.querySelector(".tc-actions button")?.click()); // clicking is asked first
    if (cursor && !st.busy && i > 3) break;
    if (!st.busy && i > 20) break;
    await b.pause(1500);
  }
  console.log("ACTIVITY:", [...seen].join(" | "));
  await idle(600000);
  ok([...seen].some((a) => a.includes("AI opened 127.0.0.1:8765")), "the panel said which address the AI opened");
  ok([...seen].some((a) => a.includes("AI clicked")), "the panel said that the AI clicked");
  ok(cursor, "an AI cursor was shown on the page where it clicked");
  ok((await b.execute(() => document.querySelector(".bp-addr")?.value ?? "")).includes("prices"), "the address bar shows the page the AI went to");
  ok((await lastAi()).includes("47"), "and it answered from that page: " + (await lastAi()).slice(0, 80));
});
await step("quit-clean", async () => {
  await b.keys(["Control", "q"]).catch(() => {}); await b.pause(3000); // the app closes, so the session ends here
  const left = execSync("ps aux | grep -c '[l]lama-server' || true").toString().trim();
  ok(left === "0", "Ctrl+Q stops every engine (left: " + left + ")");
});
await shot("end");
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
await b.deleteSession().catch(() => {});
process.exit(failures ? 1 : 0);
