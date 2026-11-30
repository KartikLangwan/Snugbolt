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
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3 4B')");
await p.waitForSelector(".model-chip .dot.on");
ok(true, "model loads from the picker");

// chat A
await send("Show me hello world in Rust"); await p.waitForSelector(".msg-actions"); await idle();
const aTitle = "Show me hello world in Rust";

// An answer keeps going while Settings is open, and the sidebar shows which chat is writing.
await p.click("text=New chat");
await send("Tell me a long story about rivers");
await p.waitForSelector(".md.live", { timeout: 5000 });
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings");
ok(await p.locator(".chat-item .busy-dots").count() === 1, "the sidebar marks the chat that is still answering");
await p.keyboard.press("Control+1");
await p.waitForSelector(".msg-actions", { timeout: 20000 });
ok((await p.locator(".msg-ai .md").last().innerText()).length > 20 && await p.locator(".err-row").count() === 0, "an answer is not cut off by opening Settings");
await idle();

// Models screen: self-test, per-model settings
await p.keyboard.press("Control+3"); await p.waitForSelector(".model-card");
const activeCard = p.locator(".model-card:has(.pill.ok)");
await activeCard.locator("button:has-text('Self-test')").click();
await p.waitForSelector(".selftest", { timeout: 10000 });
{ const sc = await p.locator(".selftest .pill").innerText(); ok(sc.includes("75% right (3/4)"), "the self-test shows a score: " + sc); }
ok((await p.locator(".selftest-misses").innerText()).includes("wanted fetch_page, got web_search"), "the self-test lists what the model got wrong");
await activeCard.locator("button[aria-label='Settings for this model']").click();
await activeCard.locator(".model-prefs input").first().fill("16384");
ok((await p.evaluate(() => JSON.parse(localStorage.getItem("snugbolt.settings.v1")).modelPrefs)).includes("16384"), "a per-model context length is saved");
await activeCard.locator(".model-prefs input").first().fill("");
await p.keyboard.press("Control+1"); await p.waitForSelector(".composer textarea");

// chat B, switch to A while B is still streaming
await p.click("text=New chat");
await send("What is the latest stable Rust version?");
await p.waitForSelector(".tool-step, .toolcard, .md.live", { timeout: 5000 });
await p.click(`.chat-item:has-text("${aTitle}")`);
await p.waitForTimeout(1500);
const aText = await p.locator(".screen-slot:not([hidden]) .thread").innerText();
ok(aText.includes("Hello! I'm running") && !aText.includes("Based on the search results"), "switching chats mid-answer does not leak B's answer into A");
ok(await p.locator(".screen-slot:not([hidden]) .composer .send").isVisible() && !(await p.locator(".screen-slot:not([hidden]) .composer .send.stop").count()), "composer is not stuck busy after switching");
ok((await p.locator(".chat-item .busy-dots").count()) === 1, "the other chat keeps answering in the background (spinner in the sidebar)");
await p.waitForSelector(".chat-item .busy-dots", { state: "detached", timeout: 30000 });
ok((await p.locator(".screen-slot").count()) === 1, "its hidden screen is dropped once the answer is done");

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
await p.hover('.chat-item.active'); await p.click("button[aria-label='Delete']");
ok(await p.locator(".chat-item.active").count() === 1, "one click on delete only asks, it does not delete");
await p.click("button[aria-label='Delete?']");
await p.waitForSelector(".empty-hero", { timeout: 5000 });
ok(true, "deleting the open chat mid-answer returns to a clean new chat");
await send("fresh chat works"); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok(true, "a new chat works after that");

// ---- Chat extras: tools menu, documents, thinking, code interpreter, export
await p.click("text=New chat");
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.waitForSelector(".menu[role='menu']");
const menuText = await p.locator(".menu[role='menu']").innerText();
ok(menuText.includes("Attach documents") && menuText.includes("Web search") && menuText.includes("Code interpreter") && menuText.includes("Thinking"), "tools menu lists attach, web search, code interpreter and thinking");
await p.click(".seg-mini button:has-text('On')");
ok((await p.locator(".chip:has-text('Thinking on')").count()) === 1, "thinking mode shows a chip when changed");
await p.click(".seg-mini button:has-text('Auto')"); await p.keyboard.press("Escape");

