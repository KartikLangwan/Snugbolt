import { useEffect, useState } from "react";
import { backend } from "../lib/backend";
import { CLOUD_PRESETS, LAN_PRESETS, cleanProviderId, type CloudProvider, type ProviderInfo } from "../lib/cloud";
import { Icon } from "../lib/icons";
import { setSetting, useSettings } from "../lib/settings";
import { cleanError, toast } from "../lib/toast";
import { useT } from "../lib/useT";

/** Settings > Cloud: add a provider and your own key. Keys go straight to the OS keychain and are never shown again. */
export function CloudEditor() {
  const t = useT();
  const s = useSettings();
  const [list, setList] = useState<ProviderInfo[]>([]);
  const [busy, setBusy] = useState(false);
  const [keyDraft, setKeyDraft] = useState<Record<string, string>>({});
  const [modelDraft, setModelDraft] = useState<Record<string, string>>({});
  const [custom, setCustom] = useState<CloudProvider | null>(null);
  const [urlDraft, setUrlDraft] = useState<Record<string, string>>({});

  useEffect(() => { void backend.cloudList().then(setList).catch(() => {}); }, []);
  const providers = list.map((x) => x.provider);
  const lanOf = (id: string) => !!list.find((x) => x.provider.id === id)?.lan;

  const save = async (next: CloudProvider[]) => {
    setBusy(true);
    try { setList(await backend.cloudSave(next)); return true; } catch (e) { toast.error(cleanError(e)); return false; } finally { setBusy(false); }
  };
  const edit = (id: string, patch: Partial<CloudProvider>) => save(providers.map((p) => (p.id === id ? { ...p, ...patch } : p)));
  const addPreset = (p: CloudProvider) => {
    if (providers.some((x) => x.id === p.id)) { toast.info(t("cloud.exists")); return; }
    void save([...providers, p]);
  };
  const saveKey = async (id: string) => {
    try { await backend.cloudSetKey(id, keyDraft[id] ?? ""); setKeyDraft((d) => ({ ...d, [id]: "" })); setList(await backend.cloudList()); toast.ok(t("cloud.keySaved")); } catch (e) { toast.error(cleanError(e)); }
  };
  const clearKey = async (id: string) => {
    try {
      await backend.cloudClearKey(id); setList(await backend.cloudList());
      if (String(s.activeCloud || "").startsWith(id + "|")) setSetting("activeCloud", ""); // never keep a cloud model selected without a key
    } catch (e) { toast.error(cleanError(e)); }
  };
  const fetchModels = async (p: CloudProvider) => {
    setBusy(true);
    try { const ids = await backend.cloudFetchModels(p.id); setList(await backend.cloudSave(providers.map((x) => (x.id === p.id ? { ...x, models: ids.slice(0, 60) } : x)))); toast.ok(t("cloud.fetched", { n: ids.length })); }
    catch (e) { toast.error(cleanError(e)); } finally { setBusy(false); }
  };
  const remove = async (id: string) => {
    if (await save(providers.filter((p) => p.id !== id)) && String(s.activeCloud || "").startsWith(id + "|")) setSetting("activeCloud", "");
  };
  const addModel = (p: CloudProvider) => {
    const m = (modelDraft[p.id] ?? "").trim();
    if (!m || p.models.includes(m)) return;
    setModelDraft((d) => ({ ...d, [p.id]: "" }));
    void edit(p.id, { models: [...p.models, m] });
  };

  return (
    <>
      <h3>{t("conn.lan.title")}</h3>
      <p className="muted">{t("conn.lan.intro")}</p>
      <div className="mcp-add">
        {LAN_PRESETS.filter((x) => !providers.some((p) => p.id === x.id)).map((x) => <button className="btn sm" key={x.id} onClick={() => addPreset(x)}><Icon name="plus" size={13} />{x.name}</button>)}
      </div>
      <h3 style={{ marginTop: 22 }}>{t("conn.cloud.title")}</h3>
      <p className="muted">{t("cloud.intro")}</p>
      <div className="fact">{t("cloud.privacy")}</div>
      <div className="setting"><div><div className="label">{t("set.cloudWarn")}</div></div>
        <button role="switch" aria-checked={!!s.cloudWarn} aria-label={t("set.cloudWarn")} className={"toggle" + (s.cloudWarn ? " on" : "")} onClick={() => setSetting("cloudWarn", !s.cloudWarn)} /></div>

      {list.length === 0 && <div className="empty-note">{t("cloud.none")}</div>}
      {list.map(({ provider: p, has_key }) => (
        <div className="mcp-row" key={p.id}>
          <div className="mcp-head">
            <b style={{ flex: 1 }}>{p.name}</b>
            {lanOf(p.id) ? <span className="pill ok">{t("badge.lan")}</span> : <span className={"pill " + (has_key ? "ok" : "warn")}>{has_key ? t("cloud.keyOk") : t("cloud.noKey")}</span>}
            <button className="icon-btn" aria-label={t("mcp.remove")} title={t("mcp.remove")} onClick={() => void remove(p.id)}><Icon name="trash" size={14} /></button>
          </div>
          <form className="searchrow" style={{ margin: "6px 0 8px" }} onSubmit={(e) => { e.preventDefault(); const u = (urlDraft[p.id] ?? p.base_url).trim(); if (u !== p.base_url) void edit(p.id, { base_url: u }).then((ok) => { if (ok) { setUrlDraft((d) => { const n = { ...d }; delete n[p.id]; return n; }); toast.ok(t("conn.saved")); } }); }}>
            <input className="mono" style={{ flex: 1, fontSize: 12.5 }} value={urlDraft[p.id] ?? p.base_url} aria-label={t("conn.addressFor", { name: p.name })} onChange={(e) => setUrlDraft((d) => ({ ...d, [p.id]: e.target.value }))} />
            {urlDraft[p.id] !== undefined && urlDraft[p.id] !== p.base_url && <button className="btn" type="submit">{t("hf.save")}</button>}
          </form>
          {lanOf(p.id) && <div className="muted" style={{ fontSize: 12.5, marginBottom: 8 }}>{t("conn.lan.noKey")}</div>}
          {lanOf(p.id) && !has_key ? null : has_key ? (
            <button className="btn sm" onClick={() => void clearKey(p.id)}><Icon name="x" size={13} />{t("cloud.removeKey")}</button>
          ) : (
            <form className="searchrow" onSubmit={(e) => { e.preventDefault(); void saveKey(p.id); }}>
              <input type="password" autoComplete="off" style={{ flex: 1 }} value={keyDraft[p.id] ?? ""} placeholder={t("cloud.keyPlaceholder")} aria-label={t("cloud.keyFor", { name: p.name })} onChange={(e) => setKeyDraft((d) => ({ ...d, [p.id]: e.target.value }))} />
              <button className="btn-primary" type="submit" disabled={!(keyDraft[p.id] ?? "").trim()}>{t("cloud.saveKey")}</button>
            </form>
          )}
          <div className="chips-row" style={{ marginTop: 10 }}>
            {p.models.map((m) => <span key={m} className="file-chip">{m}<button className="chip-x" aria-label={t("attach.remove")} onClick={() => void edit(p.id, { models: p.models.filter((x) => x !== m) })}><Icon name="x" size={12} /></button></span>)}
          </div>
          <form className="searchrow" style={{ marginTop: 8 }} onSubmit={(e) => { e.preventDefault(); addModel(p); }}>
            <input style={{ flex: 1 }} value={modelDraft[p.id] ?? ""} placeholder={t("cloud.modelPlaceholder")} aria-label={t("cloud.modelFor", { name: p.name })} onChange={(e) => setModelDraft((d) => ({ ...d, [p.id]: e.target.value }))} />
            <button className="btn" type="submit" disabled={!(modelDraft[p.id] ?? "").trim()}>{t("memory.add")}</button>
            <button className="btn" type="button" disabled={(!has_key && !lanOf(p.id)) || busy} onClick={() => void fetchModels(p)}>{busy ? <span className="spin" /> : null}{t("cloud.fetch")}</button>
          </form>
        </div>
      ))}

      <div className="mcp-add">
        {CLOUD_PRESETS.filter((x) => !providers.some((p) => p.id === x.id)).map((x) => <button className="btn sm" key={x.id} onClick={() => addPreset(x)}><Icon name="plus" size={13} />{x.name}</button>)}
        <button className="btn sm" onClick={() => setCustom({ id: "", name: "", base_url: "https://", models: [] })}>{t("cloud.custom")}</button>
      </div>
      {custom && (
        <div className="mcp-form">
          <input value={custom.name} placeholder={t("cloud.customName")} aria-label={t("cloud.customName")} onChange={(e) => setCustom({ ...custom, name: e.target.value, id: cleanProviderId(e.target.value) })} />
          <input value={custom.base_url} placeholder="https://host/v1" aria-label={t("mcp.url")} onChange={(e) => setCustom({ ...custom, base_url: e.target.value })} />
          <div className="row gap" style={{ justifyContent: "flex-start" }}>
            <button className="btn-primary" disabled={!custom.id || busy} onClick={() => void (async () => { if (providers.some((p) => p.id === custom.id)) { toast.error(t("cloud.exists")); return; } if (await save([...providers, custom])) setCustom(null); })()}>{t("conn.add")}</button>
            <button className="btn" onClick={() => setCustom(null)}>{t("chat.edit.cancel")}</button>
          </div>
        </div>
      )}
    </>
  );
}
