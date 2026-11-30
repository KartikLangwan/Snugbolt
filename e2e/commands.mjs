// Browser end-to-end test: slash commands, /goal, Deep research (mock backend).
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const ctx = await b.newContext({ viewport: { width: 1360, height: 860 } });
await ctx.grantPermissions(["clipboard-read", "clipboard-write"]);
const p = await ctx.newPage();
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
const setting = (k) => p.evaluate((key) => JSON.parse(localStorage.getItem("snugbolt.settings.v1") || "{}")[key], k);
const lastToast = async () => (await p.locator(".toast").last().innerText()).replace(/\s+/g, " ");
const idle = () => p.waitForSelector(".composer .send:not(.stop)", { timeout: 30000 });
const run = async (cmd) => { await p.fill(".composer textarea", cmd); await p.waitForTimeout(150); await p.keyboard.press("Enter"); await p.waitForTimeout(250); };

await p.goto(URL); await p.waitForSelector(".empty-hero");
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3 4B')"); await p.waitForSelector(".model-chip .dot.on");

// The / list.
await p.fill(".composer textarea", "/");
const names = await p.locator(".sug-item").allInnerTexts();
ok(["/research", "/goal", "/memory", "/web", "/think", "/model", "/context", "/retry", "/copy", "/export", "/help"].every((n) => names.some((x) => x.includes(n))), "typing / lists the new commands");
ok(!names.some((x) => x.includes("/plan")), "Code-only commands are not offered in Chat");
await p.fill(".composer textarea", "");

// /goal keeps a goal in view; an empty /goal removes it.
await p.fill(".composer textarea", "/go"); await p.keyboard.press("Enter");
ok((await p.inputValue(".composer textarea")) === "/goal ", "choosing /goal fills it in so the goal can be typed");
await p.keyboard.type("Plan a 3-day trip to Jaipur"); await p.keyboard.press("Enter");
await p.waitForSelector("[data-testid=goal-bar]");
ok((await p.locator("[data-testid=goal-bar]").innerText()).includes("Jaipur"), "/goal shows the goal above the message box");
ok((await p.locator(".msg-user").count()) === 0, "the command is not sent to the model");
await p.fill(".composer textarea", "Where should I start?"); await p.keyboard.press("Enter"); await idle();
ok((await p.evaluate(() => window.__lastSend?.customInstructions ?? "")).includes("Jaipur"), "the goal goes with every message of this chat");
ok((await p.locator("[data-testid=goal-bar]").count()) === 1, "the goal stays once the chat is saved");
await run("/goal");
ok((await p.locator("[data-testid=goal-bar]").count()) === 0, "an empty /goal removes it");

// /memory, /web, /think, /copy.
await run("/memory I prefer metric units");
ok((await setting("memory")).includes("metric units") && (await setting("memoryOn")) === true, "/memory saves a note and turns memory on");
const webBefore = await setting("webSearch");
await run("/web"); ok((await setting("webSearch")) === !webBefore, "/web switches web search");
await run("/web");
await run("/think"); ok((await setting("thinking")) === "on" && (await lastToast()).includes("Thinking"), "/think moves thinking to On and says so");
await run("/think"); await run("/think");
await run("/copy"); ok((await lastToast()).includes("copied"), "/copy copies the last answer");

// /compact summarises the chat now; on a new empty chat it says there is nothing yet.
await p.fill(".composer textarea", "And what about day two?"); await p.keyboard.press("Enter"); await idle();
await run("/compact");
await p.waitForSelector("[data-testid=compact-note]", { timeout: 5000 });
ok((await p.locator("[data-testid=compact-note]").last().innerText()).includes("summary"), "/compact summarises the older part and says so in the chat");

// /help opens the list of commands.
await run("/help");
await p.waitForSelector("[data-testid=slash-list-chat]");
ok((await p.locator("[data-testid=slash-list-chat]").innerText()).includes("/research"), "/help opens the command list (Settings > Shortcuts)");
await p.keyboard.press("Escape"); await p.waitForSelector(".composer textarea");

// Deep research.
await p.click("text=New chat");
await run("/research");
ok((await p.locator("[data-testid=research-chip]").count()) === 1, "/research turns Deep research on (chip next to the message box)");
await p.fill(".composer textarea", "Which kettle uses the least energy?"); await p.keyboard.press("Enter");
await p.waitForSelector(".notice-row");
ok((await p.locator(".notice-row").innerText()).includes("Deep research"), "it says right away that research takes a few minutes");
await idle();
ok((await p.evaluate(() => window.__lastSend?.research)) === true && (await p.evaluate(() => window.__lastSend?.web)) === true, "the message is sent as Deep research, with web search");
ok((await p.locator(".toolcard").count()) >= 5, "it searches and reads several pages first (" + (await p.locator(".toolcard").count()) + " steps)");
ok((await p.locator(".msg-ai .md h3").count()) >= 2, "then writes a report with sections");
await p.click("[data-testid=research-chip]");
ok((await p.locator("[data-testid=research-chip]").count()) === 0, "the chip turns it off again");

// Message queue: messages sent while an answer is being written wait and go out one by one.
await p.click("text=New chat");
await p.fill(".composer textarea", "Write a long markdown answer with a table and code"); await p.keyboard.press("Enter");
await p.waitForSelector(".composer .send.stop");
await p.fill(".composer textarea", "First follow-up"); await p.keyboard.press("Enter");
await p.fill(".composer textarea", "Second follow-up"); await p.click("[data-testid=queue-add]");
ok((await p.locator("[data-testid=queue-item]").count()) === 2, "Enter (or the queue button) while answering puts messages in the queue");
ok((await p.inputValue(".composer textarea")) === "", "the box is free again for the next message");
ok((await p.locator(".cf-hint").innerText()).includes("2 queued"), "the hint says how many are waiting");
await p.waitForFunction(() => document.querySelectorAll(".msg-user").length === 3 && !document.querySelector("[data-testid=queue-item]") && !document.querySelector(".composer .send.stop"), null, { timeout: 60000 });
{ const u = await p.locator(".msg-user").allInnerTexts(); ok(u[1].includes("First") && u[2].includes("Second"), "after the answer they go out by themselves, in order"); }
// Stop pauses the queue; Send queued goes on.
await p.fill(".composer textarea", "Write a long markdown answer with a table and code again"); await p.keyboard.press("Enter");
await p.waitForSelector(".composer .send.stop");
await p.fill(".composer textarea", "Waiting message"); await p.keyboard.press("Enter");
await p.keyboard.press("Escape"); await idle();
await p.waitForSelector("[data-testid=queue-resume]");
ok((await p.locator("[data-testid=queue-item]").count()) === 1, "Stop (Esc) keeps the queue but pauses it");
await p.waitForTimeout(800);
ok((await p.locator(".msg-user").count()) === 4, "a paused queue does not send by itself");
// Edit puts a queued message back into the box.
await p.click("[data-testid=queue-item] button[aria-label^='Edit']");
ok((await p.inputValue(".composer textarea")) === "Waiting message" && (await p.locator("[data-testid=queue-item]").count()) === 0, "Edit puts the queued message back into the box");
await p.keyboard.press("Enter"); await idle();
ok((await p.locator(".msg-user").count()) === 5, "and it can be sent from there");

ok(errors.length === 0, "no page errors" + (errors.length ? ": " + errors.slice(0, 3).join(" | ") : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