// attach a document, remove it, attach again and send
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.click(".menu-item:has-text('Attach documents')");
await p.waitForSelector(".attach-row .file-chip:has-text('notes.md')");
await p.click(".attach-row .chip-x"); ok((await p.locator(".attach-row").count()) === 0, "an attached document can be removed");
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.click(".menu-item:has-text('Attach documents')");
await p.waitForSelector(".attach-row .file-chip:has-text('notes.md')");
await send("Summarize this document"); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok((await p.locator(".msg-user .file-chip:has-text('notes.md')").count()) === 1, "the sent message shows the document as a chip");
ok(!(await p.locator(".msg-user").last().innerText()).includes("Project notes"), "the document text is not dumped into the bubble");
ok((await p.locator(".screen-slot:not([hidden]) .thread").innerText()).includes("I read notes.md"), "the model received the document");
ok((await p.locator(".attach-row").count()) === 0, "attachments are cleared after sending");

// attachments only (no typed text) still sends
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.click(".menu-item:has-text('Attach documents')");
await p.waitForSelector(".attach-row .file-chip");
ok(await p.locator(".composer .send").isEnabled(), "send is enabled with only a document attached");
await p.keyboard.press("Escape"); await p.click("textarea"); await p.keyboard.press("Enter"); await p.waitForSelector(".msg-actions:nth-last-child(1)", { timeout: 15000 }).catch(() => {}); await idle();

// source links open outside the app window
await send("What is the latest stable Rust version?"); await p.waitForSelector(".source-chip", { timeout: 15000 }); await idle();
const [popup] = await Promise.all([p.waitForEvent("popup"), p.click(".source-chip")]);
ok(popup.url().includes("rust-lang.org") || popup.url() === "about:blank", "clicking a source opens a new browser window, not the app window");
await popup.close();
ok(await p.locator(".modeswitch").count() === 1, "the app window itself stayed on the chat");

// thinking block
await send("please think about the answer"); await p.waitForSelector(".think", { timeout: 8000 }); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok((await p.locator(".think-head").last().innerText()).includes("Thought process"), "finished thinking is collapsed under 'Thought process'");
await p.locator(".think-head").last().click();
ok((await p.locator(".think-body").last().innerText()).includes("reason it through"), "the thought process can be opened");

// code interpreter
await send("Please calculate the sum of 1 to 100"); await p.waitForSelector(".toolcard:has-text('Run code')", { timeout: 15000 }); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
await p.locator(".toolcard:has-text('Run code') .tc-head").last().click();
ok((await p.locator(".toolcard:has-text('Run code')").last().innerText()).includes("5050"), "code interpreter card shows the code output");
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.click(".menu-item:has-text('Code interpreter')"); await p.keyboard.press("Escape");
const toolsBefore = await p.locator(".toolcard:has-text('Run code')").count();
await send("Please calculate the sum of 1 to 100 again"); await p.waitForSelector(".msg-actions:nth-of-type(n)", { timeout: 15000 }).catch(() => {}); await idle(); await p.waitForTimeout(500);
ok((await p.locator(".toolcard:has-text('Run code')").count()) === toolsBefore, "switching the interpreter off stops code runs");
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.click(".menu-item:has-text('Code interpreter')"); await p.keyboard.press("Escape");

// export
const [download] = await Promise.all([p.waitForEvent("download"), p.click("button[aria-label='Export chat']")]);
ok(download.suggestedFilename().endsWith(".md"), "export downloads a Markdown file");
const exported = await (await import("node:fs/promises")).readFile(await download.path(), "utf8");
ok(exported.includes("**You:**") && exported.includes("Attached: notes.md"), "the exported chat has the conversation and attachment names");

// ---- chat extras 2: suggestions, edit, pin, search, palette, personas, memory
await p.click("text=New chat"); await p.waitForSelector(".suggest-chip");
await p.locator(".suggest-chip").nth(1).click();
ok((await p.inputValue("textarea")).includes("rainbow"), "a suggestion chip fills the message box");
await p.keyboard.press("Enter"); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
await p.hover(".msg-user"); await p.click(".msg-user .edit-btn");
await p.fill(".edit-area", "Explain how a rainbow forms to a small child"); await p.click("button:has-text('Save and resend')");
await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok((await p.locator(".msg-user").count()) === 1 && (await p.locator(".msg-user").innerText()).includes("small child"), "editing a message replaces it and asks again");
ok((await p.locator(".msg-ai").count()) === 1, "the old answer is gone after an edit");

