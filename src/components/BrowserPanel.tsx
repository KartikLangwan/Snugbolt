import { useCallback, useEffect, useRef, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { setSetting, useSettings } from "../lib/settings";
import { cleanError, toast } from "../lib/toast";
import type { BrowserState } from "../lib/types";
import { useT } from "../lib/useT";

/** The browser the AI drives, shown beside the chat: the page as a picture that follows every action, an address bar, and
 *  Back / Reload / Open in my browser / Close. It is the PC's own Edge or Chrome with an empty profile (no logins). */
export function BrowserPanel({ active }: { active: boolean }) {
  const t = useT();
  const s = useSettings();
  const [st, setSt] = useState<BrowserState | null>(null);
  const [shot, setShot] = useState<string | null>(null);
  const [addr, setAddr] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const editing = useRef(false);

  const poll = useCallback(async () => {
    try {
      const state = await backend.browserState();
      setSt(state);
      if (state.running) {
        setShot(await backend.browserShot());
        if (!editing.current) setAddr(state.url === "about:blank" ? "" : state.url);
      } else setShot(null);
    } catch { /* the panel keeps its last picture */ }
  }, []);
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
        <Icon name="globe" size={28} />
        <h4>{t("browser.off.title")}</h4>
        <p className="muted">{t("browser.off.text")}</p>
        <button className="btn-primary" onClick={() => setSetting("aiBrowser", true)} data-testid="browser-enable"><Icon name="check" size={15} />{t("browser.enable")}</button>
      </div>
    );
  }
  return (
    <div className="bp" data-testid="browser-panel">
      <div className="bp-bar">
        <button className="icon-btn" disabled={busy || !st?.running} onClick={() => void run(() => backend.browserBack())} title={t("browser.back")} aria-label={t("browser.back")}><Icon name="back" size={15} /></button>
        <button className="icon-btn" disabled={busy || !st?.running} onClick={() => void run(() => backend.browserReload())} title={t("browser.reload")} aria-label={t("browser.reload")}><Icon name="refresh" size={15} /></button>
        <input className="bp-addr" value={addr} placeholder={t("browser.address")} aria-label={t("browser.address")} spellCheck={false}
          onFocus={() => { editing.current = true; }} onBlur={() => { editing.current = false; }} onChange={(e) => setAddr(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") go(); }} />
        <button className="icon-btn" disabled={busy || !addr.trim()} onClick={go} title={t("browser.go")} aria-label={t("browser.go")} data-testid="browser-go"><Icon name="send" size={15} /></button>
        <button className="icon-btn" disabled={!st?.running} onClick={() => void backend.browserExternal().catch((e) => toast.error(cleanError(e)))} title={t("browser.external")} aria-label={t("browser.external")}><Icon name="folderOpen" size={15} /></button>
        <button className="icon-btn" disabled={!st?.running} onClick={() => void run(() => backend.browserClose())} title={t("browser.close")} aria-label={t("browser.close")} data-testid="browser-close"><Icon name="x" size={15} /></button>
      </div>
      {st && !st.available && <div className="err-inline">{t("browser.missing")}</div>}
      {err && <div className="err-inline">{err}</div>}
      <div className="bp-view">
        {shot ? <img src={shot} alt={st?.title || t("browser.title")} className="bp-shot" data-testid="browser-shot" />
          : <div className="bp-empty"><Icon name="globe" size={26} /><h4>{busy ? t("browser.opening") : t("browser.closed.title")}</h4><p className="muted">{t("browser.closed.text")}</p></div>}
        {busy && <div className="bp-busy"><span className="spin" /></div>}
      </div>
      {st?.running && <div className="bp-foot muted" title={st.url}>{st.title || st.url}</div>}
    </div>
  );
}
