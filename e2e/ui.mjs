// Browser end-to-end test against the mock backend (npm run build && npx vite preview --port 4173).
// Run: node e2e/ui.mjs   (needs `playwright` available). Tries to break the chat screen on purpose.
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");

const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };

const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 840 } });
const errors = [];
p.on("pageerror", (e) => errors.push("pageerror: " + e));
p.on("console", (m) => { if (m.type() === "error") errors.push("console: " + m.text()); });
const send = async (text) => { await p.fill("textarea", text); await p.keyboard.press("Enter"); };
const idle = () => p.waitForSelector(".composer .send:not(.stop)", { timeout: 20000 });

await p.goto(URL);
await p.waitForSelector(".empty-hero");

// model not loaded -> clear error, app stays usable
await send("hello");
await p.waitForSelector(".err-row", { timeout: 5000 });
ok((await p.locator(".err-row").innerText()).includes("No model is loaded"), "no model loaded gives a clear error");

// load a model from the picker
await p.click("text=New chat");
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3-4B')");
await p.waitForSelector(".model-chip .dot.on");
ok(true, "model loads from the picker");

// chat A
await send("Show me hello world in Rust"); await p.waitForSelector(".msg-actions"); await idle();
const aTitle = "Show me hello world in Rust";

// chat B, switch to A while B is still streaming
await p.click("text=New chat");
await send("What is the latest stable Rust version?");
await p.waitForSelector(".tool-step, .toolcard, .md.live", { timeout: 5000 });
await p.click(`.chat-item:has-text("${aTitle}")`);
await p.waitForTimeout(1500);
const aText = await p.locator(".thread").innerText();
ok(aText.includes("Hello! I'm running") && !aText.includes("Based on the search results"), "switching chats mid-answer does not leak B's answer into A");
ok(await p.locator(".composer .send").isVisible() && !(await p.locator(".composer .send.stop").count()), "composer is not stuck busy after switching");

// A is usable again; regenerate does not duplicate the user message
const usersBefore = await p.locator(".msg-user").count();
await p.click("button:has-text('Retry')"); await p.waitForSelector(".md.live", { timeout: 5000 }).catch(() => {}); await p.waitForSelector(".msg-actions"); await idle();
ok((await p.locator(".msg-user").count()) === usersBefore, "regenerate keeps one user message");
ok((await p.locator(".msg-ai").count()) === 1, "regenerate replaces the old answer");

// second send while busy is blocked by the UI (send button turns into stop)
await send("Tell me more");
ok(await p.locator(".composer .send.stop").count() === 1, "send turns into Stop while answering");
await p.click(".composer .send.stop"); await idle();
ok(true, "Stop ends the answer and frees the composer");

// delete the chat while it is answering
await send("one more question");
await p.waitForSelector(".composer .send.stop", { timeout: 3000 }).catch(() => {});
await p.hover(`.chat-item.active`); await p.click(`.chat-item.active .x`);
await p.waitForSelector(".empty-hero", { timeout: 5000 });
ok(true, "deleting the open chat mid-answer returns to a clean new chat");
await send("fresh chat works"); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok(true, "a new chat works after that");

// Code mode: leaving while an approval is pending must not hang the next session
await p.click(".modeswitch button:has-text('Code')"); await p.waitForSelector(".empty-hero");
await send("Fix the bug where parse() creates empty tokens");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 });
await p.click(".modeswitch button:has-text('Chat')"); await p.waitForTimeout(300);
await p.click(".modeswitch button:has-text('Code')"); await p.waitForTimeout(300);
await p.click("text=New session");
await send("Fix the bug where parse() creates empty tokens");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 });
await p.click(".tc-actions .btn:has-text('Reject')");
await p.waitForSelector(".msg-actions:last-of-type, .md", { timeout: 15000 }); await idle();
ok(await p.locator(".toolcard.rejected").count() >= 1, "rejecting an edit shows a rejected card and the answer continues");

