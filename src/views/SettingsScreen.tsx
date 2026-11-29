import { useMemo, useState } from "react";
import { useEffect } from "react";
import { backend, inWeb, type AppInfo, type NetEvent, type StorageItem, type WebStatus } from "../lib/backend";
import { openExternal } from "../lib/external";
import { fmtBytes } from "../components/ModelPicker";
import { Icon, type IconName } from "../lib/icons";
import { LANGUAGES, type Key, type Lang } from "../i18n";
import { DEFAULTS, setSetting, useSettings, type Settings, type Theme } from "../lib/settings";
import type { EngineStatus, Hardware, LocalModel } from "../lib/types";
import { ACCENTS } from "../lib/appearance";
import { CloudEditor } from "./CloudEditor";
import { McpEditor } from "./McpEditor";
import { DEFAULT_PERSONAS, parseMemory, parsePersonas, type Persona } from "../lib/instructions";
import { toast } from "../lib/toast";
import { useT } from "../lib/useT";

type Opt = { value: string; label: string; tr?: boolean };
type Field =
  | { kind: "toggle"; setting: keyof Settings; label: Key; help?: Key; phase?: number }
  | { kind: "select"; setting: keyof Settings; label: Key; help?: Key; options: Opt[]; phase?: number }
  | { kind: "number"; setting: keyof Settings; label: Key; help?: Key; step?: number; min?: number; max?: number; phase?: number }
  | { kind: "text" | "password"; setting: string; label: Key; help?: Key; phase?: number }
  | { kind: "textarea"; setting: string; label: Key; help?: Key; max?: number; phase?: undefined };

interface Section { id: string; title: Key; group: Key; fields?: Field[]; special?: "privacy" | "shortcuts" | "advanced" | "hardware" | "diagnostics" | "personas" | "memory" | "mcp" | "cloud" | "accent" | "hf" | "storage" | "about" | "web" | "engine" }

