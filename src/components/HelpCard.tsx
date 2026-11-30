import { importModel, refresh } from "../lib/engineStore";
import { openExternal } from "../lib/external";
import { Icon } from "../lib/icons";
import { useT } from "../lib/useT";

/** Shown where a model slot or list would otherwise be empty: where to find models, how to bring your own, and the website. */
export function HelpCard({ label, onSearch, testId = "rec-empty" }: { label?: string; onSearch?: () => void; testId?: string }) {
  const t = useT();
  return (
    <div className="rec-card help" data-testid={testId}>
      {label && <div className="rc-top"><span className="rc-role">{label}</span></div>}
      <div className="rc-name">{t("rec.help.title")}</div>
      <div className="muted rc-note">{t("rec.help.text")}</div>
      <div className="row gap" style={{ justifyContent: "flex-start", flexWrap: "wrap" }}>
        {onSearch && <button className="btn sm" onClick={onSearch}><Icon name="search" size={13} />{t("rec.help.search")}</button>}
        <button className="btn sm" onClick={() => void importModel().then((f) => { if (f) void refresh(); })}><Icon name="plus" size={13} />{t("rec.help.import")}</button>
        <button className="link-btn" onClick={() => void openExternal("https://kartiklangwan.runs-on.dev")}>{t("rec.help.site")}</button>
      </div>
    </div>
  );
}
