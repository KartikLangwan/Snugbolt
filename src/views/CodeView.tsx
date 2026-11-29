import { useT } from "../lib/useT";

export function CodeView() {
  const t = useT();
  return (
    <div className="page">
      <div className="code-hero">
        <h2>{t("code.title")}</h2>
        <p className="muted">{t("code.sub")}</p>
        <p>
          <button className="btn-primary" disabled>{t("code.pickFolder")}</button>{" "}
          <span className="pill warn">{t("code.comingPhase")}</span>
        </p>
      </div>
      <div className="code-grid">
        {(["code.safety1", "code.safety2", "code.safety3"] as const).map((k) => (
          <div key={k} className="card"><div className="fact">{t(k)}</div></div>
        ))}
      </div>
      <div className="code-mock" aria-hidden="true">
        <div className="tree">src/<br />&nbsp;&nbsp;main.rs<br />&nbsp;&nbsp;lib.rs<br />Cargo.toml</div>
        <div className="diff">
          <span className="del">- let n = items.len();</span>
          <span className="add">+ let n = items.iter().filter(|i| i.ok).count();</span>
        </div>
      </div>
    </div>
  );
}