const SECTIONS: Section[] = [
  { id: "general", title: "settings.general", group: "sg.basics", fields: [
    { kind: "select", setting: "lang", label: "set.language", help: "set.language.help", options: LANGUAGES.map((l) => ({ value: l.id, label: l.label })) },
    { kind: "toggle", setting: "autoload", label: "set.autoload" },
    { kind: "toggle", setting: "updateCheck", label: "set.updateCheck", help: "set.updateCheck.help" },
    { kind: "toggle", setting: "startup", label: "set.startup", help: "set.startup.help" },
  ] },
  { id: "appearance", title: "settings.appearance", group: "sg.basics", special: "accent", fields: [
    { kind: "select", setting: "theme", label: "set.theme", options: [{ value: "system", label: "set.theme.system", tr: true }, { value: "light", label: "set.theme.light", tr: true }, { value: "dark", label: "set.theme.dark", tr: true }] },
    { kind: "select", setting: "textSize", label: "set.textSize", options: [{ value: "small", label: "set.textSize.small", tr: true }, { value: "normal", label: "set.textSize.normal", tr: true }, { value: "large", label: "set.textSize.large", tr: true }, { value: "xlarge", label: "set.textSize.xlarge", tr: true }] },
    { kind: "select", setting: "density", label: "set.density", options: [{ value: "comfortable", label: "set.density.comfortable", tr: true }, { value: "compact", label: "set.density.compact", tr: true }] },
    { kind: "toggle", setting: "reduceMotion", label: "set.reduceMotion", help: "set.reduceMotion.help" },
    { kind: "toggle", setting: "highContrast", label: "set.highContrast" },
  ] },
  { id: "models", title: "settings.models", group: "sg.ai", special: "engine", fields: [
    { kind: "select", setting: "idleUnload", label: "set.idleUnload", help: "set.idleUnload.help", options: [["0", "idle.never"], ["5", "idle.5"], ["10", "idle.10"], ["15", "idle.15"], ["30", "idle.30"], ["60", "idle.60"]].map(([value, label]) => ({ value, label, tr: true })) },
    { kind: "number", setting: "context", label: "set.context", help: "set.context.help", step: 1024, min: 1024, max: 131072 },
    { kind: "number", setting: "threads", label: "set.threads", help: "set.threads.help", min: 0, max: 128 },
    { kind: "toggle", setting: "flash", label: "set.flash", help: "set.flash.help" },
  ] },
  { id: "chat", title: "settings.chat", group: "sg.ai", fields: [
    { kind: "number", setting: "temperature", label: "set.temperature", step: 0.1, min: 0, max: 2 },
    { kind: "toggle", setting: "autoTitle", label: "set.autoTitle" },
    { kind: "toggle", setting: "enterSends", label: "set.enterSends" },
    { kind: "toggle", setting: "showTps", label: "set.showTps" },
    { kind: "toggle", setting: "interpreter", label: "set.interpreter" },
    { kind: "select", setting: "thinking", label: "set.thinking", options: [{ value: "auto", label: "tools.thinking.auto", tr: true }, { value: "on", label: "tools.thinking.on", tr: true }, { value: "off", label: "tools.thinking.off", tr: true }] },
    { kind: "textarea", setting: "customInstructions", label: "set.customInstructions", help: "set.customInstructions.help", max: 1000 },
  ] },
  { id: "personas", title: "settings.personas", group: "sg.ai", special: "personas" },
  { id: "memory", title: "settings.memory", group: "sg.ai", special: "memory" },
  { id: "api", title: "settings.api", group: "sg.connections", special: "cloud" },
  { id: "search", title: "settings.webSearch", group: "sg.connections", fields: [
    { kind: "toggle", setting: "webSearch", label: "set.searchEnabled" },
    { kind: "select", setting: "searchEngine", label: "set.searchEngine", help: "set.searchEngine.help", options: [{ value: "exa", label: "set.searchEngine.exa", tr: true }, { value: "duckduckgo", label: "DuckDuckGo" }] },
  ] },
  { id: "mcp", title: "settings.mcp", group: "sg.connections", special: "mcp" },
  { id: "web", title: "settings.web", group: "sg.connections", special: "web" },
  { id: "code", title: "settings.code", group: "sg.code", fields: [
    { kind: "select", setting: "posture", label: "set.defaultPosture", options: [{ value: "plan", label: "posture.plan", tr: true }, { value: "ask", label: "posture.ask", tr: true }, { value: "accept_edits", label: "posture.accept_edits", tr: true }, { value: "full", label: "posture.full", tr: true }] },
    { kind: "number", setting: "cmdTimeout", label: "set.cmdTimeout", min: 5, max: 1800 },
    { kind: "number", setting: "maxSteps", label: "set.maxSteps", help: "set.maxSteps.help", min: 2, max: 50 },
    { kind: "toggle", setting: "projectInstructions", label: "set.projectInstructions" },
  ] },
  { id: "privacy", title: "settings.privacy", group: "sg.data", special: "privacy" },
  { id: "storage", title: "settings.storage", group: "sg.data", special: "storage" },
  { id: "hardware", title: "settings.hardware", group: "sg.system", special: "hardware" },
  { id: "shortcuts", title: "settings.shortcuts", group: "sg.system", special: "shortcuts" },
  { id: "diagnostics", title: "settings.diagnostics", group: "sg.system", special: "diagnostics" },
  { id: "advanced", title: "settings.about", group: "sg.system", special: "about" },
];

/** One icon per section, shown in the list and above the page. */
const SECTION_ICON: Record<string, IconName> = {
  general: "settings", appearance: "eye", models: "cpu", chat: "chat", personas: "edit", memory: "pin", api: "globe", search: "search",
  mcp: "command", web: "send", code: "code", privacy: "shield", storage: "folderOpen", hardware: "bolt", shortcuts: "terminal", diagnostics: "alert", advanced: "dot",
};

/** Sections that work when Snugbolt is opened in a browser (the rest need the desktop app). */
const WEB_SECTIONS = ["general", "appearance", "chat", "personas", "memory", "privacy", "shortcuts", "advanced"];

