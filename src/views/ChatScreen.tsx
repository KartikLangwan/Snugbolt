import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Composer } from "../components/Composer";
import { AiMsg, ErrorRow, SourcesRow, ThinkBlock, UserMsg } from "../components/Messages";
import { ModelPicker } from "../components/ModelPicker";
import { PosturePicker } from "../components/PosturePicker";
import { TodoStrip } from "../components/TodoStrip";
import { latestTodo } from "../lib/todo";
import { RightPanel, type PanelTab } from "../components/RightPanel";
import type { AgentRun } from "../components/Terminal";
import { ToolCardView } from "../components/ToolCardView";
import { MAX_IMAGES, downscale, imageMarkers, withImages } from "../lib/images";
import { MAX_FILES, MAX_TOTAL_CHARS, attachmentBlocks, attachmentTokens, totalChars, withAttachments, type Attachment } from "../lib/attachments";
import { buildInstructions, parsePersonas } from "../lib/instructions";
import { backend, inTauri } from "../lib/backend";
import { chatToMarkdown, safeFileName } from "../lib/exportChat";
import { cleanError, toast } from "../lib/toast";
import { Icon } from "../lib/icons";
import { setSetting, useSettings } from "../lib/settings";
import { CloudWarning } from "../components/CloudWarning";
import { parseActive, resolveActive, type ProviderInfo } from "../lib/cloud";
import { applyEvent, changesFromItems, itemsFromMessages } from "../lib/stream";
import type { EngineStatus, Hardware, Item, LocalModel, Mode, Posture } from "../lib/types";
import type { Key } from "../i18n";
import { useT } from "../lib/useT";

interface Props {
  mode: Mode;
  chatId: number | null;
  title: string;
  onChatCreated: (id: number) => void | Promise<void>;
  onChanged: () => void | Promise<void>;
  engine: EngineStatus;
  models: LocalModel[];
  hw: Hardware | null;
  loadingId: string | null;
  onLoad: (m: LocalModel) => void;
  onUnload: () => void;
  onManage: () => void;
  refreshEngine: () => Promise<void>;
  onNewChat: () => void;
  workspaces: string[];
  onAddFolder: () => void;
  onRemoveFolder: (p: string) => void;
}