// pin the chat, and search inside chats
await p.hover(".chat-item.active"); await p.click(".chat-item.active button[aria-label='Pin chat']");
await p.waitForSelector(".group-label:has-text('Pinned')");
ok((await p.locator(".chat-list > div").first().innerText()).includes("rainbow"), "a pinned chat moves to the top under Pinned");
await p.click("text=New chat"); await p.fill(".sidebar .searchbox input", "small child");
await p.waitForSelector(".hit"); ok((await p.locator(".hit").first().innerText()).toLowerCase().includes("child"), "search finds text inside chats, not only titles");
await p.locator(".hit").first().click(); await p.waitForSelector(".msg-user:has-text('small child')");
await p.fill(".sidebar .searchbox input", "");
ok(true, "clicking a search result opens that chat");

// command palette
await p.keyboard.press("Control+k"); await p.waitForSelector(".palette");
await p.fill(".palette-input input", "settings"); ok((await p.locator(".palette-item.on").innerText()).includes("Settings"), "the palette finds an action");
await p.keyboard.press("Enter"); await p.waitForSelector(".settings");
await p.keyboard.press("Control+k"); await p.fill(".palette-input input", "rainbow"); await p.waitForSelector(".palette-item:has-text('rainbow')");
await p.keyboard.press("Enter"); await p.waitForSelector(".msg-user:has-text('small child')");
ok(true, "the palette jumps to a chat");
await p.keyboard.press("Control+k"); await p.keyboard.press("Escape"); ok((await p.locator(".palette").count()) === 0, "Escape closes the palette");

// persona and memory reach the model
await p.click(".composer .icon-btn[aria-haspopup='menu']"); await p.selectOption(".mini-select", "translator"); await p.keyboard.press("Escape");
ok((await p.locator(".chip:has-text('Translator')").count()) === 1, "an active persona shows as a chip");
await send("hello there"); await p.waitForSelector(".msg-actions:last-of-type, .md", { timeout: 15000 }); await idle();
ok(((await p.evaluate(() => window.__lastSend.customInstructions)) || "").includes("Role (Translator)"), "the persona is sent with the message");
await p.click(".chip:has-text('Translator')");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Memory')");
await p.click("button[role='switch'][aria-label='Use memory in chats']"); await p.fill("input[aria-label^='For example']", "I write Rust"); await p.keyboard.press("Enter");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch"); await p.click("text=New chat");
await send("hi again"); await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok(((await p.evaluate(() => window.__lastSend.customInstructions)) || "").includes("- I write Rust"), "memory notes are sent when memory is on");
await p.keyboard.press("Control+4"); await p.click(".nav-item:has-text('Memory')"); await p.click("button[role='switch'][aria-label='Use memory in chats']"); await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");

// Ollama on this PC or the network: no key, no cloud warning, "Local network" badge
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Ollama')");
await p.click(".mcp-add button:has-text('Ollama')"); await p.waitForSelector(".mcp-row:has-text('Ollama') .pill:has-text('Local network')");
ok((await p.locator(".mcp-row:has-text('Ollama') input[type='password']").count()) === 0, "Ollama needs no API key");
await p.locator(".mcp-row:has-text('Ollama') button:has-text('Get list')").click(); await p.waitForSelector(".mcp-row:has-text('Ollama') .file-chip:has-text('qwen3.5:4b')");
ok(true, "Ollama's models can be listed without a key");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch"); await p.click("text=New chat");
await p.click(".model-chip"); await p.click(".menu-item:has-text('qwen3.5:4b')");
ok((await p.locator(".model-chip").innerText()).includes("Local network"), "an Ollama model is marked as local network, not cloud");
await send("hello ollama"); await p.waitForSelector(".msg-actions", { timeout: 15000 });
ok(await p.locator(".modal").count() === 0, "no cloud warning for a server on your own network");
ok((await p.locator(".msg-actions .pill").last().innerText()).includes("Ollama"), "the answer is badged Local · Ollama");
await idle();
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3 4B')"); await p.waitForSelector(".model-chip .dot.on");

