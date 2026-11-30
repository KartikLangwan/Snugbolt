// Browser end-to-end test: Code mode projects (sessions live in one project, quick switch, delete with history),
// a session that keeps answering in the background, and the side panel as a drawer in a narrow window.
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const URL = process.env.URL ?? "http://localhost:4173";
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1360, height: 900 } });
const errors = [];
p.on("pageerror", (e) => errors.push(String(e))); p.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
const V = ".screen-slot:not([hidden]) ";
const send = async (text) => { await p.fill(V + ".composer textarea", text); await p.keyboard.press("Enter"); };
const idle = () => p.waitForSelector(V + ".composer .send:not(.stop)", { timeout: 30000 });
// The demo backend's Code task always asks to approve an edit: reject it so the session finishes.
const finish = async () => { await p.waitForSelector(V + ".toolcard.pending_approval", { timeout: 15000 }); await p.click(V + ".tc-actions .btn:has-text('Reject')"); await idle(); };
const projectOf = (title) => p.locator(`.proj:has(.chat-item:has-text("${title}")) .proj-row .t`).first().innerText();

await p.goto(URL); await p.waitForSelector(".empty-hero");
await p.click(".model-chip"); await p.click(".menu-item:has-text('Qwen3 4B')"); await p.waitForSelector(".model-chip .dot.on");
await p.click(".modeswitch button:has-text('Code')"); await p.waitForSelector("[data-testid=projects]");

// The sidebar lists projects; the message box shows the one this session works in.
ok((await p.locator("[data-testid=project-row]").count()) === 1, "Code mode lists the added project in the sidebar");
ok((await p.locator("[data-testid=project-chip]").innerText()).includes("snugbolt-demo"), "the project chip next to the message box names the project");
ok((await p.locator(".main-top .mt-project").innerText()).includes("snugbolt-demo"), "the top bar shows the project too");
ok((await p.locator(".folder-chip").count()) === 0, "the old row of folder chips is gone");

// A session is created in its project.
await send("Fix the empty token bug in the parser"); await finish();
ok((await projectOf("Fix the empty token")) === "snugbolt-demo", "the new session is listed under its project");

// Add a second project: it becomes active and starts a new session there.
await p.evaluate(() => { window.__pickFolder = "/home/you/projects/website"; });
await p.click("[data-testid=sb-add-project]");
await p.waitForSelector("[data-testid=project-row]:has-text('website')");
ok((await p.locator("[data-testid=project-chip]").innerText()).includes("website"), "an added project is selected at once");
ok(await p.locator(V + ".empty-hero").isVisible(), "and a new session starts in it");
ok((await p.locator(V + ".rp-wrap .tree-root, " + V + ".rp-wrap").innerText()).includes("website"), "the Files panel shows the new project");
await send("Explain what this project does"); await finish();
ok((await projectOf("Explain what this project")) === "website", "a session started there belongs to the new project");

// Opening an older session selects its project again.
await p.click(".chat-item:has-text('Fix the empty token')");
ok((await p.locator("[data-testid=project-chip]").innerText()).includes("snugbolt-demo"), "opening a session switches to its project");
ok((await p.locator(".proj.on .proj-row .t").innerText()) === "snugbolt-demo", "and the sidebar highlights that project");

// Quick switch from the chip: in a session with messages it starts a new session in the other project.
await p.click("[data-testid=project-chip]");
ok((await p.locator(".project-row:has-text('website') .pill").innerText()).includes("New session"), "the menu says that picking another project starts a new session");
await p.click(".project-row:has-text('website') .pr-main");
ok(await p.locator(V + ".empty-hero").isVisible() && (await p.locator("[data-testid=project-chip]").innerText()).includes("website"), "picking it opens a new session in that project");

// Clicking a project in the sidebar selects it (new session there).
await p.click("[data-testid=project-row]:has-text('snugbolt-demo')");
ok((await p.locator("[data-testid=project-chip]").innerText()).includes("snugbolt-demo"), "clicking a project in the sidebar selects it");

