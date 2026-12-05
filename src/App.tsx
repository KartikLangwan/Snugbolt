import { applyAppearance } from "./lib/appearance";
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CommandPalette, type PaletteItem } from "./components/CommandPalette";
import { Sidebar } from "./components/Sidebar";
import { Resizer } from "./components/Resizer";
import { UpdateDialog } from "./components/UpdateDialog";
import { prettyModel } from "./components/ModelPicker";
import { effective } from "./lib/modelPrefs";
import { suggestContext } from "./lib/resources";
import { runQuickTest, scoreFor } from "./lib/toolTest";
import { Toasts } from "./components/Toasts";
import { ConfirmHost } from "./components/ConfirmHost";
import { toast } from "./lib/toast";
import { confirmDialog } from "./lib/confirm";
import { projectName } from "./components/ProjectPicker";
import { backend, inTauri, inWeb, type AppInfo, type Chat, type UpdateInfo } from "./lib/backend";
import { openExternal } from "./lib/external";
import { Icon } from "./lib/icons";
import { closeActionOf, getSettings, setSetting, useSettings } from "./lib/settings";
import { getEngineState, importModel as importModelFile, refresh as refreshStore, useEngineStore } from "./lib/engineStore";
import { AppMenu, type MenuGroup } from "./components/AppMenu";
import { TEXT_ZOOM } from "./lib/appearance";
import type { Hardware, LocalModel, Mode } from "./lib/types";
import { useT } from "./lib/useT";
import { ChatScreen } from "./views/ChatScreen";
// Screens that are not needed at start load on first use, so the app opens faster.
const Welcome = lazy(() => import("./views/Welcome").then((m) => ({ default: m.Welcome })));
const ModelsScreen = lazy(() => import("./views/ModelsScreen").then((m) => ({ default: m.ModelsScreen })));
const SettingsScreen = lazy(() => import("./views/SettingsScreen").then((m) => ({ default: m.SettingsScreen })));

type Screen = "main" | "models" | "settings" | "welcome";

