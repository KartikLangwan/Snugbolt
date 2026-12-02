import { useEffect, useState } from "react";
import { Icon, type IconName } from "../lib/icons";
import { parseTodo } from "../lib/todo";
import type { ToolCard } from "../lib/types";
import { FileActions } from "./FileActions";
import { useT } from "../lib/useT";
import { usePicture } from "./Messages";

/** A browser screenshot on its tool card, always visible (like Claude shows what it looked at). Click to see it full size. */
function Screenshot({ name, title, small }: { name: string; title: string; small?: boolean }) {
  const t = useT();
  const { url, missing } = usePicture(name);
  const [big, setBig] = useState(false);
  useEffect(() => {
    if (!big) return;
    const k = (e: KeyboardEvent) => { if (e.key === "Escape") setBig(false); };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [big]);
  if (missing) return <div className="tc-shot-missing muted">{t("shot.missing")}</div>;
  if (!url) return <div className="tc-shot loading" />;
  return (
    <>
      <button className={"tc-shot" + (small ? " small" : "")} onClick={() => setBig(true)} title={t("shot.enlarge")} aria-label={t("shot.enlarge")} data-testid="tool-screenshot">
        <img src={url} alt={title || t("shot.alt")} />
      </button>
      {big && (
        <div className="lightbox" role="dialog" aria-modal="true" aria-label={t("shot.alt")} onClick={() => setBig(false)}>
          <img src={url} alt={title || t("shot.alt")} />
          <button className="lightbox-x" onClick={() => setBig(false)} aria-label={t("shot.close")}><Icon name="x" size={18} /></button>
        </div>
      )}
    </>
  );
}

/** The words of a command that look like file paths (shown under "More info" so nothing is hidden before approving). */
export function pathsIn(cmd: string): string[] {
  const out: string[] = [];
  for (const w of cmd.split(/[\s;&|<>()]+/)) {
    const x = w.replace(/^["']|["']$/g, "");
    if (x && !x.startsWith("-") && (/[\\/]/.test(x) || /^[A-Za-z]:/.test(x) || x === ".." || x.startsWith("~")) && !out.includes(x)) out.push(x);
  }
  return out;
}

const ICON: Record<string, IconName> = {
  read_file: "file", list_dir: "folder", glob: "search", grep: "search", edit_file: "edit", write_file: "edit",
  run_command: "terminal", todo: "check", run_code: "code", web_search: "search", fetch_page: "globe", calculator: "bolt", browser_open: "browser", browser_read: "browser", browser_click: "browser", browser_type: "browser", browser_screenshot: "image",
  browser_tab: "layers", browser_scroll: "chevronDown", browser_press: "command", project_map: "layers", helper: "cpu",
};

export function ToolCardView({ card, onDecide, onUndo }: { card: ToolCard; onDecide: (id: string, allow: boolean) => void; onUndo?: (id: string) => void }) {
  const t = useT();
  const pending = card.status === "pending_approval";
  const [open, setOpen] = useState(pending);
  const [more, setMore] = useState(false);
  const hasDiff = !!card.diff?.length;
  const isCmd = card.name === "run_command";
  const isCode = card.name === "run_code";
  const isTodo = card.name === "todo";
  const detail = hasDiff || !!card.output || isCmd || isCode || isTodo;
  const changed = card.diff ? card.diff.filter((l) => l.kind !== "ctx").length : 0;
  const show = open || pending;

  const status =
    card.status === "running" ? <span className="spin" aria-label={t("tool.running")} />
    : card.status === "done" ? <Icon name="check" size={15} />
    : card.status === "rejected" ? <Icon name="x" size={15} />
    : card.status === "undone" ? <Icon name="refresh" size={15} />
    : card.status === "error" ? <Icon name="alert" size={15} />
    : <Icon name="eye" size={15} />;

  return (
    <div className={"toolcard " + card.status}>
      <button className="tc-head" onClick={() => detail && setOpen((o) => !o)} aria-expanded={show}>
        <span className="tc-ico"><Icon name={ICON[card.name] ?? "bolt"} size={15} /></span>
        <span className="tc-sum">{card.summary ?? card.name}</span>
        {changed > 0 && <span className="muted tc-meta">{t("tool.changed", { n: changed })}</span>}
        <span className={"tc-state " + card.status}>{pending ? t("tool.waiting") : card.status === "rejected" ? t("tool.rejected") : card.status === "error" ? t("tool.error") : card.status === "undone" ? t("tool.undone") : ""}</span>
        <span className="tc-status">{status}</span>
        {detail && <Icon name={show ? "chevronDown" : "chevronRight"} size={14} />}
      </button>
      {card.image && <Screenshot name={card.image} title={card.summary ?? ""} small={card.name !== "browser_screenshot"} />}
      {(card.name === "edit_file" || card.name === "write_file") && card.status === "done" && card.args.path && <div className="tc-files"><span className="muted tn">{card.args.path}</span><FileActions path={card.args.path} /></div>}
      {show && detail && (
        <div className="tc-body">
          {isCode && <pre className="cmd code">{card.args.code}</pre>}
          {isTodo && <ul className="todo-list inline">{parseTodo(card.args.items ?? "").map((i, n) => <li key={n} className={i.state}><span className="todo-box">{i.state === "done" ? <Icon name="check" size={12} strokeWidth={3} /> : null}</span><span className="todo-text">{i.text}</span></li>)}</ul>}
          {isCmd && <pre className="cmd"><span className="prompt">$</span> {card.args.command}</pre>}
          {isCmd && card.args.folder && <div className="tc-where muted" data-testid="tc-folder"><Icon name="folder" size={13} /> {t("tool.runsIn")} <span className="mono">{card.args.folder}</span></div>}
          {pending && (isCmd || card.name === "edit_file" || card.name === "write_file") && (
            <>
              <button className="link-btn tc-more" onClick={() => setMore((m) => !m)} aria-expanded={more} data-testid="tc-more"><Icon name={more ? "chevronDown" : "chevronRight"} size={12} />{t("tool.moreInfo")}</button>
              {more && (
                <dl className="tc-info" data-testid="tc-info">
                  {isCmd && <><dt>{t("tool.info.command")}</dt><dd><pre className="cmd wrap">{card.args.command}</pre></dd><dt>{t("tool.info.folder")}</dt><dd className="mono">{card.args.folder ?? "-"}</dd><dt>{t("tool.info.paths")}</dt><dd className="mono">{pathsIn(card.args.command ?? "").join("\n") || t("tool.info.none")}</dd></>}
                  {!isCmd && <><dt>{t("tool.info.file")}</dt><dd className="mono">{card.args.path}</dd></>}
                  <dt>{t("tool.info.rules")}</dt><dd>{t("tool.info.rules.text")}</dd>
                </dl>
              )}
            </>
          )}
          {hasDiff && <div className="diff" role="table">{card.diff!.map((l, i) => <div key={i} className={"dl " + l.kind}><span className="sign">{l.kind === "add" ? "+" : l.kind === "del" ? "−" : " "}</span><span className="tx">{l.text || " "}</span></div>)}</div>}
          {!hasDiff && !isTodo && card.output && <pre className="out">{card.output}</pre>}
        </div>
      )}
      {card.status === "done" && hasDiff && onUndo && (
        <div className="tc-actions"><button className="btn sm" onClick={() => onUndo(card.id)}><Icon name="refresh" size={13} />{t("tool.undo")}</button></div>
      )}
      {pending && (
        <div className="tc-actions">
          <button className="btn-primary sm" onClick={() => onDecide(card.id, true)}><Icon name="check" size={14} />{t("tool.approve")}</button>
          <button className="btn sm" onClick={() => onDecide(card.id, false)}>{t("tool.reject")}</button>
        </div>
      )}
    </div>
  );
}