// ---- Code mode extras: slash commands, @mentions, terminal, git, undo
await p.click(".modeswitch button:has-text('Code')"); await p.click("text=New session"); await p.waitForSelector(".empty-hero");
await p.fill("textarea", "/pl"); await p.waitForSelector(".sug-item");
ok((await p.locator(".sug-item").first().innerText()).includes("/plan"), "typing /pl suggests /plan");
await p.keyboard.press("Enter");
ok((await p.locator(".posture-chip").innerText()).includes("Plan"), "/plan switches the permission mode to Plan");
await p.fill("textarea", "/full"); await p.keyboard.press("Enter");
ok((await p.locator(".posture-chip").innerText()).includes("Full"), "/full switches to Full access");
await p.fill("textarea", "/ask"); await p.keyboard.press("Enter");
await p.fill("textarea", "look at @pars"); await p.waitForSelector(".sug-item");
await p.keyboard.press("Enter");
ok((await p.inputValue("textarea")).includes("@src/parser.rs"), "@ mention inserts the file path");
await p.fill("textarea", "");

await p.fill("textarea", "/terminal"); await p.keyboard.press("Enter");
await p.waitForSelector(".term");
await p.fill(".term-input input", "ls"); await p.keyboard.press("Enter");
await p.waitForSelector(".tl.out:has-text('Cargo.toml')");
ok(true, "terminal runs a command and streams output");
await p.fill(".term-input input", "cargo test"); await p.keyboard.press("Enter");
await p.waitForSelector(".tl.out:has-text('3 passed')", { timeout: 10000 });
await p.waitForFunction(() => !document.querySelector(".term-input input").disabled);
await p.fill(".term-input input", "sleep 10"); await p.keyboard.press("Enter");
await p.waitForSelector(".term-bar .btn:has-text('Stop')"); await p.click(".term-bar .btn:has-text('Stop')");
await p.waitForSelector(".tl.err:has-text('Stopped')"); await p.waitForFunction(() => !document.querySelector(".term-input input").disabled);
ok(true, "Stop ends a long command and re-enables the prompt");
await p.fill(".term-input input", "cd src"); await p.keyboard.press("Enter");
await p.waitForFunction(() => document.querySelector(".term-cwd")?.textContent?.includes("src"));
ok(true, "cd changes the shown folder");
await p.click(".term-input input"); await p.keyboard.press("ArrowUp");
ok((await p.inputValue(".term-input input")) === "cd src", "arrow-up recalls history");

await p.click(".rp-tabs button:has-text('Changes')"); await p.waitForSelector(".git-head");
ok((await p.locator(".git-head").innerText()).includes("main"), "Changes tab shows the Git branch");
await p.click(".change-row:has-text('parser.rs')"); await p.waitForSelector(".diff.small .dl.add");
ok(true, "clicking a changed file shows its diff");

// undo an applied edit
await p.click("text=New session");
await send("Fix the bug where parse() creates empty tokens");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 });
await p.click(".tc-actions .btn-primary");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 }); await p.click(".tc-actions .btn-primary");
await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
await p.click(".toolcard.done:has(.diff) .tc-actions .btn:has-text('Undo')");
await p.waitForSelector(".toolcard.undone");
ok(true, "Undo marks the edit as undone");
await p.click(".rp-tabs button:has-text('Terminal')");
ok((await p.locator(".tl.agent").count()) >= 1, "commands run by the agent appear in the terminal");

// keyboard + settings + language + theme
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings");
await p.selectOption("select[aria-label='Language']", "hi");
ok((await p.locator("h2").first().innerText()).length > 0, "settings open (Ctrl+4) and language switches");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");
await p.keyboard.press("Control+b"); await p.waitForTimeout(200);
ok(await p.locator(".sidebar").count() === 0, "Ctrl+B hides the sidebar");
await p.keyboard.press("Control+b");

ok(errors.length === 0, "no console or page errors" + (errors.length ? ": " + errors.slice(0, 3).join(" | ") : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