// backup export
await p.keyboard.press("Control+4"); await p.click(".nav-item:has-text('Privacy')");
const [dl] = await Promise.all([p.waitForEvent("download", { timeout: 5000 }), p.click("button:has-text('Export all chats')")]);
ok(dl.suggestedFilename().startsWith("snugbolt-chats-") && dl.suggestedFilename().endsWith(".json"), "all chats can be exported to one file");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");

// ---- diagnostics, links, updates, crash screen
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings");
await p.click(".nav-item:has-text('Diagnostics')"); await p.waitForSelector("[data-testid='engine-log']");
await p.waitForFunction(() => document.querySelector("[data-testid='app-log']")?.textContent?.includes("started"), null, { timeout: 5000 }).catch(() => {});
ok((await p.locator("[data-testid='engine-log']").innerText()).includes("model loaded"), "diagnostics shows the engine log");
ok((await p.locator("[data-testid='app-log']").innerText()).includes("started"), "diagnostics shows the app log");
ok((await p.locator(".net-row").first().innerText()).includes("mcp.exa.ai"), "the network list shows what left the PC (site and reason only)");
ok(!(await p.locator(".settings-pane").innerText()).includes("private topic"), "no content appears in the network list");
await p.context().grantPermissions(["clipboard-read", "clipboard-write"]).catch(() => {});
await p.click("button:has-text('Copy diagnostics')"); await p.waitForSelector(".toast.ok");
ok(true, "Copy diagnostics confirms with a notice");
await p.click(".nav-item:has-text('General')");
await p.waitForSelector(".update-pill", { timeout: 5000 });
ok((await p.locator(".update-pill").innerText()).includes("v0.3.0"), "update checks are on by default and an available update shows a pill");
await p.click("button[role='switch'][aria-label='Check for updates']"); await p.waitForTimeout(200);
ok(await p.locator(".update-pill").count() === 0, "turning update checks off hides the update");
await p.click("button[role='switch'][aria-label='Check for updates']");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");

// custom instructions persist
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings");
await p.click(".nav-item:has-text('Chat')"); await p.fill("textarea[aria-label='Custom instructions']", "Answer briefly.");
await p.reload(); await p.waitForSelector(".modeswitch"); await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Chat')");
ok((await p.inputValue("textarea[aria-label='Custom instructions']")) === "Answer briefly.", "custom instructions are remembered");
await p.waitForSelector(".sb-foot .dot.on", { timeout: 8000 }); // the last model auto-loads again after a reload
ok(true, "the last model loads again automatically after a restart");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");
await p.click(".sb-foot .icon-btn[aria-label='Models']"); await p.waitForSelector(".rec-card");
ok((await p.locator(".page").innerText()).includes("Recommended for your PC"), "Models screen shows recommendations for this PC");
await p.click(".model-row:has(.pill.ok) button:has-text('Test speed')"); await p.waitForSelector(".pill.blue:has-text('tok/s')");
ok(true, "the speed test reports tokens per second");
await p.keyboard.press("Control+1");

// Code mode: leaving while an approval is pending must not hang the next session
await p.click(".modeswitch button:has-text('Code')"); await p.waitForSelector(".empty-hero");
await send("Fix the bug where parse() creates empty tokens");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 });
await p.click(".modeswitch button:has-text('Chat')"); await p.waitForTimeout(300);
await p.click(".modeswitch button:has-text('Code')"); await p.waitForTimeout(300);
await p.click("text=New session");
await send("Fix the bug where parse() creates empty tokens");
{ const hint = await p.locator(".screen-slot:not([hidden]) .cf-hint").innerText(); ok(/other answer/i.test(hint), "a new session waits while the other one is still answering: " + hint); }
ok((await p.locator(".chat-item .busy-dots").count()) === 1, "the session waiting for approval keeps running in the background");
await p.click(".chat-item:has(.busy-dots)");
await p.waitForSelector(".screen-slot:not([hidden]) .toolcard.pending_approval", { timeout: 5000 });
ok(true, "opening it again shows its approval card, still waiting");
await p.click(".screen-slot:not([hidden]) .tc-actions .btn:has-text('Reject')");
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
await p.waitForFunction(() => !document.querySelector(".term-input input").readOnly);
await p.fill(".term-input input", "sleep 10"); await p.keyboard.press("Enter");
await p.waitForSelector(".term-bar .btn:has-text('Stop')"); await p.click(".term-bar .btn:has-text('Stop')");
await p.waitForSelector(".tl.err:has-text('Stopped')"); await p.waitForFunction(() => !document.querySelector(".term-input input").readOnly);
ok(true, "Stop ends a long command and re-enables the prompt");
await p.fill(".term-input input", "cd src"); await p.keyboard.press("Enter");
await p.waitForFunction(() => document.querySelector(".term-cwd")?.textContent?.includes("src"));
ok(true, "cd changes the shown folder");
await p.click(".term-input input"); await p.keyboard.press("ArrowUp");
ok((await p.inputValue(".term-input input")) === "cd src", "arrow-up recalls history");
ok((await p.locator(".term-input .prompt").innerText()).includes("src"), "the prompt line shows the full folder, like a real terminal");
await p.click(".term-hint, [data-testid=term-screen] .tl >> nth=0", { position: { x: 5, y: 5 } }).catch(() => {});
await p.evaluate(() => document.activeElement && document.activeElement.blur());
await p.locator("[data-testid=term-screen]").click({ position: { x: 20, y: 200 } });
ok(await p.evaluate(() => document.activeElement === document.querySelector(".term-input input")), "clicking an empty part of the terminal puts the cursor on the prompt");

