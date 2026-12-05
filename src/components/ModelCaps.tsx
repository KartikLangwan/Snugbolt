import { Icon } from "../lib/icons";
import { useT } from "../lib/useT";
import { useSettings } from "../lib/settings";
import { grade, scoreFor } from "../lib/toolTest";

/** True when the quick tool check showed this model can really call tools (re-renders when a check finishes). */
export function useToolsOk(id: string, template?: boolean | null): boolean {
  useSettings();
  const sc = scoreFor(id);
  if (sc) return grade(sc) !== "none"; // a real check beats the file header
  return !!template;
}

/** Small capability icons next to a model name (like Jan.ai): can call tools, sees pictures, MoE, efficient architecture. */
export function ModelCaps({ tools, vision, moe, efficient, thinks, effort }: { tools?: boolean; vision?: boolean; moe?: boolean; efficient?: boolean; thinks?: boolean; effort?: boolean }) {
  const t = useT();
  return (
    <span className="caps" data-testid="caps">
      {tools && <span className="cap tools" title={t("cap.tools")} aria-label={t("cap.tools")}><Icon name="wrench" size={13} /></span>}
      {vision && <span className="cap vision" title={t("cap.vision")} aria-label={t("cap.vision")}><Icon name="eye" size={13} /></span>}
      {thinks && <span className="cap think" title={t(effort ? "cap.effort" : "cap.thinks")} aria-label={t(effort ? "cap.effort" : "cap.thinks")}><Icon name="bolt" size={13} /></span>}
      {efficient && <span className="cap eff" title={t("cap.efficient")} aria-label={t("cap.efficient")}><Icon name="layers" size={13} /></span>}
      {moe && <span className="cap moe" title={t("cap.moe")} aria-label={t("cap.moe")}>MoE</span>}
    </span>
  );
}
