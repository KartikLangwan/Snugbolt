import { useRef, useState } from "react";
import { backend } from "../lib/backend";
import { Icon } from "../lib/icons";
import { cleanError, toast } from "../lib/toast";
import { useT } from "../lib/useT";

/** Open / Show in Explorer / Copy path for a file of the project. When it cannot be opened (deleted, no app for it) the reason
 *  is shown with "Open in Explorer" (its folder) and Retry. */
export function FileActions({ path, root }: { path: string; root?: string }) {
  const t = useT();
  const [err, setErr] = useState("");
  const last = useRef<"open" | "reveal">("open");
  const run = async (how: "open" | "reveal") => {
    last.current = how; setErr("");
    try { await backend.openPath(path, how, root); } catch (e) { setErr(cleanError(e)); }
  };
  const copy = async () => { try { await navigator.clipboard.writeText(path); toast.ok(t("file.copied")); } catch (e) { toast.error(cleanError(e)); } };
  return (
    <>
      <span className="fa" onClick={(e) => e.stopPropagation()}>
        <button className="icon-btn" onClick={() => void run("open")} title={t("file.open")} aria-label={t("file.open")} data-testid="file-open"><Icon name="file" size={13} /></button>
        <button className="icon-btn" onClick={() => void run("reveal")} title={t("file.reveal")} aria-label={t("file.reveal")} data-testid="file-reveal"><Icon name="folderOpen" size={13} /></button>
        <button className="icon-btn" onClick={() => void copy()} title={t("file.copy")} aria-label={t("file.copy")}><Icon name="copy" size={13} /></button>
      </span>
      {err && (
        <div className="err-inline fa-err" role="alert" data-testid="file-err">
          {err}
          <div className="row gap" style={{ justifyContent: "flex-start", marginTop: 6 }}>
            <button className="btn sm" onClick={() => void run("reveal")}><Icon name="folderOpen" size={13} />{t("file.openFolder")}</button>
            <button className="btn sm" onClick={() => void run(last.current)}><Icon name="refresh" size={13} />{t("file.retry")}</button>
          </div>
        </div>
      )}
    </>
  );
}