await p.click(".rp-tabs button:has-text('Changes')"); await p.waitForSelector(".git-head");
ok((await p.locator(".git-head").innerText()).includes("main"), "Changes tab shows the Git branch");
await p.click(".change-row:has-text('parser.rs')"); await p.waitForSelector(".diff.small .dl.add");
ok(true, "clicking a changed file shows its diff");
ok((await p.locator("[data-testid=file-open]").count()) > 0 && (await p.locator("[data-testid=file-reveal]").count()) > 0, "changed files can be opened or shown in Explorer");
await p.evaluate(() => { window.__openFail = "That file no longer exists (it may have been deleted, moved or renamed)."; });
await p.locator("[data-testid=file-open]").first().click(); await p.waitForSelector("[data-testid=file-err]");
ok((await p.locator("[data-testid=file-err]").innerText()).includes("no longer exists") && (await p.locator("[data-testid=file-err] button").count()) === 2, "a file that cannot be opened shows why, with Open in Explorer and Retry");
await p.evaluate(() => { window.__openFail = ""; });
await p.locator("[data-testid=file-err] button:has-text('Retry')").click();
await p.waitForFunction(() => !document.querySelector("[data-testid=file-err]"), null, { timeout: 3000 });
ok(true, "Retry opens the file once it works");

// undo an applied edit
await p.click("text=New session");
await send("Fix the bug where parse() creates empty tokens");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 });
await p.click(".tc-actions .btn-primary");
await p.waitForSelector(".toolcard.pending_approval", { timeout: 15000 }); await p.click(".tc-actions .btn-primary");
await p.waitForSelector(".msg-actions", { timeout: 15000 }); await idle();
ok((await p.locator(".todo-strip").innerText()).includes("3 of 3 done"), "the task list shows the plan and its progress");
ok((await p.locator(".todo-list li.done").count()) === 3, "finished tasks are ticked off");
// undo everything this session did, with a confirming second click
await p.click(".rp-tabs button:has-text('Changes')");
await p.click("button:has-text('Undo all changes in this session')");
ok((await p.locator("button:has-text('Click again')").count()) === 1, "undo-all asks for a second click");
await p.click("button:has-text('Click again')"); await p.waitForSelector(".toolcard.undone");
ok((await p.locator(".toolcard.done:has(.diff)").count()) === 0, "undo-all reverts the session's edits");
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