export function ChatScreen(p: Props) {
  const t = useT();
  const s = useSettings();
  const [items, setItems] = useState<Item[]>([]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const idRef = useRef<number | null>(p.chatId);
  const runRef = useRef(0); // identifies the current answer; events from older answers are ignored
  const busyRef = useRef(false);
  const [panelTab, setPanelTab] = useState<PanelTab>("files");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [pictures, setPictures] = useState<{ name: string; url: string }[]>([]);
  const picCount = useRef(0);
  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [cloudAsk, setCloudAsk] = useState<{ provider: string; model: string; resolve: (ok: boolean) => void } | null>(null);
  useEffect(() => { void backend.cloudList().then(setProviders).catch(() => {}); }, []);
  const cloudSel = useMemo(() => resolveActive(parseActive(s.activeCloud), providers), [s.activeCloud, providers]);
  // A cloud model whose provider or key is gone is dropped here, out loud, instead of being used or replaced silently.
  useEffect(() => {
    if (providers.length > 0 || !s.activeCloud) { if (s.activeCloud && !cloudSel && providers.length > 0) { setSetting("activeCloud", ""); toast.info(t("cloud.dropped")); } }
  }, [providers, cloudSel, s.activeCloud, t]);
  const [focusTick, setFocusTick] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const posture = (["plan", "ask", "accept_edits", "full"].includes(s.posture) ? s.posture : "ask") as Posture;
  const isCode = p.mode === "code";

  // First mount: load the open chat's history.
  useEffect(() => {
    if (p.chatId !== null) void backend.listMessages(p.chatId).then((m) => setItems(itemsFromMessages(m)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // The parent switched chats (not the one we just created ourselves).
  useEffect(() => {
    if (p.chatId === idRef.current) return;
    idRef.current = p.chatId;
    if (busyRef.current) { runRef.current++; busyRef.current = false; void backend.cancelChat(); }
    setBusy(false);
    if (p.chatId === null) setItems([]);
    else void backend.listMessages(p.chatId).then((m) => setItems(itemsFromMessages(m)));
  }, [p.chatId]);

  // Leaving the screen (mode switch, settings, models) while answering stops the answer.
  useEffect(() => () => { if (busyRef.current) { runRef.current++; void backend.cancelChat(); } }, []);

  useEffect(() => { if (stick.current) scroller.current?.scrollTo({ top: scroller.current.scrollHeight }); }, [items]);
  const onScroll = () => {
    const el = scroller.current;
    if (el) stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
  };

  const visionOk = !!p.models.find((m) => m.id === p.engine.model)?.vision;
  const addPictures = useCallback(async (sources: (Blob | string)[]) => {
    for (const src of sources) {
      if (picCount.current >= MAX_IMAGES) { toast.info(t("pic.tooMany", { n: MAX_IMAGES })); break; }
      picCount.current++;
      try {
        const url = await downscale(src);
        const name = await backend.saveImage(url);
        setPictures((cur) => [...cur, { name, url }]);
      } catch (e) { picCount.current--; toast.error(cleanError(e)); }
    }
    if (!visionOk) toast.info(t("pic.noVision"));
  }, [t, visionOk]);

  const addPaths = useCallback(async (all: string[]) => {
    const isPic = (x: string) => /\.(png|jpe?g|webp|gif|bmp)$/i.test(x);
    const picPaths = all.filter(isPic);
    const paths = all.filter((x) => !isPic(x));
    if (picPaths.length) {
      const urls: string[] = [];
      for (const pp of picPaths) { try { urls.push(await backend.readImagePath(pp)); } catch (e) { toast.error(cleanError(e)); } }
      if (urls.length) await addPictures(urls);
    }
    const added: Attachment[] = [];
    for (const path of paths) {
      try { added.push(await backend.readAttachment(path)); } catch (e) { toast.error(cleanError(e)); }
    }
    if (!added.length) return;
    setAttachments((cur) => {
      const merged = [...cur, ...added];
      if (merged.length > MAX_FILES) { toast.info(t("attach.tooMany", { n: MAX_FILES })); return cur; }
      if (totalChars(merged) > MAX_TOTAL_CHARS) { toast.info(t("attach.tooBig")); return cur; }
      if (attachmentTokens(merged) > Number(s.context) * 0.5) toast.info(t("attach.large"));
      return merged;
    });
  }, [t, s.context, addPictures]);

  const attach = useCallback(async () => {
    try { const paths = await backend.pickFiles(); if (paths.length) await addPaths(paths); } catch (e) { toast.error(cleanError(e)); }
  }, [addPaths]);

  // Drag documents onto the window (desktop app only).
  useEffect(() => {
    if (!inTauri) return;
    let un: (() => void) | undefined;
    let dead = false;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) => getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "drop") void addPaths(e.payload.paths);
    })).then((f) => { if (dead) f(); else un = f; }).catch(() => {});
    return () => { dead = true; un?.(); };
  }, [addPaths]);

  const exportChat = useCallback(async () => {
    try {
      if (await backend.saveText(safeFileName(p.title), chatToMarkdown(p.title, items))) toast.ok(t("chat.exported"));
    } catch (e) { toast.error(cleanError(e)); }
  }, [p.title, items, t]);

  const send = useCallback(async (opts: { regenerate?: boolean; edit?: { from: number; text: string } } = {}) => {
    const regenerate = !!opts.regenerate;
    const typed = input.trim();
    if (busyRef.current || p.loadingId !== null) return;
    if (!regenerate && !opts.edit && !typed && attachments.length === 0 && pictures.length === 0) return;
    const text = opts.edit ? opts.edit.text : regenerate ? typed : withImages(withAttachments(typed || (pictures.length ? t("pic.default") : t("attach.default")), attachments), pictures.map((x) => x.name));
    const lastUser = [...items].reverse().find((i) => i.kind === "user");
    const sendText = regenerate ? (lastUser?.kind === "user" ? lastUser.text : "") : text;
    if (regenerate && !sendText) return;
    if (cloudSel && s.cloudWarn && !s.cloudWarned) {
      // Warn once, before anything leaves this PC.
      const ok = await new Promise<boolean>((resolve) => setCloudAsk({ provider: cloudSel.info.provider.name, model: cloudSel.model, resolve }));
      setCloudAsk(null);
      if (!ok) return;
      setSetting("cloudWarned", true);
    }
    stick.current = true;
    busyRef.current = true;
    setBusy(true);
    const run = ++runRef.current;
    const live = (fn: () => void) => { if (runRef.current === run) fn(); };
    try {
      let cid = idRef.current;
      if (regenerate) {
        // Drop the old answer from the screen; Rust drops it from storage.
        setItems((x) => { const i = x.map((y) => y.kind === "user").lastIndexOf(true); return i >= 0 ? x.slice(0, i + 1) : x; });
      } else if (opts.edit) {
        // Drop the old message and everything after it from the screen; Rust drops it from storage.
        setItems((x) => { const i = x.findIndex((y) => y.kind === "user" && y.id === opts.edit!.from); return [...(i >= 0 ? x.slice(0, i) : x), { kind: "user", key: "u" + Date.now(), text }]; });
      } else {
        setInput("");
        setAttachments([]);
        setPictures([]);
        picCount.current = 0;
        if (cid === null) {
          const c = await backend.createChat(s.autoTitle ? (typed || attachments[0]?.name || t("chat.untitled")).slice(0, 40) : t("chat.untitled"), p.mode);
          cid = c.id;
          idRef.current = c.id;
          await p.onChatCreated(c.id);
        }
        setItems((x) => [...x, { kind: "user", key: "u" + Date.now(), text }]);
      }
      if (cid === null) return;
      await backend.chatSend(
        { chatId: cid, mode: p.mode, text: sendText, posture, date: new Date().toISOString().slice(0, 10), temperature: Number(s.temperature) || 0.7, web: s.webSearch, searchEngine: String(s.searchEngine), regenerate, editFrom: opts.edit?.from, maxSteps: Number(s.maxSteps) || 20, cmdTimeoutSecs: Number(s.cmdTimeout) || 120, projectInstructions: !!s.projectInstructions, think: (["auto", "on", "off"].includes(s.thinking) ? s.thinking : "auto") as "auto" | "on" | "off", interpreter: !!s.interpreter, cloud: cloudSel ? { provider: cloudSel.info.provider.id, model: cloudSel.model } : undefined, customInstructions: buildInstructions({ customInstructions: String(s.customInstructions || ""), personas: String(s.personas || ""), activePersona: String(s.activePersona || ""), memoryOn: !!s.memoryOn, memory: String(s.memory || "[]") }) },
        (ev) => live(() => setItems((x) => applyEvent(x, ev, cloudSel ? `cloud:${cloudSel.info.provider.name}` : "local"))),
      );
    } catch (e) {
      live(() => setItems((x) => applyEvent(x, { type: "error", message: cleanError(e) })));
    } finally {
      if (runRef.current === run) { busyRef.current = false; setBusy(false); }
      await p.onChanged();
      await p.refreshEngine(); // the engine may have stopped; keep the model indicator honest
    }
  }, [input, items, attachments, pictures, cloudSel, s.cloudWarn, s.cloudWarned, s.autoTitle, s.temperature, s.webSearch, s.searchEngine, s.maxSteps, s.cmdTimeout, s.projectInstructions, s.thinking, s.interpreter, s.customInstructions, s.personas, s.activePersona, s.memoryOn, s.memory, posture, p, t]);

  const agentRuns = useMemo<AgentRun[]>(() => items.flatMap((i) => (i.kind === "tool" && i.card.name === "run_command" && (i.card.status === "done" || i.card.status === "error") ? [{ id: i.card.id, command: i.card.args.command ?? "", output: i.card.output ?? "", ok: i.card.status === "done" }] : [])), [items]);

  const undo = useCallback(async (cardId: string) => {
    const cid = idRef.current;
    if (cid === null) return;
    try {
      await backend.undoEdit(cid, cardId);
      setItems((x) => x.map((it) => (it.kind === "tool" && it.card.id === cardId ? { ...it, card: { ...it.card, status: "undone" as const } } : it)));
      toast.ok(t("toast.undone"));
    } catch (e) { toast.error(cleanError(e)); }
  }, [t]);

  const todos = useMemo(() => latestTodo(items), [items]);

  // Undo every applied edit of this session, newest first, so files return to how they were before the agent started.
  const undoAll = useCallback(async () => {
    const cid = idRef.current;
    if (cid === null) return;
    const ids = items.flatMap((it) => (it.kind === "tool" && it.card.status === "done" && (it.card.name === "edit_file" || it.card.name === "write_file") ? [it.card.id] : [])).reverse();
    let ok = 0;
    for (const id of ids) {
      try { await backend.undoEdit(cid, id); ok++; setItems((x) => x.map((it) => (it.kind === "tool" && it.card.id === id ? { ...it, card: { ...it.card, status: "undone" as const } } : it))); }
      catch (e) { toast.error(cleanError(e)); break; }
    }
    if (ok) toast.ok(t("changes.undoAll.done", { n: ok }));
  }, [items, t]);

  const slash = useCallback((id: string) => {
    if (id === "plan" || id === "ask" || id === "accept_edits" || id === "full") setSetting("posture", id);
    else if (id === "clear") p.onNewChat();
    else if (id === "terminal") { setSetting("rightPanel", true); setPanelTab("terminal"); }
  }, [p]);

  const personas = useMemo(() => parsePersonas(String(s.personas || "")), [s.personas]);

  const editMessage = useCallback((it: Extract<Item, { kind: "user" }>, newBody: string) => {
    if (it.id === undefined || busyRef.current) return;
    const blocks = attachmentBlocks(it.text);
    const pics = imageMarkers(it.text);
    void send({ edit: { from: it.id, text: [[newBody.trim(), blocks].filter(Boolean).join("\n\n"), pics].filter(Boolean).join("\n") } });
  }, [send]);

  const lastAiIdx = useMemo(() => items.map((i) => i.kind === "ai").lastIndexOf(true), [items]);
  const changes = useMemo(() => changesFromItems(items), [items]);
  const noFolder = isCode && p.workspaces.length === 0;
  const empty = items.length === 0;
  const needsSetup = !p.engine.installed || p.models.length === 0;

  const composer = (
    <Composer
      value={input} onChange={setInput} onSend={() => void send()} onStop={() => void backend.cancelChat()} busy={busy}
      placeholder={isCode ? t("chat.placeholderCode") : t("chat.placeholder")}
      webOn={s.webSearch} onToggleWeb={() => setSetting("webSearch", !s.webSearch)}
      interpreterOn={!!s.interpreter} onToggleInterpreter={() => setSetting("interpreter", !s.interpreter)}
      thinking={String(s.thinking)} onThinking={(m) => setSetting("thinking", m)}
      personas={personas} activePersona={String(s.activePersona || "")} onPersona={(id) => setSetting("activePersona", id)}
      attachments={attachments} pictures={pictures} onPictures={(f) => void addPictures(f)} onRemovePicture={(i) => { setPictures((a) => a.filter((_, j) => j !== i)); picCount.current = Math.max(0, picCount.current - 1); }} onAttach={() => void attach()} onRemoveAttachment={(i) => setAttachments((a) => a.filter((_, j) => j !== i))}
      left={isCode ? <PosturePicker value={posture} onChange={(v) => setSetting("posture", v)} /> : undefined}
      right={<ModelPicker engine={p.engine} models={p.models} hw={p.hw} loadingId={p.loadingId} onLoad={(m) => { setSetting("activeCloud", ""); if (!(p.engine.running && p.engine.model === m.id)) p.onLoad(m); }} onUnload={p.onUnload} onManage={p.onManage} cloud={providers} activeCloud={cloudSel ? String(s.activeCloud) : ""} onPickCloud={(pr, m) => { setSetting("activeCloud", `${pr}|${m}`); }} />}
      disabledReason={p.loadingId !== null ? t("picker.loading") : noFolder ? t("code.needFolder") : undefined}
      sendDisabled={p.loadingId !== null}
      focusTick={focusTick}
      onSlash={isCode ? slash : undefined}
      fileSearch={isCode && p.workspaces[0] ? (q) => backend.workspaceFiles(p.workspaces[0], q) : undefined}
    />
  );

  return (
    <div className="chat-layout">
      {cloudAsk && <CloudWarning provider={cloudAsk.provider} model={cloudAsk.model} onResult={cloudAsk.resolve} />}
      <div className="chat-main">
        <div className="main-top">
          <div className="mt-title">{p.title}</div>
          {!isCode && items.length > 0 && <div className="mt-right"><button className="icon-btn" onClick={() => void exportChat()} title={t("chat.export")} aria-label={t("chat.export")}><Icon name="download" /></button></div>}
          {isCode && (
            <div className="mt-right">
              {items.length > 0 && <button className="icon-btn" onClick={() => void exportChat()} title={t("chat.export")} aria-label={t("chat.export")}><Icon name="download" /></button>}
              {p.workspaces.map((w) => (
                <span key={w} className="chip folder-chip" title={w}><Icon name="folder" size={14} /><span className="chip-t">{w.split(/[\\/]/).pop()}</span>
                  <button className="chip-x" aria-label={t("code.removeFolder")} title={t("code.removeFolder")} onClick={() => p.onRemoveFolder(w)}><Icon name="x" size={12} /></button></span>
              ))}
              <button className="chip" onClick={p.onAddFolder}><Icon name="plus" size={14} /><span className="chip-t">{t("code.addFolder")}</span></button>
              <button className="icon-btn" aria-label={s.rightPanel ? t("code.hidePanel") : t("code.showPanel")} title={s.rightPanel ? t("code.hidePanel") : t("code.showPanel")} onClick={() => setSetting("rightPanel", !s.rightPanel)}><Icon name="panelRight" /></button>
            </div>
          )}
        </div>

        {empty ? (
          <div className="empty-wrap">
            <div className="empty-hero">
              <img src="/logo.png" alt="" />
              <h2>{isCode ? t("chat.greetingCode") : t("chat.greeting")}</h2>
              {needsSetup && (
                <div className="setup">
                  <div className="setup-title">{t("setup.title")}</div>
                  <div className="muted">{t("setup.sub")}</div>
                  <div className="setup-steps">
                    <div className={"step" + (p.engine.installed ? " done" : "")}><span className="n">{p.engine.installed ? <Icon name="check" size={14} /> : "1"}</span><div><b>{t("setup.step1")}</b><div className="muted">{t("setup.step1.desc")}</div></div></div>
                    <div className={"step" + (p.models.length > 0 ? " done" : "")}><span className="n">{p.models.length > 0 ? <Icon name="check" size={14} /> : "2"}</span><div><b>{t("setup.step2")}</b><div className="muted">{t("setup.step2.desc")}</div></div></div>
                  </div>
                  <button className="btn-primary" onClick={p.onManage}>{p.engine.installed ? t("setup.openModels") : t("setup.install")}</button>
                </div>
              )}
              {!needsSetup && (
                <div className="suggest">
                  {([1, 2, 3, 4] as const).map((n) => {
                    const text = t(`${isCode ? "sug.code" : "sug.chat"}.${n}` as Key);
                    return <button key={n} className="suggest-chip" onClick={() => { setInput(text); setFocusTick((n) => n + 1); }}>{text}</button>;
                  })}
                </div>
              )}
              {noFolder && !needsSetup && <button className="btn-primary" onClick={p.onAddFolder}><Icon name="folder" size={16} />{t("code.addFolder")}</button>}
            </div>
            {composer}
          </div>
        ) : (
          <>
            <div className="scroll" ref={scroller} onScroll={onScroll}>
              <div className="thread">
                {items.map((it, i) => {
                  switch (it.kind) {
                    case "user": return <UserMsg key={it.key} text={it.text} onEdit={it.id !== undefined && !busy ? (nt) => editMessage(it, nt) : undefined} />;
                    case "ai": return <AiMsg key={it.key} text={it.text} live={it.live} stats={it.stats} origin={it.origin} onRetry={i === lastAiIdx && !busy ? () => void send({ regenerate: true }) : undefined} />;
                    case "think": return <ThinkBlock key={it.key} text={it.text} live={it.live} />;
                    case "tool": return <ToolCardView key={it.key} card={it.card} onDecide={(id, allow) => void backend.approveTool(id, allow)} onUndo={isCode ? (id) => void undo(id) : undefined} />;
                    case "sources": return <SourcesRow key={it.key} items={it.items} />;
                    case "error": return <ErrorRow key={it.key} text={it.text} />;
                  }
                })}
                {busy && items[items.length - 1]?.kind !== "ai" && items[items.length - 1]?.kind !== "tool" && <div className="thinking"><span /><span /><span /></div>}
              </div>
            </div>
            {isCode && <TodoStrip items={todos} />}
            {composer}
          </>
        )}
      </div>
      {isCode && s.rightPanel && <RightPanel roots={p.workspaces} changes={changes} refreshKey={items.length} tab={panelTab} onTab={setPanelTab} agentRuns={agentRuns} cmdTimeout={Number(s.cmdTimeout) || 120} onUndoAll={() => void undoAll()} />}
    </div>
  );
}
