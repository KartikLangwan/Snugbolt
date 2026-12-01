import { useCallback, useEffect, useRef, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { setSetting, useSettings } from "../lib/settings";
import { cleanError, toast } from "../lib/toast";
import type { BrowserAction, BrowserState } from "../lib/types";
import { useT } from "../lib/useT";

/** The browser the AI drives, shown beside the chat: the page as a picture that follows every action, an address bar, and
 *  Back / Reload / Open in my browser / Close. It is the PC's own Edge or Chrome with an empty profile (no logins). */
export function BrowserPanel({ active, tick = 0 }: { active: boolean; tick?: number }) {
  const t = useT();
  const s = useSettings();
  const [st, setSt] = useState<BrowserState | null>(null);
  const [shot, setShot] = useState<string | null>(null);
  const [addr, setAddr] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const editing = useRef(false);
  const [typing, setTyping] = useState(false);
  const view = useRef<HTMLDivElement>(null);
  const img = useRef<HTMLImageElement>(null);
  // The page is laid out a little wider than the panel (x1.4) and the picture shrunk to fit: readable text, the page's own
  // layout for that width, and every click lands where it was made.
  const SCALE = 1.4;
  useEffect(() => {
    const el = view.current;
    if (!el || !st?.running) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const send = () => { const r = el.getBoundingClientRect(); if (r.width > 50) void backend.browserView(r.width * SCALE, Math.max(300, r.height * SCALE)).then(() => setTimeout(() => void poll(), 250)).catch(() => {}); };
    send();
    const ro = new ResizeObserver(() => { clearTimeout(timer); timer = setTimeout(send, 300); });
    ro.observe(el);
    return () => { ro.disconnect(); clearTimeout(timer); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [st?.running]);
  /** Page pixels under the mouse. */
  const at = (e: React.MouseEvent<HTMLImageElement>) => { const im = e.currentTarget; const k = im.naturalWidth / im.clientWidth || 1; return { x: e.nativeEvent.offsetX * k, y: e.nativeEvent.offsetY * k }; };
  const input = (a: Parameters<typeof backend.browserInput>[0], refresh = 150) => { void backend.browserInput(a).then(() => setTimeout(() => void poll(), refresh)).catch((er) => setErr(cleanError(er))); };

  const [shotErr, setShotErr] = useState("");
  // The AI's last action: shown for a few seconds as a line above the page and a cursor on it.
  const [imgScale, setImgScale] = useState(1);
  const [now, setNow] = useState(Date.now());
  const act = st?.action ?? null;
  const fresh = !!act && now - act.at < 7000;
  useEffect(() => { if (!act) return; setNow(Date.now()); const id = setInterval(() => setNow(Date.now()), 1000); return () => clearInterval(id); }, [act?.at]); // eslint-disable-line react-hooks/exhaustive-deps
  const poll = useCallback(async () => {
    try {
      const state = await backend.browserState();
      setSt(state);
      if (state.running) {
        if (!editing.current) setAddr(state.url === "about:blank" ? "" : state.url);
        try { const sh = await backend.browserShot(); if (sh) { setShot(sh); setShotErr(""); } }
        catch (e) { setShotErr(cleanError(e)); } // the browser runs but no picture came: say so instead of "closed"
      } else { setShot(null); setShotErr(""); }
    } catch { /* the panel keeps its last picture */ }
  }, []);
  // The AI finished a browser step: show the new page now, not at the next tick.
  useEffect(() => { if (tick > 0 && active) void poll(); }, [tick, active, poll]);
  // While the panel is visible the picture is refreshed about once a second; hidden panels cost nothing.
  useEffect(() => {
    if (!active || !s.aiBrowser) return;
    void poll();
    const id = setInterval(() => { if (!document.hidden) void poll(); }, 1200); // minimised: no screenshots
    return () => clearInterval(id);
  }, [active, s.aiBrowser, poll]);

  const run = async (f: () => Promise<unknown>) => {
    setBusy(true); setErr("");
    try { await f(); } catch (e) { setErr(cleanError(e)); }
    setBusy(false);
    void poll();
  };
  const go = () => { const a = addr.trim(); if (a) void run(() => backend.browserGo(a, !!s.browserWindow)); };

  if (!s.aiBrowser) {
    return (
      <div className="bp-empty" data-testid="browser-off">
        <Icon name="browser" size={28} />
        <h4>{t("browser.off.title")}</h4>
        <p className="muted">{t("browser.off.text")}</p>
        <button className="btn-primary" onClick={() => setSetting("aiBrowser", true)} data-testid="browser-enable"><Icon name="check" size={15} />{t("browser.enable")}</button>
      </div>
    );
  }
  const tabs = st?.tabs ?? [];
  const host = (u: string) => { try { return new URL(u).hostname.replace(/^www\./, ""); } catch { return ""; } };
  const secure = addr.startsWith("https://");
  return (
    <div className="bp" data-testid="browser-panel">
      {st?.running && (
        <div className="bp-tabs" role="tablist" aria-label={t("browser.tabs")}>
          {tabs.map((tb, i) => {
            const h = host(tb.url);
            const label = tb.title || h || t("browser.newTab");
            return (
              <div key={tb.id} role="tab" aria-selected={tb.active} className={"bp-tab" + (tb.active ? " on" : "")} title={tb.url || label}
                onClick={() => { if (!tb.active) void run(() => backend.browserTab("switch", i)); }} data-testid="browser-tab">
                <span className="bp-fav" aria-hidden>{((/^[\d.:[\]]+$/.test(h) || h === "localhost" || !h ? tb.title : h) || "·").trim().slice(0, 1).toUpperCase()}</span>
                <span className="bp-tab-t">{label}</span>
                <button className="bp-tab-x" onClick={(e) => { e.stopPropagation(); void run(() => backend.browserTab("close", i)); }} aria-label={t("browser.closeTab")} title={t("browser.closeTab")}><Icon name="x" size={12} /></button>
              </div>
            );
          })}
          <button className="bp-newtab" disabled={busy || tabs.length >= 8} onClick={() => void run(() => backend.browserTab("new"))} aria-label={t("browser.newTab")} title={t("browser.newTab")} data-testid="browser-newtab"><Icon name="plus" size={14} /></button>
        </div>
      )}
      <div className="bp-bar">
        <button className="icon-btn sm" disabled={busy || !st?.running} onClick={() => void run(() => backend.browserBack())} title={t("browser.back")} aria-label={t("browser.back")}><Icon name="back" size={15} /></button>
        <button className="icon-btn sm" disabled={busy || !st?.running} onClick={() => void run(() => backend.browserReload())} title={t("browser.reload")} aria-label={t("browser.reload")}><Icon name="refresh" size={15} /></button>
        <label className={"bp-addr-wrap" + (secure ? " secure" : "")}>
          <Icon name={secure ? "shield" : "globe"} size={13} />
          <input className="bp-addr" value={addr} placeholder={t("browser.address")} aria-label={t("browser.address")} spellCheck={false}
            onFocus={(e) => { editing.current = true; setTyping(true); e.currentTarget.select(); }} onBlur={() => { editing.current = false; setTimeout(() => setTyping(false), 150); }} onChange={(e) => setAddr(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") go(); if (e.key === "Escape") { editing.current = false; setAddr(st?.url ?? ""); e.currentTarget.blur(); } }} />
          {typing && addr.trim() && <button className="bp-go" disabled={busy} onClick={go} title={t("browser.go")} aria-label={t("browser.go")} data-testid="browser-go"><Icon name="send" size={13} /></button>}
        </label>
        <button className="icon-btn sm" disabled={!st?.running} onClick={() => void backend.browserExternal().catch((e) => toast.error(cleanError(e)))} title={t("browser.external")} aria-label={t("browser.external")}><Icon name="external" size={15} /></button>
        <button className="icon-btn sm" disabled={!st?.running} onClick={() => void run(() => backend.browserClose())} title={t("browser.close")} aria-label={t("browser.close")} data-testid="browser-close"><Icon name="stop" size={14} /></button>
      </div>
      {st && !st.available && <div className="err-inline">{t("browser.missing")}</div>}
      {err && <div className="err-inline">{err}</div>}
      {st?.running && <div className={"bp-activity" + (fresh ? " on" : "")} data-testid="browser-activity" aria-live="polite">
        <span className="bp-ai-dot" aria-hidden />
        <span className="bp-act-t">{fresh && act ? actionText(t, act) : t("browser.act.idle", { url: shortUrl(st.url) })}</span>
      </div>}
      <div className="bp-view" ref={view}>
        {shot && fresh && act && act.x !== null && act.y !== null && (
          <div className={"bp-cursor k-" + act.kind} style={{ left: act.x * imgScale, top: act.y * imgScale }} data-testid="browser-cursor" aria-hidden>
            <svg width="22" height="22" viewBox="0 0 24 24"><path d="M4 2l15 10-6.5 1.4L16 21l-3 1.3-3.4-7.5L4 19z" /></svg>
            <span key={act.at} className="bp-ripple" />
            <span className="bp-cursor-tag">AI</span>
          </div>
        )}
        {shot ? <img ref={img} onLoad={(e) => { const im = e.currentTarget; if (im.naturalWidth) setImgScale(im.clientWidth / im.naturalWidth); }} src={shot} alt={st?.title || t("browser.title")} title={t("browser.useHint")} className="bp-shot" data-testid="browser-shot" tabIndex={0}
          onClick={(e) => { e.currentTarget.focus(); input({ kind: "click", ...at(e) }, 400); }}
          onWheel={(e) => { const p0 = at(e); input({ kind: "scroll", ...p0, dy: e.deltaY * SCALE }, 120); }}
          onKeyDown={(e) => { if (e.ctrlKey || e.metaKey || e.altKey) return; e.preventDefault(); input({ kind: "key", key: e.key, text: e.key.length === 1 ? e.key : "" }, 200); }} />
          : st?.running ? <div className="bp-empty"><span className="spin" /><h4>{shotErr ? t("browser.noPicture") : t("browser.opening")}</h4>{shotErr && <p className="muted">{shotErr}</p>}</div>
          : <div className="bp-empty"><span className="bp-hero"><Icon name="browser" size={26} /></span><h4>{busy ? t("browser.opening") : t("browser.closed.title")}</h4><p className="muted">{t("browser.closed.text")}</p></div>}
        {busy && <div className="bp-busy"><span className="spin" /></div>}
      </div>
      {st?.running && <div className="bp-foot muted" title={st.url}><span className="bp-live" aria-hidden />{t("browser.private")}<span className="bp-foot-t">{st.title || st.url}</span></div>}
    </div>
  );
}

/** "kettle-shop.com/prices" from an address. */
function shortUrl(u: string): string { return u.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "").slice(0, 70) || "about:blank"; }

/** The AI's action in words: "Opened kettle-shop.com", "Clicked “See prices”", ... */
function actionText(t: ReturnType<typeof useT>, a: BrowserAction): string {
  switch (a.kind) {
    case "open": return t("browser.act.open", { url: shortUrl(a.label) });
    case "click": return t("browser.act.click", { label: a.label });
    case "type": return t("browser.act.type", { label: a.label.slice(0, 40) });
    case "scroll": return t("browser.act.scroll", { label: a.label });
    default: return t("browser.act.key", { label: a.label });
  }
}
