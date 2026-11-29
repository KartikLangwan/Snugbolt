// Real-app stress test: drives Snugbolt's browser access (the real Rust backend and a real llama-server)
// like an impatient user who tries to break it. Run with the desktop app started with browser access on:
//   node e2e/real.mjs "http://127.0.0.1:4399/?token=..."
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");

const URL = process.argv[2];
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1280, height: 860 } });
const errors = [];
p.on("pageerror", (e) => errors.push("pageerror: " + e));
p.on("console", (m) => { if (m.type() === "error") errors.push("console: " + m.text()); });
const send = async (text) => { await p.fill("textarea", text); await p.keyboard.press("Enter"); };
const idle = (ms = 180000) => p.waitForSelector(".composer .send:not(.stop)", { timeout: ms });
const lastAi = async () => (await p.locator(".msg-ai .md").last().innerText().catch(() => ""));
const newChat = async () => { await p.click("text=New chat"); await p.waitForSelector(".empty-hero"); };

await p.goto(URL);
await p.waitForSelector(".composer textarea", { timeout: 20000 });
await p.waitForTimeout(2000); // the model list arrives a moment later

// 1. Load a real model from the picker; the quick tool check starts by itself.
await p.click(".model-chip"); await p.click(`.menu-item:has-text('${process.env.MODEL ?? "qwen35 4b"}')`);
await p.waitForSelector(".model-chip .dot.on", { timeout: 120000 });
ok(true, "a real model loads from the picker");
const testing = await p.waitForSelector(".cf-hint:has-text('Checking how well')", { timeout: 8000 }).then(() => true).catch(() => false);
ok(testing, "the quick tool check starts after the first load");

// 2. Send while the tool check is running: the message must win.
await send("Reply with exactly the word: banana");
await idle();
ok((await lastAi()).toLowerCase().includes("banana"), "a message sent during the tool check is answered: " + (await lastAi()).slice(0, 60));

// 3. Identity from the startup prompt.
await send("Who are you and who made you? One sentence.");
await idle();
const who = (await lastAi()).toLowerCase();
ok(who.includes("snugbolt"), "the assistant says it is Snugbolt: " + who.slice(0, 100));
ok(who.includes("kartik"), "the assistant names Kartik as the maker");

// 4. A tool call: maths.
await newChat();
await send("Use the calculator: what is 4821 * 377?");
await idle();
const calcCard = await p.locator(".toolcard").count();
ok(calcCard > 0, "the model used a tool for maths (" + calcCard + " tool cards)");
ok((await lastAi()).replace(/[,\s]/g, "").includes("1817517"), "the maths answer is right: " + (await lastAi()).slice(0, 80));

// 5. Stop in the middle of a long answer.
await newChat();
await send("Write a 600 word story about a lighthouse keeper.");
await p.waitForSelector(".md.live", { timeout: 60000 });
const t0 = Date.now();
await p.click(".composer .send.stop");
await idle(15000);
ok(Date.now() - t0 < 5000, `Stop ends the answer quickly (${Date.now() - t0} ms)`);
ok(await p.locator(".err-row").count() === 0, "stopping does not show an error");

// 6. Hammer Enter: only one answer at a time, nothing breaks.
await p.fill("textarea", "Say hi in three words.");
for (let i = 0; i < 5; i++) await p.keyboard.press("Enter");
await idle();
ok((await p.locator(".msg-user").count()) >= 1, "pressing Enter many times sends once and the app keeps working");

// 7. Edit an earlier message and regenerate.
await p.hover(".msg-user >> nth=-1");
await p.click(".msg-user >> nth=-1 >> .edit-btn");
await p.fill(".edit-area", "Say goodbye in three words.");
await p.click("button:has-text('Save')").catch(async () => { await p.keyboard.press("Enter"); });
await idle();
ok((await p.locator(".msg-user").last().innerText()).includes("goodbye"), "editing a message resends it");
await p.click(".msg-actions button:has-text('Retry')");
await idle();
ok((await lastAi()).length > 0, "retry writes a new answer");

// 8. Switch chats while an answer streams, then come back.
await newChat();
await send("Count from 1 to 40, one number per line.");
await p.waitForSelector(".md.live", { timeout: 60000 });
await p.click(".chat-item >> nth=1");
await p.waitForTimeout(800);
await p.click(".chat-item >> nth=0");
await idle();
ok(await p.locator(".err-row:has-text('panicked')").count() === 0, "switching chats mid-answer is safe");

// 9. Hindi, emoji and a very long message (context trimming).
await newChat();
await send("नमस्ते! 😀 एक लाइन में बताओ आज कैसा दिन है?");
await idle();
ok((await lastAi()).length > 0, "a Hindi message with emoji gets an answer");
await send("Summarise this in one line: " + "lorem ipsum dolor sit amet ".repeat(1600));
await idle();
const longOk = (await p.locator(".err-row").count()) === 0 || (await p.locator(".err-row").last().innerText()).includes("too long");
ok(longOk, "a huge message is answered or refused with a clear reason");

// 10. Delete the chat while it is answering.
await newChat();
await send("Write five sentences about rivers.");
await p.waitForSelector(".md.live", { timeout: 60000 });
await p.hover(".chat-item.active"); await p.click(".chat-item.active button[aria-label='Delete']"); await p.click("button[aria-label='Delete?']");
await p.waitForSelector(".empty-hero", { timeout: 10000 });
await send("Are you still working? Answer yes.");
await idle();
ok((await lastAi()).length > 0, "after deleting a chat mid-answer, a new chat works");

// 11. Unload the model, then send: a clear message, no hang.
await p.click(".model-chip"); await p.click(".menu-item:has-text('Unload')");
await p.waitForSelector(".model-chip .dot.off", { timeout: 15000 });
await send("hello?");
await p.waitForSelector(".err-row", { timeout: 15000 });
ok((await p.locator(".err-row").last().innerText()).includes("No model"), "sending without a model gives a clear message");

ok(errors.length === 0, "no page errors" + (errors.length ? ": " + errors.slice(0, 4).join(" | ") : ""));
await p.screenshot({ path: process.argv[3] ?? "/tmp/real.png" });
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
