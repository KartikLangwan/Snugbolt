import { useMemo, useState } from "react";
import { backend, type AppInfo } from "../lib/backend";
import { LANGUAGES, type Key, type Lang } from "../i18n";
import { setSetting, useSettings, type Settings, type Theme } from "../lib/settings";
import { useT } from "../lib/useT";

type Field =
  | { kind: "toggle"; setting: keyof Settings; label: Key; phase?: number }
  | { kind: "select"; setting: keyof Settings; label: Key; help?: Key; options: { value: string; label: Key | string }[]; phase?: number }
  | { kind: "number"; setting: keyof Settings; label: Key; phase?: number }
  | { kind: "text" | "password"; setting: string; label: Key; phase?: number };

interface Section { id: string; title: Key; fields?: Field[]; special?: "privacy" | "shortcuts" | "advanced" | "hardware" }

const SECTIONS: Section[] = [
  { id: "general", title: "settings.general", fields: [
    { kind: "select", setting: "lang", label: "set.language", help: "set.language.help", options: LANGUAGES.map((l) => ({ value: l.id, label: l.label })) },
    { kind: "select", setting: "theme", label: "set.theme", options: [
      { value: "system", label: "set.theme.system" }, { value: "light", label: "set.theme.light" }, { value: "dark", label: "set.theme.dark" }] },
    { kind: "toggle", setting: "startup", label: "set.startup", phase: 6 },
    { kind: "toggle", setting: "tray", label: "set.tray", phase: 6 },
  ] },
  { id: "models", title: "settings.models", fields: [
    { kind: "text", setting: "defaultModel", label: "set.defaultModel", phase: 2 },
    { kind: "number", setting: "context", label: "set.context", phase: 2 },
    { kind: "select", setting: "gpuLayers", label: "set.gpuLayers", options: [{ value: "auto", label: "set.gpuLayers.auto" }], phase: 2 },
    { kind: "number", setting: "threads", label: "set.threads", phase: 2 },
    { kind: "toggle", setting: "flash", label: "set.flash", phase: 2 },
    { kind: "number", setting: "idleUnload", label: "set.idleUnload", phase: 2 },
  ] },
  { id: "chat", title: "settings.chat", fields: [
    { kind: "number", setting: "temperature", label: "set.temperature", phase: 2 },
    { kind: "toggle", setting: "autoTitle", label: "set.autoTitle" },
    { kind: "toggle", setting: "enterSends", label: "set.enterSends" },
    { kind: "toggle", setting: "showTps", label: "set.showTps", phase: 2 },
  ] },
  { id: "search", title: "settings.webSearch", fields: [
    { kind: "toggle", setting: "webSearch", label: "set.searchEnabled" },
    { kind: "select", setting: "searchEngine", label: "set.searchEngine", options: [
      { value: "duckduckgo", label: "DuckDuckGo" }, { value: "exa", label: "Exa" }, { value: "tavily", label: "Tavily" }, { value: "brave", label: "Brave" }, { value: "searxng", label: "SearXNG" }], phase: 4 },
    { kind: "number", setting: "searchResults", label: "set.searchResults", phase: 4 },
  ] },
  { id: "api", title: "settings.api", fields: [
    { kind: "text", setting: "apiBaseUrl", label: "set.apiBaseUrl", phase: 5 },
    { kind: "password", setting: "apiKey", label: "set.apiKey", phase: 5 },
    { kind: "toggle", setting: "cloudWarn", label: "set.cloudWarn", phase: 5 },
  ] },
  { id: "hf", title: "settings.hf", fields: [
    { kind: "password", setting: "hfToken", label: "set.hfToken", phase: 3 },
    { kind: "text", setting: "hfFolder", label: "set.hfFolder", phase: 3 },
  ] },
  { id: "privacy", title: "settings.privacy", special: "privacy" },
  { id: "code", title: "settings.code", fields: [{ kind: "toggle", setting: "approvals", label: "set.approvals", phase: 7 }] },
  { id: "hardware", title: "settings.hardware", special: "hardware" },
  { id: "network", title: "settings.network", fields: [{ kind: "text", setting: "proxy", label: "set.proxy", phase: 4 }] },
  { id: "shortcuts", title: "settings.shortcuts", special: "shortcuts" },
  { id: "advanced", title: "settings.advanced", special: "advanced" },
];

