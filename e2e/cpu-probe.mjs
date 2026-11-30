// Measures the desktop window's own CPU use (WebKit web process): idle, while answering, and while answering with animations off.
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { execSync } from "node:child_process";
const { remote } = createRequire(import.meta.url)("webdriverio");
const b = await remote({ hostname: "127.0.0.1", port: 4444, logLevel: "error", capabilities: { "wdio:enforceWebDriverClassic": true, browserName: "wry", "tauri:options": { application: new URL("../target/debug/snugbolt", import.meta.url).pathname } } });
const pid = () => execSync("pgrep -x WebKitWebProces | tail -1").toString().trim();
const ticks = (p) => { const f = readFileSync(`/proc/${p}/stat`, "utf8").split(") ")[1].split(" "); return Number(f[11]) + Number(f[12]); };
const measure = async (label, secs = 6) => { const p = pid(); const a = ticks(p); await b.pause(secs * 1000); console.log(`${label}: ${Math.round((ticks(p) - a) / secs)}% of one core`); };
await b.pause(6000);
await measure("idle, no model");
await (await b.$(".model-chip")).click(); await (await b.$("//button[contains(@class,'menu-item')][.//*[contains(text(),'0.8B')]]")).click();
await b.waitUntil(async () => (await b.execute(() => document.querySelector(".model-chip")?.textContent ?? "")).includes("0.8B") && (await b.$$(".model-chip .dot.on")).length > 0, { timeout: 120000, interval: 1000 });
await b.pause(3000);
await measure("idle, model loaded");
const ask = async () => { const ta = await b.$("textarea"); await ta.setValue("Write a 900 word story about a lighthouse keeper."); await b.keys("Enter"); await b.pause(8000); };
await ask(); await measure("answering");
if (process.env.EACH) for (const [name, css] of [["orb", ".orb{animation:none!important}"], ["shimmer", ".shimmer{animation:none!important}"], ["spin", ".spin{animation:none!important}"], ["cursor", ".md.live *::after{animation:none!important}"], ["toolcard", ".toolcard *{animation:none!important}"]]) {
  await b.execute((c) => { const s = document.createElement("style"); s.id = "one"; s.textContent = c; document.head.appendChild(s); }, css);
  await measure("answering, without " + name, 5);
  await b.execute(() => document.getElementById("one")?.remove());
}
await b.execute(() => { const s = document.createElement("style"); s.id = "noanim"; s.textContent = "*,*::before,*::after{animation:none!important;transition:none!important}"; document.head.appendChild(s); });
await measure("answering, animations off");
await b.execute(() => document.getElementById("noanim")?.remove());
await measure("answering, animations on again");
await (await b.$(".composer .send.stop")).click().catch(() => {});
await b.pause(2000); await measure("idle after answer");
await b.deleteSession();
