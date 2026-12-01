import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Composer } from "../components/Composer";
import { SummaryCard, AiMsg, ErrorRow, NoticeRow, SourcesRow, ThinkBlock, UserMsg, Working } from "../components/Messages";
import { ResourceNotice } from "../components/ResourceNotice";
import { useSystemUsage, useThermal } from "../lib/useUsage";
import { setPref } from "../lib/modelPrefs";
import { confirmDialog } from "../lib/confirm";
import { InstallInline } from "../components/EngineInstall";
import { ModelPicker, prettyModel } from "../components/ModelPicker";
import { ProjectPicker, projectName } from "../components/ProjectPicker";
import { PosturePicker } from "../components/PosturePicker";
import { TodoStrip } from "../components/TodoStrip";
import { Resizer } from "../components/Resizer";
import { latestTodo } from "../lib/todo";
import { RightPanel, type PanelTab } from "../components/RightPanel";
import type { AgentRun } from "../components/Terminal";
import { ToolCardView } from "../components/ToolCardView";
import { MAX_IMAGES, downscale, imageMarkers, withImages } from "../lib/images";
import { MAX_FILES, MAX_TOTAL_CHARS, attachmentBlocks, attachmentTokens, totalChars, withAttachments, type Attachment } from "../lib/attachments";
import { buildInstructions, parseMemory, parsePersonas } from "../lib/instructions";
import { inWeb, backend, inTauri } from "../lib/backend";
import { chatToMarkdown, safeFileName } from "../lib/exportChat";
import { cleanError, toast } from "../lib/toast";
import { Icon } from "../lib/icons";
import { setSetting, useSettings } from "../lib/settings";
import { CloudWarning } from "../components/CloudWarning";
import { parseActive, resolveActive, type ProviderInfo } from "../lib/cloud";
import { applyEvent, changesFromItems, itemsFromMessages } from "../lib/stream";
import type { EngineStatus, Hardware, Item, LocalModel, Mode, Posture, StreamEvent } from "../lib/types";
import type { Key } from "../i18n";
import { useT } from "../lib/useT";
import { titleFrom } from "../lib/title";
import { effective } from "../lib/modelPrefs";
import { isTesting, stopQuickTest, useToolTest } from "../lib/toolTest";
import { estimateTokens } from "../lib/attachments";

interface Props {
  mode: Mode;
  /** This screen is the one on show (it stays mounted in the background so answers keep running). */
  active: boolean;
  /** Tells the app which chat is answering (null when idle), for the sidebar indicator. */
  onBusy: (chatId: number | null) => void;
  onCancelLoad: () => void;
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
  /** Code mode: the project this session works in, every added project, and the folders the agent may touch. */
  project: string;
  projects: string[];
  roots: string[];
  /** An older session from before projects: it works in every added folder. */
  legacy: boolean;
  onPickProject: (path: string) => void;
  onAddFolder: () => void;
  onRemoveFolder: (p: string) => void;
  onOpenFolder: (p: string) => void;
  /** Another chat or session is answering right now (one engine, one answer at a time). */
  otherBusy?: boolean;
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
  const [panelTab, setPanelTab] = useState<PanelTab>(p.mode === "code" ? "files" : "browser");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [pictures, setPictures] = useState<{ name: string; url: string }[]>([]);
  const picCount = useRef(0);
  const [providers, setProviders] = useState<ProviderInfo[] | null>(null);
  const [cloudAsk, setCloudAsk] = useState<{ provider: string; model: string; resolve: (ok: boolean) => void } | null>(null);
  // Re-read providers when this screen comes into view (they may have been edited in Settings).
  useEffect(() => { if (p.active) void backend.cloudList().then(setProviders).catch(() => setProviders([])); }, [p.active]);
  const cloudSel = useMemo(() => resolveActive(parseActive(s.activeCloud), providers ?? []), [s.activeCloud, providers]);
  // A cloud model whose provider or key is gone is dropped here, out loud, instead of being used or replaced silently.
  useEffect(() => {
    if (providers !== null && s.activeCloud && !cloudSel) { setSetting("activeCloud", ""); toast.info(t("cloud.dropped")); }
  }, [providers, cloudSel, s.activeCloud, t]);
  const toolTest = useToolTest();
  const activeRef = useRef(p.active);
  activeRef.current = p.active;
  const [focusTick, setFocusTick] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const posture = (["plan", "ask", "accept_edits", "full"].includes(s.posture) ? s.posture : "ask") as Posture;
  const isCode = p.mode === "code";

