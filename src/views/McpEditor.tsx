import { useEffect, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { MCP_PRESETS, emptyConfig, joinArgs, splitArgs, type McpConfig, type McpServerInfo } from "../lib/mcp";
import { cleanError, toast } from "../lib/toast";
import { useT } from "../lib/useT";

/** Settings > Tools (MCP): add servers the model may call. Off by default; every call asks first. */
export function McpEditor() {
  const t = useT();
  const [list, setList] = useState<McpServerInfo[]>([]);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [draft, setDraft] = useState<McpConfig | null>(null);
  const [argText, setArgText] = useState("");
  const [authText, setAuthText] = useState("");
  const [paste, setPaste] = useState("");
  const [showPaste, setShowPaste] = useState(false);

  useEffect(() => { void backend.mcpList().then(setList).catch(() => {}); }, []);

  const configs = list.map((s) => s.config);
  const apply = async (next: McpConfig[]) => {
    setBusy(true);
    try { setList(await backend.mcpSave(next)); } catch (e) { toast.error(cleanError(e)); } finally { setBusy(false); }
  };
  const patch = (name: string, p: Partial<McpConfig>) => void apply(configs.map((c) => (c.name === name ? { ...c, ...p } : c)));

  const startDraft = (c: McpConfig) => { setDraft(c); setArgText(joinArgs(c.args)); setAuthText(""); };
  const saveDraft = async () => {
    if (!draft) return;
    const c: McpConfig = { ...draft, name: draft.name.trim(), args: splitArgs(argText), headers: authText.trim() ? { Authorization: authText.trim() } : {} };
    if (configs.some((x) => x.name.toLowerCase() === c.name.toLowerCase())) { toast.error(t("mcp.dupe")); return; }
    await apply([...configs, c]);
    setDraft(null);
  };
  const doImport = async () => {
    try {
      const found = await backend.mcpImport(paste);
      const fresh = found.filter((f) => !configs.some((c) => c.name.toLowerCase() === f.name.toLowerCase()));
      if (!fresh.length) { toast.info(t("mcp.nothingNew")); return; }
      await apply([...configs, ...fresh]);
      setPaste(""); setShowPaste(false);
      toast.ok(t("mcp.imported", { n: fresh.length }));
    } catch (e) { toast.error(cleanError(e)); }
  };

  return (
    <>
      <p className="muted">{t("mcp.intro")}</p>
      <div className="fact">{t("mcp.warn")}</div>
      {list.length === 0 && !draft && <div className="empty-note">{t("mcp.none")}</div>}
      {list.map((s) => {
        const c = s.config;
        return (
          <div className="mcp-row" key={c.name}>
            <div className="mcp-head">
              <button className="mcp-name" onClick={() => setOpen(open === c.name ? null : c.name)} aria-expanded={open === c.name}>
                <Icon name={open === c.name ? "chevronDown" : "chevronRight"} size={14} /><b>{c.name}</b>
                <span className="muted">{c.kind === "http" ? c.url : [c.command, ...c.args].join(" ")}</span>
              </button>
              <span className={"pill " + (s.error ? "bad" : s.running ? "ok" : "plain")}>
                {busy && c.enabled && !s.running && !s.error ? <><span className="spin" /> {t("mcp.starting")}</> : s.error ? t("mcp.failed") : s.running ? t("mcp.tools", { n: s.tools.length }) : t("mcp.off")}
              </span>
              <button role="switch" aria-checked={c.enabled} aria-label={t("mcp.enable", { name: c.name })} className={"toggle" + (c.enabled ? " on" : "")} disabled={busy} onClick={() => patch(c.name, { enabled: !c.enabled })} />
            </div>
            {s.error && <div className="err-inline">{s.error}</div>}
            {open === c.name && (
              <div className="mcp-body">
                <div className="setting"><div><div className="label">{t("mcp.trusted")}</div><div className="help">{t("mcp.trusted.help")}</div></div>
                  <button role="switch" aria-checked={c.trusted} aria-label={t("mcp.trusted")} className={"toggle" + (c.trusted ? " on" : "")} onClick={() => patch(c.name, { trusted: !c.trusted })} /></div>
                {s.tools.map((tl) => <div className="mcp-tool" key={tl.name}><code>{tl.name}</code><span className="muted">{tl.description}</span></div>)}
                <button className="btn sm" onClick={() => void apply(configs.filter((x) => x.name !== c.name))}><Icon name="trash" size={14} />{t("mcp.remove")}</button>
              </div>
            )}
          </div>
        );
      })}

      {draft ? (
        <div className="mcp-form">
          <div className="seg-mini" role="group" aria-label={t("mcp.type")}>
            <button className={draft.kind === "stdio" ? "on" : ""} onClick={() => setDraft({ ...draft, kind: "stdio" })}>{t("mcp.type.stdio")}</button>
            <button className={draft.kind === "http" ? "on" : ""} onClick={() => setDraft({ ...draft, kind: "http" })}>{t("mcp.type.http")}</button>
          </div>
          <input value={draft.name} placeholder={t("mcp.name")} aria-label={t("mcp.name")} maxLength={30} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          {draft.kind === "stdio" ? (
            <>
              <input value={draft.command} placeholder={t("mcp.command")} aria-label={t("mcp.command")} onChange={(e) => setDraft({ ...draft, command: e.target.value })} />
              <input value={argText} placeholder={t("mcp.args")} aria-label={t("mcp.args")} onChange={(e) => setArgText(e.target.value)} />
            </>
          ) : (
            <>
              <input value={draft.url} placeholder="https://" aria-label={t("mcp.url")} onChange={(e) => setDraft({ ...draft, url: e.target.value })} />
              <input type="password" value={authText} placeholder={t("mcp.auth")} aria-label={t("mcp.auth")} onChange={(e) => setAuthText(e.target.value)} />
            </>
          )}
          <div className="row gap" style={{ justifyContent: "flex-start" }}>
            <button className="btn-primary" disabled={busy || !draft.name.trim()} onClick={() => void saveDraft()}>{busy ? <span className="spin" /> : null}{t("mcp.add")}</button>
            <button className="btn" onClick={() => setDraft(null)}>{t("chat.edit.cancel")}</button>
          </div>
        </div>
      ) : (
        <div className="mcp-add">
          <button className="btn" onClick={() => startDraft(emptyConfig("stdio"))}><Icon name="plus" size={14} />{t("mcp.addServer")}</button>
          <button className="btn" onClick={() => setShowPaste((v) => !v)}>{t("mcp.import")}</button>
          {MCP_PRESETS.map((p) => (
            <button className="btn sm" key={p.id} onClick={() => startDraft({ ...emptyConfig("stdio"), name: p.name, command: p.command, args: p.args })} title={[p.command, ...p.args].join(" ")}>{t(`mcp.preset.${p.id}` as never)}</button>
          ))}
        </div>
      )}
      {showPaste && (
        <div className="mcp-form">
          <textarea rows={6} value={paste} placeholder={'{"mcpServers": {"files": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "C:\\\\Projects"]}}}'} aria-label={t("mcp.import")} onChange={(e) => setPaste(e.target.value)} />
          <div className="row gap" style={{ justifyContent: "flex-start" }}><button className="btn-primary" disabled={!paste.trim() || busy} onClick={() => void doImport()}>{t("mcp.import.go")}</button></div>
        </div>
      )}
    </>
  );
}
