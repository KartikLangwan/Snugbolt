// The desktop window has a strict security policy (tauri.conf.json). The browser preview has none, so problems that only
// appear under it (like pictures decoded through blob: URLs) were invisible. This runs the app with the same policy.
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
const { chromium } = createRequire(import.meta.url)("playwright");
const BASE = process.env.URL ?? "http://localhost:4173";
const csp = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
let failures = 0;
const ok = (c, m) => { console.log((c ? "PASS " : "FAIL ") + m); if (!c) failures++; };
const b = await chromium.launch();
const ctx = await b.newContext({ viewport: { width: 1360, height: 840 } });
const p = await ctx.newPage();
const violations = [];
p.on("console", (m) => { if (/Content Security Policy|Refused to/i.test(m.text())) violations.push(m.text()); });
await p.route("**/*", async (route) => {
  const r = await route.fetch();
  await route.fulfill({ response: r, headers: { ...r.headers(), "content-security-policy": csp } });
});
await p.goto(BASE); await p.waitForSelector(".empty-hero");
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");
await p.setInputFiles("[data-testid='pic-input']", { name: "red.png", mimeType: "image/png", buffer: PNG });
await p.waitForSelector(".pic-thumb img", { timeout: 8000 }).catch(() => {});
ok((await p.locator(".pic-thumb img").count()) === 1, "under the desktop security policy a picture still attaches and shows a thumbnail");
ok(violations.length === 0, "no security-policy violations" + (violations.length ? ": " + violations[0] : ""));
await b.close();
console.log(failures ? `\n${failures} FAILED` : "\nALL PASSED");
process.exit(failures ? 1 : 0);
