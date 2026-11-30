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
import { getSettings, setSetting, useSettings } from "./lib/settings";
import { getEngineState, refresh as refreshStore, useEngineStore } from "./lib/engineStore";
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
  // Window close button: minimise to the taskbar (default) or hide to the tray.
  useEffect(() => { void backend.setCloseToTray(!!settings.closeToTray).catch(() => {}); }, [settings.closeToTray]);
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
      if (!(e.ctrlKey || e.metaKey)) return;
      const k = e.key.toLowerCase();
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
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [goMode, newChat, openSettings]);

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
      ...(["plan", "ask", "accept_edits", "full"] as const).map((pst) => act("posture-" + pst, t(`posture.${pst}` as const), "shield", () => setSetting("posture", pst), t("nav.code"))),
      ...models.map((m) => act("model-" + m.id, prettyModel(m.id), "cpu", () => void loadModel(m), t("palette.loadModel"))),
    ];
    for (const c of chats) items.push({ id: "chat-" + c.id, label: c.title, hint: c.mode === "code" ? t("nav.code") : t("nav.chat"), icon: c.mode === "code" ? "code" : "chat", group: "chats", run: () => { const m = c.mode === "code" ? "code" : "chat"; setMode(m); show(m, c.id); setScreen("main"); } });
    return items;
  }, [chats, models, mode, t, newChat, goMode, loadModel, openSettings]);

  const activeId = active[mode];

  return (
    <div className={"app" + (settings.sidebarOpen ? "" : " no-sidebar")} style={settings.sidebarOpen ? { gridTemplateColumns: `${Number(settings.sidebarWidth) || 276}px 1fr` } : undefined}>
      {settings.sidebarOpen && (
        <Sidebar
          mode={mode} chats={chats} activeId={screen === "main" ? activeId : null}
          engineRunning={engine.running} engineModel={engine.model}
          onMode={goMode} onNew={newChat}
          onOpen={(id, m) => {
            const target = m ?? mode; setMode(target); show(target, id); setScreen("main");
            const pr = chats.find((c) => c.id === id)?.project; // opening a session selects its project
            if (target === "code" && pr && workspaces.includes(pr)) setSetting("activeProject", pr);
          }}
          projects={workspaces} activeProject={activeProject} onPickProject={pickProject} onAddProject={() => void addFolder()} onRemoveProject={(x) => void removeFolder(x)}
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
          onCollapse={() => setSetting("sidebarOpen", false)}
          update={update && settings.updateCheck ? { version: update.latest, onOpen: () => void openExternal(update.url) } : null}
        />
      )}
      {settings.sidebarOpen && <Resizer setting="sidebarWidth" side="left" min={220} max={440} fallback={276} label={t("nav.resize")} style={{ left: (Number(settings.sidebarWidth) || 276) - 3 }} />}
      <main className="main">
        {!settings.sidebarOpen && <button className="icon-btn floating" onClick={() => setSetting("sidebarOpen", true)} aria-label={t("nav.expand")} title={t("nav.expand")}><Icon name="sidebar" /></button>}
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
