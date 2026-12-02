// Real app: the model opens a page with the AI browser; the Browser tab must show it.
// Needs tauri-driver started with SNUGBOLT_BROWSER (a Chrome/Chromium), SNUGBOLT_BROWSER_ALLOW_LOCAL=1 and a page on 127.0.0.1:8765.
import { createRequire } from "node:module";
const { remote } = createRequire(import.meta.url)("webdriverio");
const b = await remote({ hostname: "127.0.0.1", port: 4444, logLevel: "error", capabilities: { "wdio:enforceWebDriverClassic": true, browserName: "wry", "tauri:options": { application: new URL("../target/debug/snugbolt", import.meta.url).pathname } } });
const $ = (s) => b.$(s);
const exists = async (s) => (await b.$$(s)).length > 0;
const dom = (f) => b.execute(f);
await b.pause(6000);
await (await $(".model-chip")).click();
await (await $("//button[contains(@class,'menu-item')][.//*[contains(text(),'4B')]]")).click();
await b.waitUntil(async () => (await dom(() => document.querySelector(".model-chip")?.textContent ?? "")).includes("4B") && (await exists(".model-chip .dot.on")), { timeout: 200000, interval: 1000 });
await (await $(".composer .icon-btn[aria-haspopup='menu']")).click();
await b.pause(300);
const on = await dom(() => document.querySelector("[data-testid=menu-browser]")?.getAttribute("aria-checked"));
if (on !== "true") await (await $("[data-testid=menu-browser]")).click();
await b.keys("Escape");
console.log("panel before:", JSON.stringify(await dom(() => ({ rp: !!document.querySelector(".rp-wrap"), win: window.innerWidth }))));
const ta = await $("textarea");
await ta.setValue("Use the browser: open http://127.0.0.1:8765/ and then open http://127.0.0.1:8765/prices.html in a new tab. Tell me what the Orion kettle costs.");
await b.keys("Enter");
for (let i = 0; i < 200; i++) {
  await b.pause(3000);
  const st = await dom(() => ({
    rp: !!document.querySelector(".rp-wrap"), drawer: !!document.querySelector(".rp-wrap.drawer"), bp: !!document.querySelector("[data-testid=browser-panel]"),
    img: (document.querySelector(".bp img")?.getAttribute("src") ?? "").slice(0, 30), nat: document.querySelector(".bp img")?.naturalWidth, shown: document.querySelector(".bp img")?.clientWidth, addr: document.querySelector(".bp input")?.value,
    cards: [...document.querySelectorAll(".toolcard")].map((c) => c.className.replace("toolcard ", "") + ":" + (c.textContent ?? "").slice(0, 40)),
    tabs: [...document.querySelectorAll("[data-testid=browser-tab]")].map((x) => x.textContent), approve: !!document.querySelector(".tc-actions button"), busy: !!document.querySelector(".composer .send.stop"),
  }));
  console.log(JSON.stringify(st));
  if (st.approve) await (await $(".tc-actions button")).click();
  if (!st.busy && i > 2) break;
}
await b.saveScreenshot("/tmp/claude-0/browser-probe.png");
await b.deleteSession();