// Folding a project hides its sessions.
await p.click("[data-testid=project-row]:has-text('website') .proj-fold");
ok((await p.locator(".chat-item:has-text('Explain what this project')").count()) === 0, "a project can be folded to hide its sessions");
await p.click("[data-testid=project-row]:has-text('website') .proj-fold");

// Searching filters sessions inside the projects.
await p.fill(".searchbox input", "Explain");
ok((await p.locator(".chat-list .chat-item").count()) === 1, "searching shows only matching sessions");
await p.fill(".searchbox input", "");

// A session that is waiting for approval keeps running when another session is opened.
await p.click("text=New session"); await send("Fix the bug where parse() creates empty tokens");
await p.waitForSelector(V + ".toolcard.pending_approval", { timeout: 15000 });
await p.click(".chat-item:has-text('Explain what this project')");
ok((await p.locator(".chat-item .busy-dots").count()) === 1, "the waiting session shows a spinner in the sidebar");
await p.click(".chat-item:has(.busy-dots)");
await p.waitForSelector(V + ".toolcard.pending_approval", { timeout: 5000 });
ok(true, "coming back shows the approval card, still waiting");
for (let i = 0; i < 5 && (await p.locator(V + ".composer .send.stop").count()); i++) { // approve each step (edit, then running the tests)
  if (await p.locator(V + ".tc-actions button:has-text('Approve')").count()) await p.click(V + ".tc-actions button:has-text('Approve') >> nth=0");
  await p.waitForTimeout(1500);
}
await idle();
ok((await p.locator(V + ".toolcard.done").count()) >= 1, "approving it there works and the answer finishes");

// Delete a project: Cancel keeps everything, OK deletes it and its sessions.
const sessionsBefore = await p.locator(".proj:has([data-testid=project-row]:has-text('website')) .chat-item").count();
await p.hover("[data-testid=project-row]:has-text('website')");
await p.click("[data-testid=project-row]:has-text('website') [data-testid=project-delete]");
const ask = await p.locator(".confirm-dialog, [role=alertdialog], .modal").first().innerText();
ok(ask.includes("website") && ask.includes(String(sessionsBefore)) && /not touched/i.test(ask), "deleting a project asks first and says how many sessions go and that files stay: " + ask.replace(/\s+/g, " ").slice(0, 120));
await p.click("button:has-text('Cancel')");
ok((await p.locator("[data-testid=project-row]:has-text('website')").count()) === 1, "Cancel keeps the project");
await p.hover("[data-testid=project-row]:has-text('website')");
await p.click("[data-testid=project-row]:has-text('website') [data-testid=project-delete]");
await p.click("button:has-text('Delete project')");
await p.waitForSelector("[data-testid=project-row]:has-text('website')", { state: "detached" });
ok((await p.locator(".chat-item:has-text('Explain what this project')").count()) === 0, "deleting the project deletes its sessions too");
ok((await p.locator("[data-testid=project-row]").count()) === 1, "the other project stays");

// Narrow window: the side panel is a drawer over the chat, the chat keeps its width.
await p.setViewportSize({ width: 860, height: 700 }); await p.waitForTimeout(300);
ok((await p.locator(V + ".rp-wrap").count()) === 0, "in a narrow window the side panel starts closed");
await p.click(V + "[data-testid=panel-toggle]");
ok((await p.locator(V + ".rp-wrap.drawer").count()) === 1, "the panel button opens it as a drawer");
{ const w = await p.locator(V + ".chat-main").evaluate((e) => e.getBoundingClientRect().width); ok(w > 500, `the chat keeps its width under the drawer (${Math.round(w)} px)`); }
await p.click(V + ".drawer-backdrop", { position: { x: 20, y: 300 } });
ok((await p.locator(V + ".rp-wrap").count()) === 0, "clicking beside the drawer closes it");

ok(errors.length === 0, "no page errors" + (errors.length ? ": " + errors.slice(0, 3).join(" | ") : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