export default function App() {
  // Debug hook for the browser test of the crash screen (never active inside the desktop app).
  if (!inTauri && location.search.includes("crash=1")) throw new Error("test crash");
  const t = useT();
  const settings = useSettings();
  const [mode, setMode] = useState<Mode>("chat");
  const [screen, setScreen] = useState<Screen>("main");
  const screenRef = useRef<Screen>("main");
  screenRef.current = screen;
  const [chats, setChats] = useState<Chat[]>([]);
  const [active, setActive] = useState<Record<Mode, number | null>>({ chat: null, code: null });
  const [info, setInfo] = useState<AppInfo | null>(null);
  // Engine + models live in one shared store, so every screen sees installs, downloads, imports and deletes at once.
  const { engine, models, ready: dataReady } = useEngineStore();
  const [hw, setHw] = useState<Hardware | null>(null);
  const [loadingId, setLoadingId] = useState<string | null>(null);
  const [workspaces, setWorkspaces] = useState<string[]>([]);
  const [fresh, setFresh] = useState<Record<Mode, number>>({ chat: 0, code: 0 }); // the visible screen's key; a new key = a new screen
  // A session that is still answering keeps running in the background when another one is opened (like Claude Code):
  // its screen is parked, hidden, and comes back as it was (approvals included) when the session is opened again.
  const [parked, setParked] = useState<Record<Mode, { key: number; chatId: number } | null>>({ chat: null, code: null });
  const keySeq = useRef(1);
  const busySlot = useRef<Record<Mode, number | null>>({ chat: null, code: null }); // key of the screen that is answering
  // The keyboard shortcuts are set up before the menu actions exist: they reach the current ones through this.
  const keys = useRef<{ fullscreen: () => void; panel: (t: string) => void; zoom: (d: 1 | -1 | 0) => void; newSession: () => void; addFolder: () => void; reload: () => void; step: (d: 1 | -1) => void }>({ fullscreen: () => {}, panel: () => {}, zoom: () => {}, newSession: () => {}, addFolder: () => {}, reload: () => {}, step: () => {} });
  // The chat that is answering and its mode. The other mode's screen stays mounted (hidden) only while it
  // is still answering, so switching modes or opening Settings never cuts an answer off.
  // Tracked per mode: one screen finishing (or being refused) must never clear the other one's marker.
  const [busy, setBusyState] = useState<Record<Mode, number | null>>({ chat: null, code: null });
  const autoloaded = useRef(false);
  const loadingRef = useRef(false); // a model load is in flight (state updates are async, a ref is not)

  const refreshChats = useCallback(async () => setChats(await backend.listChats()), []);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [settingsSection, setSettingsSection] = useState("general");
  const refreshEngine = refreshStore;

  useEffect(() => {
    // Older versions kept the Hugging Face token in page storage. Move it to the OS keychain once.
    const old = getSettings().hfToken;
    if (old) void backend.hfTokenSet(String(old)).then(() => setSetting("hfToken", "")).catch(() => {});
    void backend.appInfo().then(setInfo);
    // Browser access was on last time: start it again.
    if (inTauri && getSettings().webAccess) void backend.webStart(Number(getSettings().webPort) || 4321, !!getSettings().webLan).catch((e) => toast.error(String(e)));
    void backend.hardware().then(setHw);
    void backend.listWorkspaces().then(setWorkspaces);
    void refreshChats();
    void refreshEngine();
  }, [refreshChats, refreshEngine]);

  // First start (or first start of this version): pick the context window for this PC, once. After that it is the user's.
  useEffect(() => { if (hw && !getSettings().contextSet) { setSetting("context", suggestContext(hw.ram_mb, hw.vram_mb)); setSetting("contextSet", true); } }, [hw]);

  // Theme + language on <html>. "System" follows Windows live when the user switches light/dark.
  useEffect(() => {
    const root = document.documentElement;
    const mq = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => { root.dataset.theme = settings.theme === "dark" || (settings.theme === "system" && mq.matches) ? "dark" : "light"; };
    apply();
    root.lang = settings.lang;
    if (settings.theme !== "system") return;
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [settings.theme, settings.lang]);
  useEffect(() => { applyAppearance(document.documentElement, settings); }, [settings.accent, settings.textSize, settings.density, settings.reduceMotion, settings.highContrast]); // eslint-disable-line react-hooks/exhaustive-deps

  const loadModel = useCallback(async (m: LocalModel) => {
    if (loadingRef.current) return; // one load at a time
    loadingRef.current = true;
    manualStop.current = true; // loading replaces the running model on purpose
    setCrashed(null);
    autoloaded.current = true; // any manual load also means "startup auto-load is done"
    setLoadingId(m.id);
    try {
      const s = getSettings();
      await backend.loadModel(m.path, { ctx: effective(m.id, s).ctx, idleMinutes: Number(s.idleUnload) || 0, threads: Number(s.threads) || 0, flashAttn: !!s.flash, kvQuant: !!s.kvQuant });
      setSetting("lastModel", m.id);
      // First time this model runs: a quick check (a few seconds) whether it uses tools well.
      if (!scoreFor(m.id)) setTimeout(() => void runQuickTest(m.id), 300);
    } catch (e) {
      if (!String(e).includes("cancelled")) toast.error(String(e));
    }
    loadingRef.current = false;
    setLoadingId(null);
    await refreshEngine();
  }, [refreshEngine]);

  // The engine stopped by itself (crash, out of memory): say so and offer to start the model again.
  const [crashed, setCrashed] = useState<LocalModel | null>(null);
  const wasRunning = useRef<string | null>(null);
  const manualStop = useRef(false);
  const lastAutoRestart = useRef(0);
  const cancelLoad = useCallback(async () => { try { await backend.cancelLoad(); } catch (e) { toast.error(String(e)); } }, []);
  const unload = useCallback(async () => { manualStop.current = true; try { await backend.unloadModel(); } catch (e) { toast.error(String(e)); } await refreshEngine(); }, [refreshEngine]);

  // Started with Windows: stay light, load no model until the user opens a chat and sends.
  const [atLogin, setAtLogin] = useState<boolean | null>(inTauri ? null : false);
  useEffect(() => { void backend.launchedAtLogin().then(setAtLogin).catch(() => setAtLogin(false)); }, []);
  // Load the last model once, in the background, so the first message is fast.
  useEffect(() => {
    if (atLogin !== false) return;
    if (autoloaded.current || !settings.autoload || !settings.lastModel || !engine.installed || engine.running || models.length === 0) return;
    const m = models.find((x) => x.id === settings.lastModel);
    if (m) { autoloaded.current = true; void loadModel(m); }
  }, [settings.autoload, settings.lastModel, engine.installed, engine.running, models, loadModel, atLogin]);

  useEffect(() => {
    if (engine.running) { wasRunning.current = engine.model; manualStop.current = false; return; }
    const was = wasRunning.current;
    wasRunning.current = null;
    if (!was || manualStop.current || loadingRef.current || engine.loading) { manualStop.current = false; return; }
    const m = models.find((x) => x.id === was);
    if (!m) return;
    // It died while answering: start it again once by itself (at most every 5 minutes, so a model that keeps crashing is not looped).
    if ((busy.chat !== null || busy.code !== null) && Date.now() - lastAutoRestart.current > 300_000) {
      lastAutoRestart.current = Date.now();
      toast.info(t("crash.restarting", { model: prettyModel(m.id) }));
      void loadModel(m);
      return;
    }
    setCrashed(m);
  }, [engine.running, engine.model, engine.loading, models, busy.chat, busy.code, loadModel, t]);

  // Notice if the engine process died.
  useEffect(() => {
    if (!engine.running) return;
    const id = setInterval(() => void refreshEngine(), 8000);
    return () => clearInterval(id);
  }, [engine.running, refreshEngine]);

  // Opt-in, at most once a day: ask whether a newer version exists. Nothing is downloaded.
  // Every start (when on): ask GitHub whether a newer version exists. Nothing is downloaded unless the user says so.
  const updateAsked = useRef(false);
  useEffect(() => {
    if (inWeb || !settings.updateCheck || updateAsked.current) return;
    updateAsked.current = true;
    setSetting("lastUpdateCheck", Date.now());
    void backend.checkUpdate().then((u) => { if (u?.newer) setUpdate(u); }).catch(() => {});
  }, [settings.updateCheck]);
  // Start with Windows: keep the system entry in line with the setting (and with where the app is installed).
  useEffect(() => { if (inTauri) void backend.autostartSet(!!settings.startup).catch(() => {}); }, [settings.startup]);
  // Temperature guard settings go to the app (it reads the temperatures and paces the model).
  useEffect(() => { void backend.setThermal(!!settings.thermalGuard, !!settings.thermalGpu, !!settings.thermalCpu, Number(settings.gpuLimit) || 80, Number(settings.cpuLimit) || 90).catch(() => {}); }, [settings.thermalGuard, settings.thermalGpu, settings.thermalCpu, settings.gpuLimit, settings.cpuLimit]);
  // Window close button: quit the app (default), hide to the system tray, or minimise to the taskbar. Someone who never chose keeps the old tray switch.
  useEffect(() => { if (!getSettings().closeAction) setSetting("closeAction", closeActionOf(getSettings())); }, []);
  useEffect(() => { void backend.setCloseAction(closeActionOf(settings)).catch(() => {}); }, [settings.closeAction, settings.closeToTray]);
  // Quit with an answer or a download still running: the app asks first (the close button sends this).
  useEffect(() => {
    if (!inTauri) return;
    let off: (() => void) | undefined;
    void import("@tauri-apps/api/event").then(({ listen }) => listen("snugbolt:confirm-quit", async () => {
      if (await confirmDialog(t("quit.confirm"), t("quit.ok"))) void backend.quitApp();
    })).then((u) => { off = u; }).catch(() => {});
    return () => off?.();
  }, [t]);
  // The tray icon's hover text: what the engine is doing.
  useEffect(() => {
    const model = engine.model ? prettyModel(engine.model) : "";
    const text = loadingId ? t("tray.loading") : busy.chat !== null || busy.code !== null ? t("tray.answering", { model }) : engine.running ? t("tray.ready", { model }) : t("tray.idle");
    void backend.setTrayStatus("Snugbolt · " + text).catch(() => {});
  }, [engine.running, engine.model, loadingId, busy.chat, busy.code, t]);
  const [updateDialog, setUpdateDialog] = useState(true);

  // First run: nothing is set up yet, so open the welcome screen once.
  const welcomeChecked = useRef(false);
  useEffect(() => {
    if (!dataReady || welcomeChecked.current) return;
    welcomeChecked.current = true;
    if (!settings.welcomeDone && (!engine.installed || models.length === 0)) {
      setScreen("welcome");
      setSetting("welcomeDone", true); // shown once: leaving it any way (also by clicking elsewhere) counts as done
    }
  }, [dataReady, engine.installed, models.length, settings.welcomeDone]);

  /** After a download: refresh the lists and start the model with this file name. */
  const loadByName = useCallback(async (fileName: string) => {
    await refreshStore();
    const m = (getEngineState().models).find((x) => x.id === fileName);
    if (!m) throw new Error("The downloaded model was not found.");
    await loadModel(m);
  }, [loadModel]);

  /** "Manage models": Settings > AI & Models (engine, every model on this PC, recommended models). */
  const openSettings = useCallback((section = "general") => { setSettingsSection(section); setScreen("settings"); }, []);
  const manage = useCallback(() => { setSettingsSection("models"); setScreen("settings"); }, []);

  const showRef = useRef<(m: Mode, id: number | null) => void>(() => {});
  // Code mode: one project per session. New sessions start in the active project.
  const activeProject = workspaces.includes(String(settings.activeProject)) ? String(settings.activeProject) : workspaces[0] ?? "";
  /** Select a project and start a new session in it. */
  const pickProject = useCallback((path: string) => {
    setSetting("activeProject", path);
    setMode("code"); showRef.current("code", null); setScreen("main");
  }, []);
  const addFolder = useCallback(async () => {
    try {
      const p = await backend.pickFolder();
      if (p) { setWorkspaces(await backend.addWorkspace(p)); pickProject(p); }
    } catch (e) { toast.error(String(e)); }
  }, [pickProject]);
  /** Delete a project: it leaves the list and its sessions (history, pictures, undo records) are deleted. Files on disk stay. */
  const removeFolder = useCallback(async (path: string) => {
    const sessions = chats.filter((c) => c.mode === "code" && c.project === path);
    const name = projectName(path);
    const ok = await confirmDialog(sessions.length ? t("project.deleteAsk", { name, n: sessions.length }) : t("project.deleteAskEmpty", { name }), t("project.delete"));
    if (!ok) return;
    try {
      if (busy.code !== null && sessions.some((c) => c.id === busy.code)) await backend.cancelChat();
      for (const c of sessions) await backend.deleteChat(c.id);
      if (sessions.some((c) => c.id === active.code)) showRef.current("code", null);
      setWorkspaces(await backend.removeWorkspace(path));
      toast.info(sessions.length ? t("project.removed", { name, n: sessions.length }) : t("project.removedEmpty", { name }));
    } catch (e) { toast.error(String(e)); }
    await refreshChats();
  }, [chats, busy.code, active.code, refreshChats, t]);
  const openFolder = useCallback((path: string) => { void backend.openPath(".", "open", path).catch((e) => toast.error(String(e))); }, []);

  const goMode = useCallback((m: Mode) => { setMode(m); setScreen("main"); }, []);
  /** Open a session (or a new one with null) in mode `m`. A screen that is answering is parked instead of dropped. */
  const show = useCallback((m: Mode, id: number | null) => {
    const pk = parked[m];
    if (pk && id !== null && pk.chatId === id) { setParked((x) => ({ ...x, [m]: null })); setFresh((f) => ({ ...f, [m]: pk.key })); setActive((a) => ({ ...a, [m]: id })); return; }
    if (id !== null && id === active[m]) return; // already open
    if (!pk && busy[m] !== null && busySlot.current[m] === fresh[m] && active[m] !== null) setParked((x) => ({ ...x, [m]: { key: fresh[m], chatId: active[m]! } }));
    setActive((a) => ({ ...a, [m]: id })); setFresh((f) => ({ ...f, [m]: keySeq.current++ }));
  }, [parked, busy, fresh, active]);
  // A parked screen whose answer finished is no longer needed: its messages are saved.
  useEffect(() => {
    for (const m of ["chat", "code"] as const) if (parked[m] && busySlot.current[m] !== parked[m]!.key) setParked((x) => ({ ...x, [m]: null }));
  }, [busy, parked]);
  showRef.current = show;
  const newChat = useCallback(() => { show(mode, null); setScreen("main"); }, [mode, show]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && screenRef.current === "settings" && !document.querySelector(".modal, .palette")) { setScreen("main"); return; }
      if (e.key === "F11") { e.preventDefault(); keys.current.fullscreen(); return; }
      if (!(e.ctrlKey || e.metaKey)) return;
      const k = e.key.toLowerCase();
      if (e.shiftKey) {
        const map: Record<string, () => void> = { n: () => { if (!inWeb) keys.current.newSession(); }, e: () => keys.current.panel("files"), g: () => keys.current.panel("changes") };
        if (map[k]) { e.preventDefault(); map[k](); return; }
        if (e.key === "Tab") { e.preventDefault(); keys.current.step(-1); return; }
      }
      if (e.key === "Tab") { e.preventDefault(); keys.current.step(1); return; }
      if (k === "`") { e.preventDefault(); keys.current.panel("terminal"); return; }
      if (k === "j") { e.preventDefault(); keys.current.panel("toggle"); return; }
      if (k === "=" || k === "+") { e.preventDefault(); keys.current.zoom(1); return; }
      if (k === "-") { e.preventDefault(); keys.current.zoom(-1); return; }
      if (k === "0") { e.preventDefault(); keys.current.zoom(0); return; }
      if (k === ",") { e.preventDefault(); openSettings(); return; }
      if (k === "o" && !inWeb) { e.preventDefault(); keys.current.addFolder(); return; }
      if (k === "s") { e.preventDefault(); window.dispatchEvent(new CustomEvent("snugbolt:export")); return; }
      if (k === "r") { e.preventDefault(); keys.current.reload(); return; }
      if (k === "f" && !document.querySelector(".settings-overlay")) { e.preventDefault(); setSetting("sidebarOpen", true); setTimeout(() => (document.querySelector(".searchbox input") as HTMLInputElement | null)?.focus(), 50); return; }
      if (k === "1") { e.preventDefault(); goMode("chat"); }
      else if (k === "2") { e.preventDefault(); if (!inWeb) goMode("code"); }
      else if (k === "3") { e.preventDefault(); if (!inWeb) setScreen("models"); }
      else if (k === "4") { e.preventDefault(); openSettings(); }
      else if (k === "n") { e.preventDefault(); newChat(); }
      else if (k === "b") { e.preventDefault(); setSetting("sidebarOpen", !getSettings().sidebarOpen); }
      else if (k === "q") { e.preventDefault(); void backend.quitApp(); }
      else if (k === "k") { e.preventDefault(); setPaletteOpen((o) => !o); }
      else if (k === "/") { e.preventDefault(); setSettingsSection("shortcuts"); setScreen("settings"); }
    };
    const onHelp = () => { setSettingsSection("shortcuts"); setScreen("settings"); };
    window.addEventListener("keydown", onKey);
    window.addEventListener("snugbolt:help", onHelp);
    return () => { window.removeEventListener("keydown", onKey); window.removeEventListener("snugbolt:help", onHelp); };
  }, [goMode, newChat, openSettings]);

  // ---- App menu (☰): File, Edit, View, Go, Help. Every shortcut shown there also works from the keyboard.
  const [fullscreen, setFullscreen] = useState(false);
  const toggleFullscreen = useCallback(() => { void backend.toggleFullscreen().then(setFullscreen).catch((e) => toast.error(String(e))); }, []);
  const zoom = useCallback((dir: 1 | -1 | 0) => {
    const steps = Object.keys(TEXT_ZOOM);
    const i = Math.max(0, steps.indexOf(String(getSettings().textSize)));
    setSetting("textSize", dir === 0 ? "normal" : steps[Math.min(steps.length - 1, Math.max(0, i + dir))]);
  }, []);
  /** Side panel commands go to the open chat screen. */
  const panel = useCallback((tab: string) => { setScreen("main"); window.dispatchEvent(new CustomEvent("snugbolt:panel", { detail: tab })); }, []);
  const edit = useCallback((cmd: "undo" | "redo" | "cut" | "copy" | "selectAll") => { document.execCommand(cmd); }, []);
  const paste = useCallback(async () => {
    try {
      const text = await navigator.clipboard.readText();
      const el = document.activeElement as HTMLTextAreaElement | HTMLInputElement | null;
      if (el && "setRangeText" in el && text) { el.setRangeText(text, el.selectionStart ?? el.value.length, el.selectionEnd ?? el.value.length, "end"); el.dispatchEvent(new Event("input", { bubbles: true })); }
    } catch { toast.info(t("menu.pasteKeys")); }
  }, [t]);
  const reload = useCallback(async () => {
    if ((busy.chat !== null || busy.code !== null) && !(await confirmDialog(t("menu.reloadAsk"), t("menu.reload")))) return;
    location.reload();
  }, [busy.chat, busy.code, t]);
  const checkUpdates = useCallback(() => {
    void backend.checkUpdate().then((u) => { if (u?.newer) { setUpdate(u); setUpdateDialog(true); setSetting("skippedVersion", ""); } else toast.ok(t("menu.upToDate", { v: info?.version ?? "" })); }).catch((e) => toast.error(String(e)));
  }, [info?.version, t]);
  const menuGroups = useMemo<MenuGroup[]>(() => {
    const th = String(settings.theme);
    const step = (dir: 1 | -1) => { const ids = chats.filter((c) => c.mode === mode).map((c) => c.id); const i = ids.indexOf(active[mode] ?? -1); const n = ids[i + dir]; if (n !== undefined) show(mode, n); };
    return [
      { id: "file", label: t("menu.file"), items: [
        { label: t("nav.newChat"), icon: "chat", shortcut: "Ctrl+N", run: () => { setMode("chat"); show("chat", null); setScreen("main"); } },
        ...(inWeb ? [] : [{ label: t("nav.newSession"), icon: "code" as const, shortcut: "Ctrl+Shift+N", run: () => { setMode("code"); show("code", null); setScreen("main"); } },
          { label: t("project.add"), icon: "folder" as const, shortcut: "Ctrl+O", run: () => void addFolder() },
          { label: t("menu.importModel"), icon: "download" as const, run: () => { void importModelFile().catch((e) => toast.error(String(e))); } }]),
        { label: t("chat.export"), icon: "download", shortcut: "Ctrl+S", run: () => window.dispatchEvent(new CustomEvent("snugbolt:export")) },
        { label: t("menu.backup"), icon: "shield", run: () => openSettings("privacy") },
        "sep",
        { label: t("nav.settings"), icon: "settings", shortcut: "Ctrl+,", run: () => openSettings() },
        ...(inWeb ? [] : ["sep" as const, { label: t("palette.quit"), icon: "x" as const, shortcut: "Ctrl+Q", run: () => void backend.quitApp() }]),
      ] },
      { id: "edit", label: t("menu.edit"), items: [
        { label: t("menu.undo"), shortcut: "Ctrl+Z", run: () => edit("undo") },
        { label: t("menu.redo"), shortcut: "Ctrl+Y", run: () => edit("redo") },
        "sep",
        { label: t("menu.cut"), shortcut: "Ctrl+X", run: () => edit("cut") },
        { label: t("menu.copy"), icon: "copy", shortcut: "Ctrl+C", run: () => edit("copy") },
        { label: t("menu.paste"), shortcut: "Ctrl+V", run: () => void paste() },
        { label: t("menu.selectAll"), shortcut: "Ctrl+A", run: () => edit("selectAll") },
        "sep",
        { label: t("nav.searchChats"), icon: "search", shortcut: "Ctrl+F", run: () => { setSetting("sidebarOpen", true); setTimeout(() => (document.querySelector(".searchbox input") as HTMLInputElement | null)?.focus(), 50); } },
      ] },
      { id: "view", label: t("menu.view"), items: [
        { label: t("menu.palette"), icon: "command", shortcut: "Ctrl+K", run: () => setPaletteOpen(true) },
        { label: t("menu.sidebar"), shortcut: "Ctrl+B", checked: !!settings.sidebarOpen, run: () => setSetting("sidebarOpen", !getSettings().sidebarOpen) },
        { label: t("menu.sidePanel"), shortcut: "Ctrl+J", checked: !!settings.rightPanel, run: () => panel("toggle") },
        "sep",
        ...(inWeb ? [] : [
          { label: t("code.files"), icon: "folder" as const, shortcut: "Ctrl+Shift+E", run: () => panel("files") },
          { label: t("code.changes"), icon: "edit" as const, shortcut: "Ctrl+Shift+G", run: () => panel("changes") },
          { label: t("code.terminal"), icon: "terminal" as const, shortcut: "Ctrl+`", run: () => panel("terminal") },
          "sep" as const]),
        { label: t("menu.theme"), icon: "eye", sub: [
          { label: t("set.theme.system"), checked: th === "system", run: () => setSetting("theme", "system") },
          { label: t("set.theme.light"), checked: th === "light", run: () => setSetting("theme", "light") },
          { label: t("set.theme.dark"), checked: th === "dark", run: () => setSetting("theme", "dark") },
        ] },
        { label: t("menu.zoomIn"), shortcut: "Ctrl+=", run: () => zoom(1) },
        { label: t("menu.zoomOut"), shortcut: "Ctrl+-", run: () => zoom(-1) },
        { label: t("menu.actualSize"), shortcut: "Ctrl+0", disabled: String(settings.textSize) === "normal", run: () => zoom(0) },
        "sep",
        { label: t("menu.fullscreen"), shortcut: "F11", checked: fullscreen, run: toggleFullscreen },
        { label: t("menu.reload"), shortcut: "Ctrl+R", run: () => void reload() },
      ] },
      { id: "go", label: t("menu.go"), items: [
        { label: t("nav.chat"), icon: "chat", shortcut: "Ctrl+1", run: () => goMode("chat") },
        ...(inWeb ? [] : [{ label: t("nav.code"), icon: "code" as const, shortcut: "Ctrl+2", run: () => goMode("code") },
          { label: t("nav.models"), icon: "cpu" as const, shortcut: "Ctrl+3", run: () => setScreen("models") }]),
        { label: t("nav.settings"), icon: "settings", shortcut: "Ctrl+4", run: () => openSettings() },
        "sep",
        { label: t("menu.nextChat"), shortcut: "Ctrl+Tab", run: () => step(1) },
        { label: t("menu.prevChat"), shortcut: "Ctrl+Shift+Tab", run: () => step(-1) },
      ] },
      { id: "help", label: t("menu.help"), items: [
        { label: t("settings.shortcuts"), icon: "command", shortcut: "Ctrl+/", run: () => openSettings("shortcuts") },
        { label: t("settings.diagnostics"), icon: "alert", run: () => openSettings("diagnostics") },
        { label: t("menu.checkUpdates"), icon: "refresh", run: checkUpdates },
        "sep",
        { label: t("menu.website"), icon: "globe", run: () => void openExternal("https://kartiklangwan.github.io/Snugbolt/") },
        { label: t("menu.report"), icon: "external", run: () => void openExternal("https://github.com/KartikLangwan/Snugbolt/issues/new") },
        { label: t("menu.about"), icon: "dot", run: () => openSettings("advanced") },
      ] },
    ];
  }, [t, settings.theme, settings.sidebarOpen, settings.rightPanel, settings.textSize, fullscreen, chats, mode, active, show, addFolder, openSettings, goMode, edit, paste, panel, zoom, toggleFullscreen, reload, checkUpdates]);

  keys.current = {
    fullscreen: toggleFullscreen, panel, zoom, addFolder: () => void addFolder(), reload: () => void reload(),
    newSession: () => { setMode("code"); show("code", null); setScreen("main"); },
    step: (dir) => { const ids = chats.filter((c) => c.mode === mode).map((c) => c.id); const i = ids.indexOf(active[mode] ?? -1); const n = ids[i + dir]; if (n !== undefined) show(mode, n); },
  };

  const paletteItems = useMemo<PaletteItem[]>(() => {
    const act = (id: string, label: string, icon: PaletteItem["icon"], run: () => void, hint?: string): PaletteItem => ({ id, label, icon, run, hint, group: "actions" });
    const items: PaletteItem[] = [
      act("new", mode === "code" ? t("nav.newSession") : t("nav.newChat"), "plus", newChat),
      act("chat", t("nav.chat"), "chat", () => goMode("chat"), "Ctrl+1"),
      act("code", t("nav.code"), "code", () => goMode("code"), "Ctrl+2"),
      act("models", t("nav.models"), "cpu", () => setScreen("models"), "Ctrl+3"),
      act("settings", t("nav.settings"), "settings", () => openSettings(), "Ctrl+4"),
      act("diag", t("palette.diagnostics"), "alert", () => { setSettingsSection("diagnostics"); setScreen("settings"); }),
      act("quit", t("palette.quit"), "x", () => void backend.quitApp(), "Ctrl+Q"),
      act("theme", t("palette.theme"), "eye", () => setSetting("theme", document.documentElement.dataset.theme === "dark" ? "light" : "dark")),
      act("sidebar", t("palette.sidebar"), "sidebar", () => setSetting("sidebarOpen", !getSettings().sidebarOpen), "Ctrl+B"),
      ...(["plan", "ask", "accept_edits", "full", "locked"] as const).map((pst) => act("posture-" + pst, t(`posture.${pst}` as const), "shield", () => setSetting("posture", pst), t("nav.code"))),
      ...models.map((m) => act("model-" + m.id, prettyModel(m.id), "cpu", () => void loadModel(m), t("palette.loadModel"))),
    ];
    for (const c of chats) items.push({ id: "chat-" + c.id, label: c.title, hint: c.mode === "code" ? t("nav.code") : t("nav.chat"), icon: c.mode === "code" ? "code" : "chat", group: "chats", run: () => { const m = c.mode === "code" ? "code" : "chat"; setMode(m); show(m, c.id); setScreen("main"); } });
    return items;
  }, [chats, models, mode, t, newChat, goMode, loadModel, openSettings]);

  const activeId = active[mode];

  // A narrow window (a phone, a half-screen window): the sidebar is a drawer on top of the chat, closed until it is asked for.
  const [narrow, setNarrow] = useState(() => typeof window !== "undefined" && window.matchMedia("(max-width: 760px)").matches);
  const [drawer, setDrawer] = useState(false);
  useEffect(() => {
    const m = window.matchMedia("(max-width: 760px)");
    const f = () => { setNarrow(m.matches); if (!m.matches) setDrawer(false); };
    m.addEventListener("change", f);
    return () => m.removeEventListener("change", f);
  }, []);
  const sidebarShown = narrow ? drawer : !!settings.sidebarOpen;
  useEffect(() => { if (narrow) setDrawer(false); }, [activeId, mode, screen, narrow]);
  return (
    <div className={"app" + (sidebarShown ? "" : " no-sidebar") + (narrow ? " narrow" : "")} style={sidebarShown && !narrow ? { gridTemplateColumns: `${Number(settings.sidebarWidth) || 276}px 1fr` } : undefined}>
      {narrow && drawer && <div className="drawer-back" onClick={() => setDrawer(false)} aria-hidden />}
      {sidebarShown && (
        <Sidebar
          mode={mode} chats={chats} activeId={screen === "main" ? activeId : null}
          engineRunning={engine.running} engineModel={engine.model}
          onMode={goMode} onNew={newChat}
          onOpen={(id, m) => {
            const target = m ?? mode; setMode(target); show(target, id); setScreen("main");
            const pr = chats.find((c) => c.id === id)?.project; // opening a session selects its project
            if (target === "code" && pr && workspaces.includes(pr)) setSetting("activeProject", pr);
          }}
          projects={workspaces} activeProject={activeProject} onPickProject={pickProject} onAddProject={() => void addFolder()} onRemoveProject={(x) => void removeFolder(x)} menu={menuGroups}
          onPin={async (id, pinned) => { try { await backend.pinChat(id, pinned); await refreshChats(); } catch (e) { toast.error(String(e)); } }}
          busyChats={[busy.chat, busy.code].filter((x): x is number => x !== null)}
          onDelete={async (id) => {
            try {
              const m: Mode = chats.find((c) => c.id === id)?.mode === "code" ? "code" : "chat";
              if (busy.chat === id || busy.code === id) await backend.cancelChat();
              await backend.deleteChat(id);
              if (active[m] === id) show(m, null);
            } catch (e) { toast.error(String(e)); }
            await refreshChats();
          }}
          onRename={async (id, ti) => { try { await backend.renameChat(id, ti); } catch (e) { toast.error(String(e)); } await refreshChats(); }}
          onSettings={() => openSettings()} onModels={() => setScreen("models")} web={inWeb}
          onCollapse={() => (narrow ? setDrawer(false) : setSetting("sidebarOpen", false))}
          update={update && settings.updateCheck ? { version: update.latest, onOpen: () => void openExternal(update.url) } : null}
        />
      )}
      {sidebarShown && !narrow && <Resizer setting="sidebarWidth" side="left" min={220} max={440} fallback={276} label={t("nav.resize")} style={{ left: (Number(settings.sidebarWidth) || 276) - 3 }} />}
      <main className="main">
        {!sidebarShown && <div className="floating-bar"><AppMenu groups={menuGroups} /><button className="icon-btn floating" onClick={() => (narrow ? setDrawer(true) : setSetting("sidebarOpen", true))} aria-label={t("nav.expand")} title={t("nav.expand")}><Icon name="sidebar" /></button></div>}
        {(["chat", "code"] as const).flatMap((m) => [
          ...(mode === m || busy[m] !== null ? [{ m, key: fresh[m], chatId: active[m], fg: true }] : []),
          ...(parked[m] ? [{ m, key: parked[m]!.key, chatId: parked[m]!.chatId as number | null, fg: false }] : []),
        ]).map(({ m, key, chatId, fg }) => (
          <div key={m + key} className="screen-slot" hidden={!(fg && (screen === "main" || screen === "settings") && mode === m)}>
            <ChatScreen
              mode={m} active={fg && screen === "main" && mode === m} chatId={chatId} title={chats.find((c) => c.id === chatId)?.title ?? ""}
              onChatCreated={async (id) => { if (fg) setActive((a) => ({ ...a, [m]: id })); await refreshChats(); }}
              onChanged={refreshChats}
              onBusy={(id) => {
                // Only one answer runs at a time: a screen that was refused must not clear the marker of the one that runs.
                if (id !== null) { if (busySlot.current[m] !== null && busySlot.current[m] !== key) return; busySlot.current[m] = key; }
                else { if (busySlot.current[m] !== key) return; busySlot.current[m] = null; }
                setBusyState((b) => (b[m] === id ? b : { ...b, [m]: id }));
              }}
              engine={engine} models={models} hw={hw} loadingId={loadingId}
              onLoad={(x) => void loadModel(x)} onUnload={() => void unload()} onCancelLoad={() => void cancelLoad()} onManage={manage} refreshEngine={refreshEngine} onNewChat={newChat}
              {...(() => {
                // The session's own project; a session from before projects works in every added folder.
                const cur = m === "code" ? chats.find((c) => c.id === chatId) : undefined;
                const legacy = !!cur && !cur.project;
                const project = cur ? cur.project ?? "" : activeProject;
                return { project, legacy, roots: m !== "code" ? [] : legacy ? workspaces : project && workspaces.includes(project) ? [project] : [] };
              })()}
              otherBusy={(["chat", "code"] as const).some((mm) => busy[mm] !== null && !(mm === m && busySlot.current[mm] === key))}
              projects={workspaces} onPickProject={pickProject} onAddFolder={() => void addFolder()} onRemoveFolder={(x) => void removeFolder(x)} onOpenFolder={openFolder}
            />
          </div>
        ))}
        <Suspense fallback={<div className="screen-loading"><span className="spin" /></div>}>
        {screen === "welcome" && <Welcome hw={hw} engine={engine} onLoadModel={loadByName} onDone={() => setScreen("main")} onImported={refreshEngine} />}
        {screen === "models" && <ModelsScreen engine={engine} models={models} hw={hw} loadingId={loadingId} onLoad={(m) => void loadModel(m)} onUnload={() => void unload()} onBack={() => setScreen("main")} refresh={refreshEngine} onLoadByName={loadByName} />}
        </Suspense>
      </main>
      {screen === "settings" && (
        // Settings open as their own full window: only settings, with room to read them.
        <div className="settings-overlay" role="dialog" aria-modal="true" aria-label={t("settings.title")}>
          <Suspense fallback={<div className="screen-loading"><span className="spin" /></div>}>
            <SettingsScreen info={info} hw={hw} initialSection={settingsSection} onModels={() => setScreen("models")} loadingId={loadingId} onLoad={(m) => void loadModel(m)} onUnload={() => void unload()} onLoadByName={loadByName} onBack={() => setScreen("main")} onCleared={async () => { setParked({ chat: null, code: null }); setActive({ chat: null, code: null }); setFresh({ chat: keySeq.current++, code: keySeq.current++ }); await refreshChats(); }} />
          </Suspense>
        </div>
      )}
      {inTauri && update && updateDialog && settings.updateCheck && update.latest !== settings.skippedVersion && (
        <UpdateDialog info={update} portable={!!info?.portable} onLater={() => setUpdateDialog(false)} onSkip={() => { setSetting("skippedVersion", update.latest); setUpdateDialog(false); }} />
      )}
      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} items={paletteItems} />
      {crashed && !engine.running && (
        <div className="crash-bar" role="alert" data-testid="crash-bar">
          <Icon name="alert" size={16} />
          <span>{t("crash.text", { model: prettyModel(crashed.id) })}</span>
          <button className="btn-primary sm" onClick={() => { const m = crashed; setCrashed(null); void loadModel(m); }} data-testid="crash-restart">{t("crash.restart")}</button>
          <button className="icon-btn" onClick={() => setCrashed(null)} aria-label={t("models.dismiss")}><Icon name="x" size={14} /></button>
        </div>
      )}
      <ConfirmHost />
      <Toasts />
    </div>
  );
}