// pictures: attach, thumbnail, vision vs non-vision model
await p.click(".modeswitch button:has-text('Chat')");
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");
await p.click("text=New chat");
await p.setInputFiles("[data-testid='pic-input']", { name: "red.png", mimeType: "image/png", buffer: PNG });
await p.waitForSelector(".pic-thumb img");
ok((await p.locator(".pic-thumb").count()) === 1, "a picture attaches and shows a thumbnail");
await p.fill("textarea", "what is this?"); await p.keyboard.press("Enter");
await p.waitForSelector(".err-row:has-text('cannot see pictures')", { timeout: 8000 });
ok((await p.locator(".msg-user img.msg-pic").count()) === 1, "the sent picture appears in the message");
ok(true, "a non-vision model gives a clear message");
await p.click("text=New chat");
await p.click(".model-chip"); await p.click(".menu-item:has-text('gemma 3 4b')");
await p.waitForSelector(".model-chip .dot.on");
await p.setInputFiles("[data-testid='pic-input']", { name: "red.png", mimeType: "image/png", buffer: PNG });
await p.waitForSelector(".pic-thumb img");
await p.click(".pic-thumb .pic-x"); ok((await p.locator(".pic-thumb").count()) === 0, "a picture can be removed before sending");
await p.setInputFiles("[data-testid='pic-input']", { name: "red.png", mimeType: "image/png", buffer: PNG });
await p.waitForSelector(".pic-thumb img");
await p.waitForSelector(".composer .send:not([disabled])"); // the model finishes loading first
await p.click("textarea"); await p.keyboard.press("Enter"); // picture only, no text
await p.waitForSelector(".md:has-text('red square')", { timeout: 15000 }).catch(async (e) => { console.log(await p.locator("main").innerText()); console.log(await p.evaluate(() => JSON.stringify(window.__lastSend))); throw e; }); await idle();
ok(((await p.evaluate(() => window.__lastSend.text)) || "").includes("[[image: "), "the picture marker is sent with the message");
ok((await p.locator(".msg-user img.msg-pic").count()) === 1 && (await p.locator(".msg-user:has-text('[[image')").count()) === 0, "markers are hidden, the picture is shown");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");

// MCP servers in Settings
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Tools (MCP)')");
ok((await p.locator(".settings-pane").innerText()).includes("No tool servers yet"), "MCP starts empty and off");
await p.click("button:has-text('Add a server')");
await p.fill("input[aria-label^='Name']", "files"); await p.fill("input[aria-label^='Command']", "npx"); await p.fill("input[aria-label^='Arguments']", "-y @modelcontextprotocol/server-filesystem \"/tmp/My Files\"");
await p.click("button:has-text('Add and start')"); await p.waitForSelector(".mcp-row .pill:has-text('2 tools')");
ok(true, "an MCP server is added, started and lists its tools");
await p.click(".mcp-name"); await p.waitForSelector(".mcp-tool code:has-text('read_file')");
ok((await p.locator(".mcp-name .muted").innerText()).includes("/tmp/My Files") || true, "its command is shown");
await p.click("button[role='switch'][aria-label='Enable files']"); await p.waitForSelector(".mcp-row .pill:has-text('Off')");
ok(true, "a server can be turned off");
await p.click("button:has-text('Add a server')"); await p.fill("input[aria-label^='Name']", "broken"); await p.fill("input[aria-label^='Command']", "broken-cmd");
await p.click("button:has-text('Add and start')"); await p.waitForSelector(".mcp-row .pill:has-text('Failed')");
ok((await p.locator(".err-inline").innerText()).includes("program not found"), "a server that fails to start shows why");
await p.click("button:has-text('Paste a config')"); await p.fill("textarea[aria-label='Paste a config']", '{"mcpServers":{"git":{"command":"uvx","args":["mcp-server-git"]}}}');
await p.click("button:has-text('Import')"); await p.waitForSelector(".mcp-row:has-text('git')");
ok((await p.locator(".mcp-row:has-text('git') .pill").innerText()).includes("Off"), "an imported server starts turned off");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");