function PersonasEditor() {
  const t = useT();
  const s = useSettings();
  const list = parsePersonas(String(s.personas || ""));
  const save = (next: Persona[]) => setSetting("personas", JSON.stringify(next));
  return (
    <>
      <h3>{t("persona.title")}</h3>
      <p className="muted">{t("persona.help")}</p>
      {list.map((p, i) => (
        <div className="persona-card" key={p.id}>
          <input aria-label={t("persona.name")} placeholder={t("persona.name")} value={p.name} maxLength={40} onChange={(e) => save(list.map((x, j) => (j === i ? { ...x, name: e.target.value } : x)))} />
          <textarea rows={3} aria-label={t("persona.prompt")} placeholder={t("persona.prompt")} value={p.prompt} maxLength={1000} onChange={(e) => save(list.map((x, j) => (j === i ? { ...x, prompt: e.target.value } : x)))} />
          <div className="row gap" style={{ justifyContent: "flex-start" }}>
            <button className={"btn sm" + (s.activePersona === p.id ? " active" : "")} onClick={() => setSetting("activePersona", s.activePersona === p.id ? "" : p.id)}>{s.activePersona === p.id ? "✓ " : ""}{t("persona.menu")}</button>
            <button className="btn sm" onClick={() => { save(list.filter((_, j) => j !== i)); if (s.activePersona === p.id) setSetting("activePersona", ""); }}><Icon name="trash" size={13} />{t("persona.delete")}</button>
          </div>
        </div>
      ))}
      <p><button className="btn" onClick={() => save([...(list.length || s.personas ? list : DEFAULT_PERSONAS), { id: "p" + Date.now(), name: "", prompt: "" }])}><Icon name="plus" size={15} />{t("persona.add")}</button></p>
    </>
  );
}

function MemoryEditor() {
  const t = useT();
  const s = useSettings();
  const notes = parseMemory(String(s.memory || "[]"));
  const [draft, setDraft] = useState("");
  const save = (next: string[]) => setSetting("memory", JSON.stringify(next));
  const add = () => { const v = draft.trim().slice(0, 200); if (v) { save([...notes, v].slice(0, 40)); setDraft(""); } };
  return (
    <>
      <div className="setting"><div><div className="label">{t("memory.on")}</div><div className="help">{t("memory.help")}</div></div>
        <button role="switch" aria-checked={!!s.memoryOn} aria-label={t("memory.on")} className={"toggle" + (s.memoryOn ? " on" : "")} onClick={() => setSetting("memoryOn", !s.memoryOn)} /></div>
      {notes.map((n, i) => <div className="net-row" key={i}><span>{n}</span><button className="icon-btn" style={{ marginLeft: "auto" }} aria-label={t("persona.delete")} onClick={() => save(notes.filter((_, j) => j !== i))}><Icon name="trash" size={14} /></button></div>)}
      <form className="searchrow" style={{ marginTop: 12 }} onSubmit={(e) => { e.preventDefault(); add(); }}>
        <input style={{ flex: 1 }} value={draft} maxLength={200} placeholder={t("memory.placeholder")} aria-label={t("memory.placeholder")} onChange={(e) => setDraft(e.target.value)} />
        <button className="btn-primary" type="submit" disabled={!draft.trim()}>{t("memory.add")}</button>
      </form>
    </>
  );
}

