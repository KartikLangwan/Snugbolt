import { useState } from "react";
import { Icon } from "../lib/icons";
import type { TodoItem } from "../lib/todo";
import { useT } from "../lib/useT";

/** The model's live task list, above the message box in Code mode. */
export function TodoStrip({ items }: { items: TodoItem[] }) {
  const t = useT();
  const [open, setOpen] = useState(true);
  if (items.length === 0) return null;
  const done = items.filter((i) => i.state === "done").length;
  return (
    <div className={"todo-strip" + (done === items.length ? " all" : "")}>
      <button className="todo-head" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        <Icon name={open ? "chevronDown" : "chevronRight"} size={14} /><b>{t("todo.title")}</b>
        <span className="muted">{t("todo.progress", { done, total: items.length })}</span>
        <span className="todo-bar"><i style={{ width: Math.round((done / items.length) * 100) + "%" }} /></span>
      </button>
      {open && (
        <ul className="todo-list">
          {items.map((i, n) => (
            <li key={n} className={i.state}>
              <span className="todo-box">{i.state === "done" ? <Icon name="check" size={12} strokeWidth={3} /> : i.state === "doing" ? <span className="spin" /> : null}</span>
              <span className="todo-text">{i.text}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