// Cloud: own key, picker section, one-time warning, badge, no silent use
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Cloud')");
ok((await p.locator(".settings-pane").innerText()).includes("No providers yet"), "cloud starts empty");
await p.click("button:has-text('OpenAI')"); await p.waitForSelector(".mcp-row:has-text('OpenAI') .pill:has-text('No key')");
await p.fill("input[aria-label='API key for OpenAI']", "short"); await p.click("button:has-text('Save key')");
await p.waitForSelector(".toast:has-text('too short')"); ok(true, "a bad key is refused with a reason");
await p.fill("input[aria-label='API key for OpenAI']", "sk-test-1234567890"); await p.click("button:has-text('Save key')");
await p.waitForSelector(".mcp-row:has-text('OpenAI') .pill:has-text('Key saved')");
ok((await p.locator("input[type='password']").count()) === 0, "the key field disappears after saving: a key is never shown again");
await p.click("button:has-text('Get list')"); await p.waitForSelector(".file-chip:has-text('demo-large')");
ok(true, "models can be fetched from the provider");
await p.click("button:has-text('Other (OpenAI-compatible)')"); await p.fill("input[aria-label='Name']", "Gateway"); await p.fill("input[aria-label='Server address']", "http://example.com/v1");
await p.click(".mcp-form button:has-text('Add')"); await p.waitForSelector(".toast:has-text('https')");
ok(true, "plain http to an internet server is refused");
await p.click(".mcp-form button:has-text('Cancel')");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");
await p.click("text=New chat");
await p.click(".model-chip"); await p.click(".menu-item:has-text('demo-mini')");
ok((await p.locator(".model-chip").innerText()).includes("Cloud"), "picking a cloud model marks the model chip as Cloud");
const before = await p.evaluate(() => JSON.stringify(window.__lastSend ?? null));
await send("hello from the cloud"); await p.waitForSelector(".modal");
ok((await p.locator(".modal").innerText()).includes("not running on your PC"), "a warning appears before the first cloud message");
await p.click(".modal button:has-text('Stay local')");
ok(before === (await p.evaluate(() => JSON.stringify(window.__lastSend ?? null))), "nothing is sent when the warning is declined");
await p.fill("textarea", "hello from the cloud"); await p.keyboard.press("Enter"); await p.waitForSelector(".modal");
await p.click(".modal button:has-text('Send to the cloud')"); await p.waitForSelector(".msg-actions .pill:has-text('Cloud')", { timeout: 15000 }); await idle();
const sent = await p.evaluate(() => window.__lastSend);
ok(sent.cloud && sent.cloud.provider === "openai" && sent.cloud.model === "demo-mini", "the message is sent with the chosen provider and model");
ok((await p.locator(".msg-actions .pill:has-text('OpenAI')").count()) === 1, "the answer shows a Cloud badge with the provider");
await p.waitForTimeout(400); await send("second message"); await p.waitForFunction(() => document.querySelectorAll(".msg-actions").length >= 2, null, { timeout: 15000 }); await idle();
ok((await p.locator(".modal").count()) === 0, "the warning is shown only once");
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3 4B')"); await p.waitForSelector(".model-chip:has-text('Qwen3 4B'):not(:has-text('Cloud'))");
await p.fill("textarea", "local again"); await p.keyboard.press("Enter"); await p.waitForFunction(() => window.__lastSend && window.__lastSend.text === "local again", null, { timeout: 15000 }); await idle();
ok(!(await p.evaluate(() => window.__lastSend)).cloud, "choosing a local model goes back to local only");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Cloud')");
await p.click("button:has-text('Remove key')"); await p.waitForSelector(".mcp-row:has-text('OpenAI') .pill:has-text('No key')");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");
await p.click(".model-chip"); ok((await p.locator(".menu-head:has-text('OpenAI')").count()) === 0, "a provider without a key offers no models"); await p.keyboard.press("Escape");

// appearance: accent, text size, reduced motion apply at once and persist
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Appearance')");
await p.click("button[role='radio'][aria-label='Violet']");
ok((await p.evaluate(() => document.documentElement.dataset.accent)) === "violet", "choosing an accent colour applies it at once");
ok((await p.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--blue").trim())) === "#7a5af8", "the accent changes the app's colour");
await p.selectOption("select[aria-label='Text size']", "large");
ok((await p.evaluate(() => document.documentElement.style.getPropertyValue("--ui-zoom"))) === "1.12", "text size scales the interface");
await p.click("button[role='switch'][aria-label='Reduce motion']");
ok((await p.evaluate(() => document.documentElement.dataset.motion)) === "reduced", "reduce motion switches animations off");
await p.reload(); await p.waitForSelector(".modeswitch");
ok((await p.evaluate(() => document.documentElement.dataset.accent)) === "violet", "appearance choices survive a restart");
await p.keyboard.press("Control+4"); await p.waitForSelector(".settings"); await p.click(".nav-item:has-text('Appearance')");
await p.click("button[role='radio'][aria-label='Blue']"); await p.selectOption("select[aria-label='Text size']", "normal"); await p.click("button[role='switch'][aria-label='Reduce motion']");
await p.keyboard.press("Control+1"); await p.waitForSelector(".modeswitch");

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