/** AI & Models: the engine, your models (import, library) and the Hugging Face token, all in one place. */
function EnginePane({ onModels }: { onModels: () => void }) {
  const t = useT();
  const [eng, setEng] = useState<EngineStatus | null>(null);
  const [models, setModels] = useState<LocalModel[]>([]);
  const [choice, setChoice] = useState("auto");
  const [prog, setProg] = useState<string | null>(null);
  const [err, setErr] = useState("");
  const load = () => { void backend.engineStatus().then(setEng).catch(() => {}); void backend.listModels().then(setModels).catch(() => {}); };
  useEffect(load, []);
  const install = async () => {
    setErr(""); setProg(t("models.installing"));
    try {
      if (eng?.running) await backend.unloadModel();
      await backend.engineInstall(choice, (e) => setProg(`${t("models.installing")} ${e.total > 1 ? Math.round((e.done / e.total) * 100) + "%" : ""}`));
      toast.ok(t("setup.done"));
    } catch (e) { setErr(String(e)); }
    setProg(null); load();
  };
  const importFile = async () => {
    try { const f = await backend.pickGguf(); if (f) { await backend.importModel(f); toast.ok(t("models.imported.ok2")); load(); } } catch (e) { toast.error(String(e)); }
  };
  return (
    <>
      <div className="set-card">
        <div className="sc-head"><Icon name="bolt" size={18} /><div><div className="label">{t("models.engine")}</div><div className="help">{eng ? (eng.installed ? t("models.engine.ready", { v: eng.version ?? "" }) : t("models.engine.missing")) : "…"}</div></div>
          {eng?.installed && <span className="pill ok">{t("setup.done")}</span>}</div>
        <div className="sc-row">
          <select value={choice} onChange={(e) => setChoice(e.target.value)} disabled={prog !== null} aria-label={t("models.engine.backend")}>
            <option value="auto">{t("models.engine.auto")}</option><option value="cuda">CUDA (NVIDIA)</option><option value="vulkan">Vulkan (AMD / Intel)</option><option value="cpu">CPU</option>
          </select>
          <button className="btn-primary" disabled={prog !== null} onClick={() => void install()}>{prog !== null ? <><span className="spin" />{prog}</> : <><Icon name="download" size={15} />{eng?.installed ? t("models.engine.reinstall") : t("setup.install")}</>}</button>
          {prog !== null && <button className="btn" onClick={() => void backend.cancelInstall()}>{t("rec.cancel")}</button>}
        </div>
        {err && <div className="err-inline">{err}</div>}
      </div>
      <div className="set-card">
        <div className="sc-head"><Icon name="cpu" size={18} /><div><div className="label">{t("settings.yourModels")}</div><div className="help">{t("settings.yourModels.help", { n: models.length })}</div></div></div>
        <div className="sc-row">
          <button className="btn-primary" onClick={() => void importFile()}><Icon name="plus" size={15} />{t("models.import")}</button>
          <button className="btn" onClick={onModels}><Icon name="search" size={15} />{t("settings.openLibrary")}</button>
        </div>
      </div>
      <div className="set-card"><HfTokenEditor /></div>
      <h3>{t("settings.modelBehaviour")}</h3>
    </>
  );
}

/** The token goes straight to the OS keychain; it is never shown again or kept in the page. */
function HfTokenEditor() {
  const t = useT();
  const [has, setHas] = useState<boolean | null>(null);
  const [draft, setDraft] = useState("");
  useEffect(() => { void backend.hfTokenStatus().then(setHas).catch(() => setHas(false)); }, []);
  const save = async () => {
    try { await backend.hfTokenSet(draft.trim()); setDraft(""); setHas(true); toast.ok(t("hf.saved")); } catch (e) { toast.error(String(e)); }
  };
  const clear = async () => { try { await backend.hfTokenClear(); setHas(false); } catch (e) { toast.error(String(e)); } };
  return (
    <div className="setting col">
      <div><div className="label">{t("set.hfToken")}</div><div className="help">{t("set.hfToken.help")}</div></div>
      {has ? (
        <div className="row gap" style={{ justifyContent: "flex-start" }}><span className="pill ok">{t("hf.stored")}</span><button className="btn sm" onClick={() => void clear()}><Icon name="trash" size={13} />{t("hf.remove")}</button></div>
      ) : (
        <form className="searchrow" onSubmit={(e) => { e.preventDefault(); if (draft.trim()) void save(); }}>
          <input type="password" autoComplete="off" style={{ flex: 1 }} value={draft} placeholder="hf_…" aria-label={t("set.hfToken")} onChange={(e) => setDraft(e.target.value)} />
          <button className="btn-primary" type="submit" disabled={!draft.trim()}>{t("hf.save")}</button>
        </form>
      )}
    </div>
  );
}