export function SettingsView({ info, onCleared }: { info: AppInfo | null; onCleared: () => void | Promise<void> }) {
  const t = useT();
  const s = useSettings();
  const [active, setActive] = useState("general");
  const [query, setQuery] = useState("");
  const [notice, setNotice] = useState("");

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return SECTIONS;
    return SECTIONS.filter((sec) => t(sec.title).toLowerCase().includes(q) || sec.fields?.some((f) => t(f.label).toLowerCase().includes(q)));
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
          {f.options.map((o) => <option key={o.value} value={o.value}>{o.label.includes(".") ? t(o.label as Key) : o.label}</option>)}
        </select>
      );
    } else if (f.kind === "number") {
      control = <input type="number" aria-label={t(f.label)} disabled={disabled} value={Number(val ?? 0)} onChange={(e) => setSetting(f.setting as string, Number(e.target.value))} />;
    } else {
      control = <input type={f.kind} aria-label={t(f.label)} disabled={disabled} value={String(val ?? "")} onChange={(e) => setSetting(f.setting, e.target.value)} />;
    }
    return (
      <div className="setting" key={String(f.setting)}>
        <div>
          <div className="label">{t(f.label)} {disabled && <span className="pill warn">{t("settings.phase", { n: f.phase! })}</span>}</div>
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

  return (
    <div className="settings">
      <nav className="settings-nav" aria-label={t("settings.title")}>
        <input type="search" placeholder={t("settings.search")} aria-label={t("settings.search")} value={query} onChange={(e) => setQuery(e.target.value)} />
        {visible.map((sec) => (
          <button key={sec.id} className={"rail-btn" + (section?.id === sec.id ? " active" : "")} onClick={() => setActive(sec.id)}>{t(sec.title)}</button>
        ))}
      </nav>
      <div className="settings-body">
        {section && (
          <div style={{ maxWidth: 720 }}>
            <h2>{t(section.title)}</h2>
            {section.fields?.map(renderField)}
            {section.special === "privacy" && (
              <>
                {(["set.privacy.noTelemetry", "set.privacy.local", "set.privacy.keys", "set.privacy.noFallback"] as const).map((k) => <div className="fact" key={k}>{t(k)}</div>)}
                <p><button className="btn" onClick={() => void clearAll()}>{t("set.clearAll")}</button> <span className="muted">{notice}</span></p>
              </>
            )}
            {section.special === "hardware" && <p className="muted"><span className="pill warn">{t("settings.phase", { n: 2 })}</span></p>}
            {section.special === "shortcuts" && (
              <>
                {([["set.shortcuts.chat", "Ctrl+1"], ["set.shortcuts.code", "Ctrl+2"], ["set.shortcuts.models", "Ctrl+3"], ["set.shortcuts.settings", "Ctrl+4"], ["set.shortcuts.new", "Ctrl+N"]] as const).map(([k, keys]) => (
                  <div className="setting" key={k}><span className="label">{t(k)}</span><kbd className="pill plain">{keys}</kbd></div>
                ))}
              </>
            )}
            {section.special === "advanced" && (
              <>
                <div className="setting"><span className="label">{t("set.version")}</span><span>{info?.version ?? "…"}</span></div>
                <div className="setting"><span className="label">{t("set.mode")}</span><span>{info ? (info.runtime === "browser" ? t("set.mode.browser") : info.portable ? t("set.mode.portable") : t("set.mode.installed")) : "…"}</span></div>
                <p className="muted">{t("set.credits", { author: "Kartik Langwan" })}</p>
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