  // First mount: load the open chat's history.
  useEffect(() => {
    if (p.chatId !== null) void backend.listMessages(p.chatId).then((m) => setItems(itemsFromMessages(m))).catch((e) => toast.error(cleanError(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // The parent switched chats (not the one we just created ourselves).
  useEffect(() => {
    if (p.chatId === idRef.current) return;
    idRef.current = p.chatId;
    if (busyRef.current) { runRef.current++; busyRef.current = false; void backend.cancelChat(); p.onBusy(null); }
    setBusy(false);
    stick.current = true; // a newly opened chat starts at its latest message
    setAwayFromEnd(false);
    if (p.chatId === null) setItems([]);
    else void backend.listMessages(p.chatId).then((m) => setItems(itemsFromMessages(m))).catch((e) => toast.error(cleanError(e)));
  }, [p.chatId]);

  // The screen is only unmounted for "new chat" or "clear all data": then a running answer is stopped.
  // Switching screens or modes keeps it mounted, so the answer keeps going in the background.
  useEffect(() => () => { if (busyRef.current) { runRef.current++; void backend.cancelChat(); p.onBusy(null); } }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => { if (stick.current) scroller.current?.scrollTo({ top: scroller.current.scrollHeight }); }, [items]);
  const [awayFromEnd, setAwayFromEnd] = useState(false);
  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
    setAwayFromEnd(el.scrollHeight - el.scrollTop - el.clientHeight > 400);
  };
  const jumpToEnd = () => { stick.current = true; setAwayFromEnd(false); scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: s.reduceMotion ? "auto" : "smooth" }); };
  // How much of the model's context window this chat fills (rough: 4 characters per token).
  const ctxWindow = cloudSel ? (cloudSel.info.lan ? 8_192 : 64_000) : p.engine.running ? p.engine.ctx || effective(p.engine.model).ctx : 0;
  // Exact when the engine reported it for the latest answer; otherwise a rough estimate (4 characters a token).
  const ctxExact = useMemo(() => { const last = [...items].reverse().find((i) => i.kind === "ai"); return last?.kind === "ai" && last.stats?.context && items[items.length - 1] === last ? last.stats.context : 0; }, [items]);
  const ctxUsed = useMemo(() => ctxExact || 300 + items.reduce((n, it) => n + (it.kind === "user" || it.kind === "ai" ? estimateTokens(it.text) : 0), 0), [items, ctxExact]);
  const usage = useSystemUsage(p.active && p.engine.running && !cloudSel);
  const thermal = useThermal(p.active && p.engine.running && !cloudSel);
  const loadedModel = p.models.find((x) => x.id === p.engine.model);
  /** Restart the model with another context window size; the chat stays. */
  const setCtx = useCallback((n: number) => {
    if (!loadedModel) return;
    // One number everywhere: the general setting (what Settings shows) changes, and a per-model override that would hide it is dropped.
    setSetting("context", n);
    setPref(loadedModel.id, { ctx: undefined });
    p.onLoad(loadedModel);
  }, [loadedModel, p]);
  // The helper model: chosen in Settings, switched on here (composer menu or /agents). Only used when it is another model than the main one.
  const helperM = !inWeb && s.helperModel ? p.models.find((m) => m.path === s.helperModel) : undefined;
  const helperPath = helperM && s.helperOn && helperM.id !== p.engine.model ? helperM.path : undefined;
  const lastStats = useMemo(() => { const last = [...items].reverse().find((i) => i.kind === "ai"); return last?.kind === "ai" ? last.stats : undefined; }, [items]);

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
    // Only warn about a model that is actually loaded; with none loaded the user picks one next anyway.
    if (p.engine.running && !visionOk) toast.info(t("pic.noVision"));
  }, [t, visionOk, p.engine.running]);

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
  const [dropping, setDropping] = useState(false);
  useEffect(() => {
    if (!inTauri || !p.active) return;
    let un: (() => void) | undefined;
    let dead = false;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) => getCurrentWebview().onDragDropEvent((e) => {
      const k = e.payload.type;
      setDropping(k === "enter" || k === "over");
      if (k === "drop") void addPaths(e.payload.paths);
    })).then((f) => { if (dead) f(); else un = f; }).catch(() => {});
    return () => { dead = true; un?.(); };
  }, [addPaths, p.active]);

  // A message sent while the model is still loading waits and goes out once the model is ready.
  // Messages sent while an answer is being written (or the model loads, or another chat answers) wait here and go out one
  // by one, like Claude Code. Stop or a failed answer pauses the queue, so nothing piles up on a broken engine.
  const [queue, setQueue] = useState<Queued[]>([]);
  const [paused, setPaused] = useState(false);
  const runFailed = useRef(false);
  // Deep research (Chat) stays on until it is switched off, like a mode.
  const [research, setResearch] = useState(false);
  // /goal: a goal kept in view for this chat (saved per chat; a new chat keeps it until it is created).
  const [draftGoal, setDraftGoal] = useState("");
  const goals = useMemo<Record<string, string>>(() => { try { return JSON.parse(String(s.goals || "{}")); } catch { return {}; } }, [s.goals]);
  const goal = p.chatId !== null ? goals[String(p.chatId)] ?? "" : draftGoal;
  const setGoal = useCallback((g: string) => {
    const id = idRef.current;
    if (id === null) { setDraftGoal(g); return; }
    const next = { ...goals }; if (g) next[String(id)] = g; else delete next[String(id)];
    setSetting("goals", JSON.stringify(next));
  }, [goals]);
  // A narrow window has no room for the side panel next to the chat: there it opens as a drawer over the chat.
  const winW = useWindowWidth();
  const narrow = winW - (s.sidebarOpen ? Number(s.sidebarWidth) || 276 : 0) - (Number(s.panelWidth) || 340) < 640;
  const [drawer, setDrawer] = useState(false);
  const openPanel = useCallback(() => { if (narrow) setDrawer(true); else setSetting("rightPanel", true); }, [narrow]);
  const exportChat = useCallback(async () => {
    try {
      if (await backend.saveText(safeFileName(p.title), chatToMarkdown(p.title, items))) toast.ok(t("chat.exported"));
    } catch (e) { toast.error(cleanError(e)); }
  }, [p.title, items, t]);

  const send = useCallback(async (opts: { regenerate?: boolean; edit?: { from: number; text: string }; text?: string; queued?: Queued } = {}) => {
    const regenerate = !!opts.regenerate;
    const typed = opts.queued?.text ?? opts.text ?? input.trim();
    if (busyRef.current || p.loadingId !== null) return;
    if (!regenerate && !opts.edit && !typed && attachments.length === 0 && pictures.length === 0) return;
    const text = opts.queued ? opts.queued.text : opts.text !== undefined ? opts.text : opts.edit ? opts.edit.text : regenerate ? typed : withImages(withAttachments(typed || (pictures.length ? t("pic.default") : t("attach.default")), attachments), pictures.map((x) => x.name));
    const lastUser = [...items].reverse().find((i) => i.kind === "user");
    const sendText = regenerate ? (lastUser?.kind === "user" ? lastUser.text : "") : text;
    if (regenerate && !sendText) return;
    if (cloudSel && !cloudSel.info.lan && s.cloudWarn && !s.cloudWarned) {
      // Warn once, before anything leaves this PC.
      const ok = await new Promise<boolean>((resolve) => setCloudAsk({ provider: cloudSel.info.provider.name, model: cloudSel.model, resolve }));
      setCloudAsk(null);
      if (!ok) return;
      setSetting("cloudWarned", true);
    }
    stick.current = true;
    busyRef.current = true;
    runFailed.current = false;
    setBusy(true);
    const run = ++runRef.current;
    const live = (fn: () => void) => { if (runRef.current === run) fn(); };
    let flush = () => {};
    try {
      let cid = idRef.current;
      if (regenerate) {
        // Drop the old answer from the screen; Rust drops it from storage.
        setItems((x) => { const i = x.map((y) => y.kind === "user").lastIndexOf(true); return i >= 0 ? x.slice(0, i + 1) : x; });
      } else if (opts.edit) {
        // Drop the old message and everything after it from the screen; Rust drops it from storage.
        setItems((x) => { const i = x.findIndex((y) => y.kind === "user" && y.id === opts.edit!.from); return [...(i >= 0 ? x.slice(0, i) : x), { kind: "user", key: "u" + Date.now(), text }]; });
      } else if (opts.text !== undefined) {
        setItems((x) => [...x, { kind: "user", key: "u" + Date.now(), text }]);
      } else if (opts.queued) {
        // A message from the queue: like a typed one, but what is in the box now (the next message) stays there.
        if (cid === null) {
          const c = await backend.createChat(s.autoTitle ? opts.queued.title : t("chat.untitled"), p.mode, isCode ? p.project : undefined);
          cid = c.id; idRef.current = c.id;
          if (draftGoal) { setSetting("goals", JSON.stringify({ ...goals, [String(c.id)]: draftGoal })); setDraftGoal(""); }
          await p.onChatCreated(c.id);
        }
        setItems((x) => [...x, { kind: "user", key: "u" + Date.now(), text }]);
      } else {
        setInput("");
        setAttachments([]);
        setPictures([]);
        picCount.current = 0;
        if (cid === null) {
          const c = await backend.createChat(s.autoTitle ? titleFrom(typed, attachments[0]?.name ?? (pictures.length ? t("pic.default") : t("chat.untitled"))) : t("chat.untitled"), p.mode, isCode ? p.project : undefined);
          cid = c.id;
          idRef.current = c.id;
          if (draftGoal) { setSetting("goals", JSON.stringify({ ...goals, [String(c.id)]: draftGoal })); setDraftGoal(""); }
          await p.onChatCreated(c.id);
        }
        setItems((x) => [...x, { kind: "user", key: "u" + Date.now(), text }]);
      }
      // Deep research takes minutes: say so right away, under the question.
      if (research && !isCode && !regenerate) setItems((x) => [...x, { kind: "notice", key: "r" + Date.now(), text: t("research.notice") }]);
      if (cid === null) return;
      if (isTesting()) await stopQuickTest(); // the user's message always wins over the background tool check
      p.onBusy(cid);
      // Tokens are drawn at most every 100 ms instead of one re-render per token: on a PC without a graphics card
      // every screen update takes CPU away from the model. Anything that is not text is drawn at once.
      const origin = cloudSel ? `${cloudSel.info.lan ? "lan" : "cloud"}:${cloudSel.info.provider.name}` : "local";
      let pending: StreamEvent[] = [];
      let timer: ReturnType<typeof setTimeout> | null = null;
      flush = () => {
        if (timer !== null) { clearTimeout(timer); timer = null; }
        const evs = pending; pending = [];
        if (evs.length) live(() => setItems((x) => evs.reduce((acc, e) => applyEvent(acc, e, origin), x)));
      };
      await backend.chatSend(
        { chatId: cid, mode: p.mode, text: sendText, posture, date: new Date().toISOString().slice(0, 10), temperature: cloudSel ? Number(s.temperature) || 0.7 : effective(p.engine.model).temp, web: s.webSearch || (research && !isCode), searchEngine: String(s.searchEngine), regenerate, editFrom: opts.edit?.from, maxSteps: isCode ? Number(s.maxSteps) || 40 : undefined, cmdTimeoutSecs: Number(s.cmdTimeout) || 120, projectInstructions: !!s.projectInstructions, think: (["auto", "on", "off"].includes(s.thinking) ? s.thinking : "auto") as "auto" | "on" | "off", interpreter: !!s.interpreter, browser: !!s.aiBrowser && !inWeb, helperModel: helperPath, browserWindow: !!s.browserWindow, maxRetries: Math.max(0, Math.min(10, Number(s.maxRetries) || 0)), cloud: cloudSel ? { provider: cloudSel.info.provider.id, model: cloudSel.model } : undefined, customInstructions: [buildInstructions({ customInstructions: String(s.customInstructions || ""), personas: String(s.personas || ""), activePersona: String(s.activePersona || ""), memoryOn: !!s.memoryOn, memory: String(s.memory || "[]") }), goal ? `The user's goal for this conversation: ${goal}. Work towards it and say when it is reached.` : ""].filter(Boolean).join("\n"), research: research && !isCode, compactModel: String(s.compactModel || "") || undefined },
        (ev) => {
          if (ev.type === "tool" && ev.card.status === "pending_approval" && !activeRef.current) live(() => toast.info(t("chat.approvalWaiting")));
          if (ev.type === "error") runFailed.current = true;
          pending.push(ev);
          if (ev.type === "token" || ev.type === "think") { if (timer === null) timer = setTimeout(() => flush(), 100); }
          else flush();
        },
      );
      flush();
    } catch (e) {
      runFailed.current = true;
      flush();
      live(() => setItems((x) => applyEvent(x, { type: "error", message: cleanError(e) })));
    } finally {
      if (runRef.current === run) { busyRef.current = false; setBusy(false); p.onBusy(null); }
      await p.onChanged();
      await p.refreshEngine(); // the engine may have stopped; keep the model indicator honest
    }
  }, [input, items, attachments, pictures, cloudSel, s.cloudWarn, s.cloudWarned, s.autoTitle, s.temperature, s.webSearch, s.searchEngine, s.maxSteps, s.cmdTimeout, s.projectInstructions, s.thinking, s.interpreter, s.aiBrowser, s.browserWindow, helperPath, s.maxRetries, s.customInstructions, s.personas, s.activePersona, s.memoryOn, s.memory, posture, isCode, p, t, goal, research, draftGoal, goals]);
  useEffect(() => {
    if (!queue.length || paused || busy || busyRef.current || p.loadingId !== null || p.otherBusy) return;
    if (runFailed.current) { runFailed.current = false; setPaused(true); return; } // the last answer failed: wait for the user
    if (!(p.engine.running || cloudSel)) {
      // The engine status can arrive a moment after loading ends; if it never does, the load failed: pause, nothing is lost.
      const id = setTimeout(() => setPaused(true), 8000);
      return () => clearTimeout(id);
    }
    const [first, ...rest] = queue;
    setQueue(rest);
    void send({ queued: first });
  }, [queue, paused, busy, p.loadingId, p.otherBusy, p.engine.running, cloudSel, send]);
  /** Put the message in the box into the queue (with its attachments and pictures). */
  const enqueue = useCallback(() => {
    const typed = input.trim();
    if (!typed && !attachments.length && !pictures.length) return;
    const text = withImages(withAttachments(typed || (pictures.length ? t("pic.default") : t("attach.default")), attachments), pictures.map((x) => x.name));
    const title = titleFrom(typed, attachments[0]?.name ?? (pictures.length ? t("pic.default") : t("chat.untitled")));
    setQueue((q) => [...q, { id: "q" + Date.now() + Math.random().toString(36).slice(2, 6), text, title, typed, attachments, pictures }]);
    setInput(""); setAttachments([]); setPictures([]); picCount.current = 0;
    setPaused(false);
  }, [input, attachments, pictures, t]);
  /** Edit a queued message: it goes back into the box (if the box is empty) and leaves the queue. */
  const editQueued = useCallback((q: Queued) => {
    if (input.trim() || attachments.length || pictures.length) { toast.info(t("queue.boxBusy")); return; }
    setQueue((x) => x.filter((y) => y.id !== q.id));
    setInput(q.typed); setAttachments(q.attachments); setPictures(q.pictures); picCount.current = q.pictures.length;
    setFocusTick((n) => n + 1);
  }, [input, attachments, pictures, t]);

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

  /** "Restore to here": undo the edits made after this message (newest first), so the files are as they were when it was sent. */
  const restoreTo = useCallback(async (index: number) => {
    const cid = idRef.current;
    if (cid === null) return;
    const ids = items.slice(index + 1).flatMap((it) => (it.kind === "tool" && it.card.status === "done" && (it.card.name === "edit_file" || it.card.name === "write_file") ? [it.card.id] : [])).reverse();
    if (!ids.length) return;
    if (!(await confirmDialog(t("chat.restore.confirm", { n: ids.length }), t("chat.restore"), false))) return;
    let n = 0;
    for (const id of ids) {
      try { await backend.undoEdit(cid, id); n++; setItems((x) => x.map((it) => (it.kind === "tool" && it.card.id === id ? { ...it, card: { ...it.card, status: "undone" as const } } : it))); }
      catch (e) { toast.error(cleanError(e)); break; }
    }
    if (n) toast.ok(t("changes.undoAll.done", { n }));
  }, [items, t]);

  const slash = useCallback((id: string) => {
    if (id === "plan" || id === "ask" || id === "accept_edits" || id === "full") setSetting("posture", id);
    else if (id === "clear") p.onNewChat();
    else if (id === "terminal") { openPanel(); setPanelTab("terminal"); }
    else if (id === "agents") { if (helperM) { setSetting("helperOn", !s.helperOn); toast.info(t(s.helperOn ? "agents.off" : "agents.on")); } else toast.info(t("agents.choose")); }
    else if (id === "browser") { if (!inWeb) { setSetting("aiBrowser", !s.aiBrowser); } }
    else if (id === "files" || id === "changes") { openPanel(); setPanelTab(id); }
    else if (id === "undo") void undoAll();
    else if (id === "research") toggleResearch();
    else if (id === "web") setSetting("webSearch", !s.webSearch);
    else if (id === "think") { const order = ["auto", "on", "off"] as const; const next = order[(order.indexOf(s.thinking as "auto") + 1) % 3]; setSetting("thinking", next); toast.info(t("think.now", { mode: t(`tools.thinking.${next}` as Key) })); }
    else if (id === "model" || id === "context") setTimeout(() => (document.querySelector(`.screen-slot:not([hidden]) ${id === "model" ? ".model-chip" : "[data-testid=ctx-meter]"}`) as HTMLElement | null)?.click(), 30);
    else if (id === "retry") { if (lastAiIdx >= 0 && !busy) void send({ regenerate: true }); }
    else if (id === "copy") { const last = [...items].reverse().find((i) => i.kind === "ai"); if (last && last.kind === "ai") void navigator.clipboard.writeText(last.text).then(() => toast.ok(t("copy.done"))).catch(() => {}); else toast.info(t("copy.none")); }
    else if (id === "export") { if (items.length) void exportChat(); else toast.info(t("menu.nothingToExport")); }
    else if (id === "help") window.dispatchEvent(new CustomEvent("snugbolt:help"));
    else if (id === "compact") {
      const cid = idRef.current;
      if (cid === null || !items.length) { toast.info(t("compact.none")); return; }
      if (busy) { toast.info(t("chat.otherBusy")); return; }
      void backend.compactChat(cid, p.mode, String(s.compactModel || "")).then(([n, text]) => setItems((x) => [...x, { kind: "summary", key: "c" + Date.now(), text, count: n }])).catch((e) => toast.error(cleanError(e)));
    }
  }, [p, s.webSearch, s.thinking, s.aiBrowser, s.helperOn, helperM, items, busy, openPanel, undoAll, exportChat, send, t]);
  const toggleResearch = useCallback(() => {
    setResearch((r) => {
      if (!r) { if (!s.webSearch) { setSetting("webSearch", true); toast.info(t("research.needsWeb")); } else toast.info(t("research.on")); }
      return !r;
    });
  }, [s.webSearch, t]);

  const personas = useMemo(() => parsePersonas(String(s.personas || "")), [s.personas]);

  const editMessage = useCallback((it: Extract<Item, { kind: "user" }>, newBody: string) => {
    if (it.id === undefined || busyRef.current) return;
    if (p.otherBusy) { toast.info(t("chat.otherBusy")); return; }
    const blocks = attachmentBlocks(it.text);
    const pics = imageMarkers(it.text);
    void send({ edit: { from: it.id, text: [[newBody.trim(), blocks].filter(Boolean).join("\n\n"), pics].filter(Boolean).join("\n") } });
  }, [send, p.otherBusy, t]);

  // Plan mode: after the model has written its plan, one click approves it and lets the agent carry it out.
  const [approving, setApproving] = useState(false);
  useEffect(() => { if (approving && posture !== "plan") { setApproving(false); void send({ text: t("plan.approveMsg") }); } }, [approving, posture, send, t]);
  const lastAiIdx = useMemo(() => items.map((i) => i.kind === "ai").lastIndexOf(true), [items]);
  const changes = useMemo(() => changesFromItems(items), [items]);
  const noFolder = isCode && p.roots.length === 0;
  const empty = items.length === 0;
  // The side panel: Code mode (files, changes, terminal, browser) or, in Chat, just the browser when the AI browser is on.
  // When the AI starts using the browser, show it: the panel opens on the Browser tab.
  const lastBrowserCard = useRef("");
  // Any new browser step during an answer (running or already done: several events can arrive in one screen update).
  const browserSteps = items.filter((i) => i.kind === "tool" && i.card.name.startsWith("browser_") && i.card.status !== "pending_approval");
  const lastStep = browserSteps[browserSteps.length - 1];
  const browserDone = browserSteps.filter((i) => i.kind === "tool" && i.card.status === "done").length;
  useEffect(() => {
    if (!busy || !p.active || !lastStep || lastStep.kind !== "tool" || lastStep.card.id === lastBrowserCard.current) return;
    lastBrowserCard.current = lastStep.card.id; openPanel(); setPanelTab("browser");
  }, [lastStep, busy, p.active, openPanel]);
  const panelAllowed = isCode || (s.aiBrowser && !inWeb);
  // View menu / shortcuts (Ctrl+J, Ctrl+Shift+E/G/B, Ctrl+`) and File > Export, for the screen that is open.
  useEffect(() => {
    if (!p.active) return;
    const onPanel = (e: Event) => {
      const tab = (e as CustomEvent<string>).detail;
      if (tab === "toggle") { if (!panelAllowed) { toast.info(t("menu.panelNone")); return; } if (narrow) setDrawer((d) => !d); else setSetting("rightPanel", !s.rightPanel); return; }
      if (tab === "browser" && !s.aiBrowser) { toast.info(t("menu.browserOff")); return; }
      if (tab !== "browser" && !isCode) { toast.info(t("menu.codeOnly")); return; }
      openPanel(); setPanelTab(tab as PanelTab);
    };
    const onExport = () => { if (items.length) void exportChat(); else toast.info(t("menu.nothingToExport")); };
    window.addEventListener("snugbolt:panel", onPanel);
    window.addEventListener("snugbolt:export", onExport);
    return () => { window.removeEventListener("snugbolt:panel", onPanel); window.removeEventListener("snugbolt:export", onExport); };
  }, [p.active, panelAllowed, narrow, s.rightPanel, s.aiBrowser, isCode, openPanel, items.length, exportChat, t]);
  const panelOn = panelAllowed && (narrow ? drawer : !!s.rightPanel);
  // The local setup card is for people who have no way to answer yet: not when a cloud / network model is chosen.
  const needsSetup = !cloudSel && (!p.engine.installed || p.models.length === 0);

  const composer = (
    <>
    {queue.length > 0 && (
      <div className="queue" data-testid="queue" aria-label={t("queue.title")}>
        <div className="queue-head"><Icon name="layers" size={13} /><b>{t("queue.title")}</b><span className="muted">{paused ? t("queue.paused") : busy || p.loadingId !== null || p.otherBusy ? t("queue.waiting") : t("queue.next")}</span>
          {paused && <button className="btn-primary sm" onClick={() => setPaused(false)} data-testid="queue-resume"><Icon name="arrowUp" size={13} />{t("queue.resume", { n: queue.length })}</button>}
          {queue.length > 1 && <button className="link-btn" onClick={() => setQueue([])}>{t("queue.clear")}</button>}
        </div>
        {queue.map((q, i) => (
          <div key={q.id} className="queue-item" data-testid="queue-item">
            <span className="queue-n">{i + 1}</span>
            <span className="queue-t" title={q.typed}>{q.typed || q.title}{(q.attachments.length + q.pictures.length) > 0 && <span className="muted"> · {t("queue.files", { n: q.attachments.length + q.pictures.length })}</span>}</span>
            <button className="icon-btn sm" onClick={() => editQueued(q)} title={t("queue.edit")} aria-label={t("queue.edit")}><Icon name="edit" size={13} /></button>
            <button className="icon-btn sm" onClick={() => setQueue((x) => x.filter((y) => y.id !== q.id))} title={t("queue.remove")} aria-label={t("queue.remove")} data-testid="queue-remove"><Icon name="x" size={13} /></button>
          </div>
        ))}
      </div>
    )}
    {goal && <div className="goal-bar" data-testid="goal-bar"><Icon name="target" size={14} /><b>{t("goal.label")}</b><span className="goal-t" title={goal}>{goal}</span><button className="icon-btn sm" onClick={() => { setGoal(""); toast.info(t("goal.cleared")); }} aria-label={t("goal.remove")} title={t("goal.remove")}><Icon name="x" size={13} /></button></div>}
    {!cloudSel && <ResourceNotice usage={usage} thermal={thermal} model={loadedModel} ctx={p.engine.ctx || effective(p.engine.model).ctx} isCode={isCode} onSetCtx={setCtx} onManage={p.onManage} />}
    <Composer
      value={input} onChange={setInput} onSend={() => {
        const cmd = /^\/(goal|memory)\b\s*([\s\S]*)$/i.exec(input.trim());
        if (cmd) { // commands with text are handled here, not sent to the model
          const arg = cmd[2].trim();
          if (cmd[1].toLowerCase() === "goal") { setGoal(arg.slice(0, 300)); toast.info(arg ? t("goal.set") : t("goal.cleared")); }
          else if (arg) { setSetting("memory", JSON.stringify([...parseMemory(String(s.memory || "[]")), arg.slice(0, 300)])); setSetting("memoryOn", true); toast.ok(t("memory.saved")); }
          setInput(""); return;
        }
        if (busy || p.loadingId !== null || p.otherBusy) enqueue(); else { setPaused(false); void send(); }
      }}
      onQueue={enqueue} onStop={() => { if (queue.length) setPaused(true); void backend.cancelChat(); }} busy={busy}
      placeholder={isCode ? t("chat.placeholderCode") : t("chat.placeholder")}
      webOn={s.webSearch} onToggleWeb={() => setSetting("webSearch", !s.webSearch)}
      interpreterOn={!!s.interpreter} onToggleInterpreter={() => setSetting("interpreter", !s.interpreter)}
      helper={helperM ? { on: !!s.helperOn, name: prettyModel(helperM.id), onToggle: () => setSetting("helperOn", !s.helperOn) } : undefined}
      browser={inWeb ? undefined : { on: !!s.aiBrowser, onToggle: () => setSetting("aiBrowser", !s.aiBrowser) }}
      research={isCode ? undefined : { on: research, onToggle: toggleResearch }}
      thinking={String(s.thinking)} onThinking={(m) => setSetting("thinking", m)}
      personas={personas} activePersona={String(s.activePersona || "")} onPersona={(id) => setSetting("activePersona", id)}
      attachments={attachments} pictures={pictures} onPictures={(f) => void addPictures(f)} onRemovePicture={(i) => { setPictures((a) => a.filter((_, j) => j !== i)); picCount.current = Math.max(0, picCount.current - 1); }} onAttach={() => void attach()} onRemoveAttachment={(i) => setAttachments((a) => a.filter((_, j) => j !== i))}
      left={isCode ? <>
        <ProjectPicker value={p.project} projects={p.projects} legacy={p.legacy} locked={p.chatId !== null}
          onPick={(x) => { if (p.chatId !== null) p.onPickProject(x); else setSetting("activeProject", x); }}
          onAdd={p.onAddFolder} onRemove={p.onRemoveFolder} onOpenFolder={p.onOpenFolder} />
        <PosturePicker value={posture} onChange={(v) => setSetting("posture", v)} />
      </> : undefined}
      right={<ModelPicker onCancelLoad={p.onCancelLoad} engine={p.engine} models={p.models} hw={p.hw} loadingId={p.loadingId} onLoad={(m) => { setSetting("activeCloud", ""); if (!(p.engine.running && p.engine.model === m.id)) p.onLoad(m); }} onUnload={p.onUnload} onManage={p.onManage} cloud={providers ?? []} activeCloud={cloudSel ? String(s.activeCloud) : ""} onPickCloud={(pr, m) => { setSetting("activeCloud", `${pr}|${m}`); }} />}
      disabledReason={queue.length && paused ? t("queue.pausedHint") : queue.length && p.otherBusy ? t("chat.queuedOther") : queue.length && p.loadingId !== null ? t("chat.queued") : queue.length && busy ? t("queue.hint", { n: queue.length }) : p.loadingId !== null ? t("picker.loading") : noFolder ? t("code.needFolder") : toolTest ? t("tooltest.running", { done: toolTest.done, total: toolTest.total }) : undefined}
      focusTick={focusTick}
      onSlash={slash} slashCode={isCode}
      ctx={ctxWindow > 0 ? { used: ctxUsed, total: ctxWindow, exact: ctxExact > 0, last: lastStats, modelBytes: cloudSel ? undefined : loadedModel?.size_bytes, temp: cloudSel ? undefined : thermal ?? undefined, freeMb: usage?.ram_free_mb, onSet: cloudSel || !loadedModel ? undefined : setCtx } : undefined}
      fileSearch={isCode && p.roots.length ? (q) => backend.workspaceFiles(q, p.legacy ? undefined : p.project) : undefined}
    />
    </>
  );

  return (
    <div className="chat-layout">
      {dropping && <div className="drop-overlay" aria-hidden><div><Icon name="paperclip" size={28} /><b>{t("attach.drop")}</b><span className="muted">{t("attach.dropHelp")}</span></div></div>}
      {cloudAsk && <CloudWarning provider={cloudAsk.provider} model={cloudAsk.model} onResult={cloudAsk.resolve} />}
      <div className="chat-main">
        {(() => {
          const right = (
            <>
              {items.length > 0 && <button className="icon-btn" onClick={() => void exportChat()} title={t("chat.export")} aria-label={t("chat.export")}><Icon name="download" /></button>}
              {isCode && (p.project || p.legacy) && <span className="mt-project" title={p.legacy ? t("project.allHelp") : p.project}><Icon name="folder" size={13} />{p.legacy ? t("project.all") : projectName(p.project)}</span>}
              {panelAllowed && <button className={"icon-btn" + (panelOn ? " on" : "")} data-testid="panel-toggle" aria-label={panelOn ? t("code.hidePanel") : t("code.showPanel")} title={panelOn ? t("code.hidePanel") : t("code.showPanel")} onClick={() => (narrow ? setDrawer(!drawer) : setSetting("rightPanel", !s.rightPanel))}><Icon name="panelRight" /></button>}
            </>
          );
          return <div className={"main-top" + (busy ? " busy" : "")}><div className="mt-title" title={p.title}>{empty ? "" : p.title}</div><div className="mt-right">{right}</div></div>;
        })()}

        {empty ? (
          <div className="empty-wrap">
            <div className="empty-hero">
              <img src="/logo.png" alt="" />
              <h2>{isCode ? t("chat.greetingCode") : t("chat.greeting")}</h2>
              <div className="made-by hero-by">{t("brand.madeBy")}</div>
              {needsSetup && (
                <div className="setup">
                  <div className="setup-title">{t("setup.title")}</div>
                  <div className="muted">{t("setup.sub")}</div>
                  <div className="setup-steps">
                    <div className={"step" + (p.engine.installed ? " done" : "")}><span className="n">{p.engine.installed ? <Icon name="check" size={14} /> : "1"}</span><div><b>{t("setup.step1")}</b><div className="muted">{t("setup.step1.desc")}</div></div></div>
                    <div className={"step" + (p.models.length > 0 ? " done" : "")}><span className="n">{p.models.length > 0 ? <Icon name="check" size={14} /> : "2"}</span><div><b>{t("setup.step2")}</b><div className="muted">{t("setup.step2.desc")}</div></div></div>
                  </div>
                  {p.engine.installed ? <button className="btn-primary" onClick={p.onManage}>{t("setup.openModels")}</button> : <InstallInline />}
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
                    case "user": return <UserMsg key={it.key} text={it.text} onEdit={it.id !== undefined && !busy ? (nt) => editMessage(it, nt) : undefined}
                      onRestore={isCode && !busy && items.slice(i + 1).some((x) => x.kind === "tool" && x.card.status === "done" && (x.card.name === "edit_file" || x.card.name === "write_file")) ? () => void restoreTo(i) : undefined} />;
                    case "ai": return <AiMsg key={it.key} text={it.text} live={it.live} stats={it.stats} origin={it.origin} onRetry={i === lastAiIdx && !busy && !p.otherBusy ? () => void send({ regenerate: true }) : undefined} onContinue={i === lastAiIdx && !busy && !p.otherBusy && it.stats?.truncated ? () => void send({ text: t("chat.continueMsg") }) : undefined} />;
                    case "think": return <ThinkBlock key={it.key} text={it.text} live={it.live} />;
                    case "tool": return <ToolCardView key={it.key} card={it.card} onDecide={(id, allow) => void backend.approveTool(id, allow)} onUndo={isCode ? (id) => void undo(id) : undefined} />;
                    case "sources": return <SourcesRow key={it.key} items={it.items} />;
                    case "notice": return <NoticeRow key={it.key} text={it.text} />;
                    case "summary": return <SummaryCard key={it.key} text={it.text} count={it.count} />;
                    case "error": return <ErrorRow key={it.key} text={it.text} />;
                  }
                })}
                {isCode && posture === "plan" && !busy && items[items.length - 1]?.kind === "ai" && <div className="plan-approve"><button className="btn-primary" data-testid="plan-approve" onClick={() => { setSetting("posture", "ask"); setApproving(true); }}><Icon name="check" size={15} />{t("plan.approve")}</button><span className="muted">{t("plan.approve.help")}</span></div>}
                {busy && items[items.length - 1]?.kind !== "ai" && items[items.length - 1]?.kind !== "tool" && items[items.length - 1]?.kind !== "think" && <Working />}
              </div>
            </div>
            {awayFromEnd && <button className="jump-latest" onClick={jumpToEnd}><Icon name="chevronDown" size={14} />{t("chat.jumpLatest")}</button>}
            {isCode && <TodoStrip items={todos} />}
            {composer}
          </>
        )}
      </div>
      {panelOn && !narrow && <Resizer setting="panelWidth" side="right" min={240} max={720} fallback={340} label={t("nav.resize")} />}
      {panelOn && narrow && <div className="drawer-backdrop" onClick={() => setDrawer(false)} aria-hidden />}
      {panelOn && <div className={"rp-wrap" + (narrow ? " drawer" : "")} style={{ width: narrow ? undefined : isCode ? Number(s.panelWidth) || 340 : Math.max(Number(s.panelWidth) || 340, 440) /* web pages need room */ }}><RightPanel browserTick={browserDone} browserOnly={!isCode} roots={p.roots} changes={changes} refreshKey={items.length} tab={panelTab} onTab={setPanelTab} agentRuns={agentRuns} cmdTimeout={Number(s.cmdTimeout) || 120} onUndoAll={() => void undoAll()} /></div>}
    </div>
  );
}

/** A message waiting in the queue: the text as it will be sent, plus what was typed and attached (to edit it again). */
interface Queued { id: string; text: string; title: string; typed: string; attachments: Attachment[]; pictures: { name: string; url: string }[] }

/** The window's width, kept up to date. */
function useWindowWidth(): number {
  const [w, setW] = useState(() => (typeof window !== "undefined" ? window.innerWidth : 1360));
  useEffect(() => { const on = () => setW(window.innerWidth); window.addEventListener("resize", on); return () => window.removeEventListener("resize", on); }, []);
  return w;
}