const STORAGE_KEYS = ["models", "engine", "chats", "pictures", "orphans", "partial", "undo", "logs"] as const;
/** Browser access: Snugbolt serves its chat on http://127.0.0.1:<port> (and, if allowed, to the home network). */
function WebAccessPane() {
  const t = useT();
  const s = useSettings();
  const [st, setSt] = useState<WebStatus | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { void backend.webStatus().then(setSt).catch(() => {}); }, []);
  const apply = async (on: boolean, port = Number(s.webPort) || 4321, lan = !!s.webLan) => {
    setBusy(true);
    try {
      if (on) { setSt(await backend.webStart(port, lan)); setSetting("webAccess", true); }
      else { await backend.webStop(); setSt(await backend.webStatus()); setSetting("webAccess", false); }
    } catch (e) { toast.error(String(e)); setSetting("webAccess", false); }
    setBusy(false);
  };
  const copy = async (u: string) => { try { await navigator.clipboard.writeText(u); toast.ok(t("diag.copied")); } catch { /* clipboard unavailable */ } };
  return (
    <>
      <p className="muted">{t("web.intro")}</p>
      <div className="setting"><div><div className="label">{t("web.on")}</div><div className="help">{t("web.on.help")}</div></div>
        <button role="switch" aria-checked={!!st?.running} aria-label={t("web.on")} disabled={busy} className={"toggle" + (st?.running ? " on" : "")} onClick={() => void apply(!st?.running)} /></div>
      <div className="setting"><div><div className="label">{t("web.port")}</div></div>
        <input type="number" min={1024} max={65535} value={Number(s.webPort)} aria-label={t("web.port")} onChange={(e) => { const n = Number(e.target.value); if (n >= 1024 && n <= 65535) setSetting("webPort", n); }} onBlur={() => { if (st?.running) void apply(true); }} /></div>
      <div className="setting"><div><div className="label">{t("web.lan")}</div><div className="help">{t("web.lan.help")}</div></div>
        <button role="switch" aria-checked={!!s.webLan} aria-label={t("web.lan")} disabled={busy} className={"toggle" + (s.webLan ? " on" : "")} onClick={() => { const lan = !s.webLan; setSetting("webLan", lan); if (st?.running) void apply(true, Number(s.webPort) || 4321, lan); }} /></div>
      {st?.running && (
        <div className="web-urls">
          {[st.url, st.lan_url].filter((u): u is string => !!u).map((u) => (
            <div className="web-url" key={u}>
              <span className="mono">{u.replace(/token=[0-9a-f]+/, "token=••••")}</span>
              <button className="btn sm" onClick={() => void copy(u)}><Icon name="copy" size={13} />{t("chat.copy")}</button>
              <button className="btn sm" onClick={() => void openExternal(u)}><Icon name="globe" size={13} />{t("web.open")}</button>
            </div>
          ))}
          <div className="help">{t("web.limits")}</div>
        </div>
      )}
    </>
  );
}

function StoragePane() {
  const t = useT();
  const [items, setItems] = useState<StorageItem[] | null>(null);
  const [busy, setBusy] = useState("");
  const load = () => void backend.storageInfo().then(setItems).catch((e) => toast.error(String(e)));
  useEffect(load, []);
  const clean = async (which: string) => {
    setBusy(which);
    try { const freed = await backend.clearCache(which); toast.ok(t("storage.freed", { size: fmtBytes(freed) })); load(); } catch (e) { toast.error(String(e)); }
    setBusy("");
  };
  const cleanable = items?.filter((i) => i.cleanable).reduce((n, i) => n + i.bytes, 0) ?? 0;
  return (
    <>
      <p className="muted">{t("storage.intro")}</p>
      {!items ? <div className="rec-loading"><span className="spin" /></div> : STORAGE_KEYS.map((k) => {
        const it = items.find((x) => x.id === k);
        if (!it) return null;
        return (
          <div className="setting" key={k}>
            <div><div className="label">{t(`storage.${k}` as Key)}</div><div className="help">{t(`storage.${k}.help` as Key)}</div></div>
            <div className="row gap"><span className="mono">{fmtBytes(it.bytes)}</span>
              {it.cleanable && <button className="btn sm" disabled={!!busy || it.bytes === 0} onClick={() => void clean(k)}>{busy === k ? <span className="spin" /> : <Icon name="trash" size={13} />}{t("storage.clean")}</button>}</div>
          </div>
        );
      })}
      <p className="row gap" style={{ justifyContent: "flex-start" }}>
        <button className="btn-primary" disabled={!!busy || !items} onClick={() => void clean("all")}><Icon name="trash" size={15} />{t("storage.cleanAll", { size: fmtBytes(cleanable) })}</button>
        <button className="btn" onClick={load}><Icon name="refresh" size={15} />{t("diag.refresh")}</button>
      </p>
    </>
  );
}

function Diagnostics() {
  const t = useT();
  const [engine, setEngine] = useState("");
  const [app, setApp] = useState("");
  const [net, setNet] = useState<NetEvent[]>([]);
  const refresh = () => { void backend.readLog("engine").then(setEngine); void backend.readLog("app").then(setApp); void backend.netLog().then(setNet); };
  useEffect(refresh, []);
  const copy = async () => { try { await navigator.clipboard.writeText(await backend.diagnostics()); toast.ok(t("diag.copied")); } catch (e) { toast.error(String(e)); } };
  const ago = (at: number) => { const s = Math.max(0, Math.floor(Date.now() / 1000) - at); return s < 90 ? `${s}s` : s < 5400 ? `${Math.round(s / 60)} min` : `${Math.round(s / 3600)} h`; };
  return (
    <>
      <h3>{t("diag.title")}</h3>
      <p className="muted">{t("diag.sub")}</p>
      <div className="diag-actions"><button className="btn-primary" onClick={() => void copy()}><Icon name="copy" size={15} />{t("diag.copy")}</button><button className="btn" onClick={refresh}><Icon name="refresh" size={15} />{t("diag.refresh")}</button></div>
      <div className="label">{t("diag.engineLog")}</div><div className="logbox mono" data-testid="engine-log">{engine || t("diag.empty")}</div>
      <div className="label" style={{ marginTop: 14 }}>{t("diag.appLog")}</div><div className="logbox mono" data-testid="app-log">{app || t("diag.empty")}</div>
      <h3 style={{ marginTop: 26 }}>{t("net.title")}</h3>
      <p className="muted">{t("net.sub")}</p>
      {net.length === 0 ? <div className="empty-note">{t("net.empty")}</div> : net.map((n, i) => <div className="net-row" key={i}><span className="when">{ago(n.at)}</span><span>{n.purpose}</span><span className="host mono">{n.host}</span></div>)}
      {net.length > 0 && <p><button className="btn sm" onClick={() => void backend.clearNetLog().then(refresh)}>{t("net.clear")}</button></p>}
    </>
  );
}

export function SettingsScreen({ info, hw, initialSection, onBack, onCleared, onModels }: { info: AppInfo | null; hw: Hardware | null; initialSection?: string; onBack: () => void; onCleared: () => void | Promise<void>; onModels: () => void }) {
  const t = useT();
  const s = useSettings();
  const [active, setActive] = useState(initialSection || "general");
  useEffect(() => { if (initialSection) setActive(initialSection); }, [initialSection]);
  const [query, setQuery] = useState("");
  const [notice, setNotice] = useState("");

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    const base = inWeb ? SECTIONS.filter((x) => WEB_SECTIONS.includes(x.id)) : SECTIONS;
    if (!q) return base;
    return base.filter((sec) => t(sec.title).toLowerCase().includes(q) || sec.fields?.some((f) => t(f.label).toLowerCase().includes(q)));
  }, [query, t]);
  const section = visible.find((x) => x.id === active) ?? visible[0];

  const renderField = (f: Field) => {
    const disabled = f.phase !== undefined;
    const val = s[f.setting as string];
    let control: React.ReactNode;
    if (f.kind === "toggle") {
      control = <button role="switch" aria-checked={!!val} aria-label={t(f.label)} disabled={disabled} className={"toggle" + (val ? " on" : "")} onClick={() => setSetting(f.setting as string, !val)} />;
    } else if (f.kind === "select") {
      control = (
        <select aria-label={t(f.label)} disabled={disabled} value={String(val ?? f.options[0].value)} onChange={(e) => setSetting(f.setting as string, f.setting === "lang" ? (e.target.value as Lang) : f.setting === "theme" ? (e.target.value as Theme) : e.target.value)}>
          {f.options.map((o) => <option key={o.value} value={o.value}>{o.tr ? t(o.label as Key) : o.label}</option>)}
        </select>
      );
    } else if (f.kind === "number") {
      control = <input type="number" step={f.step ?? 1} min={f.min} max={f.max} aria-label={t(f.label)} disabled={disabled} value={Number(val ?? 0)} onChange={(e) => {
        const n = Number(e.target.value);
        if (e.target.value === "" || Number.isNaN(n)) return; // never store a broken number
        setSetting(f.setting as string, Math.min(f.max ?? Infinity, Math.max(f.min ?? -Infinity, n)));
      }} />;
    } else if (f.kind === "textarea") {
      return (
        <div className="setting col" key={String(f.setting)}>
          <div><div className="label">{t(f.label)}</div>{f.help && <div className="help">{t(f.help)}</div>}</div>
          <textarea rows={4} maxLength={f.max} aria-label={t(f.label)} value={String(val ?? "")} onChange={(e) => setSetting(f.setting, e.target.value)} />
        </div>
      );
    } else {
      control = <input type={f.kind} aria-label={t(f.label)} disabled={disabled} value={String(val ?? "")} onChange={(e) => setSetting(f.setting, e.target.value)} />;
    }
    return (
      <div className="setting" key={String(f.setting)}>
        <div>
          <div className="label">{t(f.label)} {disabled && <span className="pill warn">{t("settings.phase")}</span>}</div>
          {"help" in f && f.help && <div className="help">{t(f.help)}</div>}
        </div>
        {control}
      </div>
    );
  };

  const clearAll = async () => {
    if (!window.confirm(t("set.clearAll.confirm"))) return;
    await backend.clearAll();
    await onCleared();
    setNotice(t("set.clearAll.done"));
  };
  const forget = async () => {
    if (!window.confirm(t("set.forget.confirm"))) return;
    for (const k of ["memory", "personas", "activePersona", "customInstructions"] as const) setSetting(k, DEFAULTS[k]);
    try { await backend.hfTokenClear(); } catch { /* no token stored */ }
    setNotice(t("set.forget.done"));
  };

  return (
    <div className="page-screen">
      <div className="settings-top"><h1>{t("settings.title")}</h1><span className="muted st-hint">Esc</span><button className="icon-btn" onClick={onBack} aria-label={t("nav.back")} title={t("nav.back")}><Icon name="x" /></button></div>
      <div className="settings">
        <nav className="settings-nav" aria-label={t("settings.title")}>
          <label className="searchbox"><Icon name="search" size={15} /><input type="search" placeholder={t("settings.search")} aria-label={t("settings.search")} value={query} onChange={(e) => setQuery(e.target.value)} /></label>
          {visible.map((sec, i) => (
            <div key={sec.id} className="nav-entry">
              {(i === 0 || visible[i - 1].group !== sec.group) && <div className="nav-group">{t(sec.group)}</div>}
              <button className={"nav-item" + (section?.id === sec.id ? " active" : "")} onClick={() => setActive(sec.id)}><Icon name={SECTION_ICON[sec.id] ?? "dot"} size={16} />{t(sec.title)}</button>
            </div>
          ))}
        </nav>
        <div className="settings-body">
          {section && (
            <div className="settings-pane" key={section.id}>
              <div className="sp-kicker">{t(section.group)}</div>
              <h2><span className="sp-icon"><Icon name={SECTION_ICON[section.id] ?? "dot"} size={20} /></span>{t(section.title)}</h2>
              {section.special === "engine" && <EnginePane onModels={onModels} />}
              {section.fields?.map(renderField)}
              {section.special === "privacy" && (
                <>
                  {(["set.privacy.noTelemetry", "set.privacy.local", "set.privacy.keys", "set.privacy.noFallback", "set.privacy.web"] as const).map((k) => <div className="fact" key={k}>{t(k)}</div>)}
                  <p className="row gap" style={{ justifyContent: "flex-start", flexWrap: "wrap" }}>
                    <button className="btn" onClick={() => void clearAll()}><Icon name="trash" size={15} />{t("set.clearAll")}</button>
                    <button className="btn" onClick={() => void forget()}><Icon name="trash" size={15} />{t("set.forget")}</button>
                    <span className="muted">{notice}</span></p>
                  <p className="muted">{t("set.clearAll.help")}</p>
                  <h3>{t("backup.title")}</h3>
                  <p className="muted">{t("backup.help")}</p>
                  <p className="row gap" style={{ justifyContent: "flex-start" }}>
                    <button className="btn" onClick={() => void backend.exportChats().then((n) => { if (n !== null) toast.ok(t("backup.exported", { n })); }).catch((e) => toast.error(String(e)))}><Icon name="download" size={15} />{t("backup.export")}</button>
                    <button className="btn" onClick={() => void backend.importChats().then(async (n) => { if (n !== null) { toast.ok(t("backup.imported", { n })); await onCleared(); } }).catch((e) => toast.error(String(e)))}><Icon name="plus" size={15} />{t("backup.import")}</button>
                  </p>
                </>
              )}
              {section.special === "diagnostics" && <Diagnostics />}
              {section.special === "hf" && <HfTokenEditor />}
              {section.special === "personas" && <PersonasEditor />}
              {section.special === "memory" && <MemoryEditor />}
              {section.special === "accent" && (
                <div className="setting"><span className="label">{t("set.accent")}</span>
                  <div className="swatches" role="radiogroup" aria-label={t("set.accent")}>
                    {ACCENTS.map((a) => <button key={a.id} role="radio" aria-checked={s.accent === a.id} aria-label={t(`accent.${a.id}` as Key)} title={t(`accent.${a.id}` as Key)} className={"swatch" + (s.accent === a.id ? " on" : "")} style={{ background: a.color }} onClick={() => setSetting("accent", a.id)}>{s.accent === a.id && <Icon name="check" size={14} strokeWidth={3} />}</button>)}
                  </div></div>
              )}
              {section.special === "mcp" && <McpEditor />}
              {section.special === "cloud" && <CloudEditor />}
              {section.special === "hardware" && (
                <>
                  <div className="setting"><span className="label">{t("set.hw.cpu")}</span><span>{hw ? `${hw.cpu_name || "CPU"} · ${t("set.hw.threads", { n: hw.cpu_threads })}` : "…"}</span></div>
                  <div className="setting"><span className="label">{t("set.hw.ram")}</span><span>{hw ? `${(hw.ram_mb / 1024).toFixed(1)} GB` : "…"}</span></div>
                  <div className="setting"><span className="label">{t("set.hw.gpu")}</span><span>{hw ? (hw.gpu_name ? `${hw.gpu_name} · ${(hw.vram_mb / 1024).toFixed(1)} GB` : t("set.hw.none")) : "…"}</span></div>
                </>
              )}
              {section.special === "shortcuts" && (
                <>{([["set.shortcuts.chat", "Ctrl+1"], ["set.shortcuts.code", "Ctrl+2"], ["set.shortcuts.models", "Ctrl+3"], ["set.shortcuts.settings", "Ctrl+4"], ["set.shortcuts.new", "Ctrl+N"], ["set.shortcuts.sidebar", "Ctrl+B"], ["set.shortcuts.palette", "Ctrl+K"], ["set.shortcuts.help", "Ctrl+/"]] as const).map(([k, keys]) => (
                  <div className="setting" key={k}><span className="label">{t(k)}</span><kbd className="pill plain">{keys}</kbd></div>
                ))}</>
              )}
              {section.special === "storage" && <StoragePane />}
              {section.special === "web" && <WebAccessPane />}
              {section.special === "about" && (
                <>
                  <div className="about-card">
                    <img src="/logo.png" alt="" />
                    <div>
                      <div className="about-name">snug<span>bolt</span> <span className="muted mono">{info?.version ?? ""}</span></div>
                      <div className="muted">{t("app.tagline")}</div>
                    </div>
                  </div>
                  <div className="made-card">
                    <div className="label">{t("about.madeBy")}</div>
                    <div className="made-name">Kartik Langwan</div>
                    <div className="muted">{t("about.bio")}</div>
                    <button className="btn sm" style={{ marginTop: 10 }} onClick={() => void openExternal("https://kartiklangwan.runs-on.dev")}><Icon name="globe" size={14} />kartiklangwan.runs-on.dev</button>
                  </div>
                  <div className="setting"><span className="label">{t("set.version")}</span><span>{info?.version ?? "…"}</span></div>
                  <div className="setting"><span className="label">{t("set.install")}</span><span>{info ? (info.runtime === "browser" ? t("set.install.browser") : info.runtime === "web" ? t("set.install.web") : info.portable ? t("set.install.portable") : t("set.install.installed")) : "…"}</span></div>
                  <div className="setting"><span className="label">{t("set.dataFolder")}</span><span className="mono">{info?.data_dir ?? "…"}</span></div>
                  <p className="muted">{t("set.credits", { author: "Kartik Langwan" })}</p>
                </>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
