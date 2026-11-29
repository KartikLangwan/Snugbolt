import { applyAppearance } from "./lib/appearance";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CommandPalette, type PaletteItem } from "./components/CommandPalette";
import { Sidebar } from "./components/Sidebar";
import { Toasts } from "./components/Toasts";
import { toast } from "./lib/toast";
import { backend, inTauri, type AppInfo, type Chat, type UpdateInfo } from "./lib/backend";
import { openExternal } from "./lib/external";
import { Icon } from "./lib/icons";
import { getSettings, setSetting, useSettings } from "./lib/settings";
import type { EngineStatus, Hardware, LocalModel, Mode } from "./lib/types";
import { useT } from "./lib/useT";
import { ChatScreen } from "./views/ChatScreen";
import { Welcome } from "./views/Welcome";
import { ModelsScreen } from "./views/ModelsScreen";
import { SettingsScreen } from "./views/SettingsScreen";

type Screen = "main" | "models" | "settings" | "welcome";
const EMPTY_ENGINE: EngineStatus = { installed: false, version: null, running: false, model: null, loading: false, load_ms: 0 };

export default function App() {
  // Debug hook for the browser test of the crash screen (never active inside the desktop app).
  if (!inTauri && location.search.includes("crash=1")) throw new Error("test crash");
  const t = useT();
  const settings = useSettings();
  const [mode, setMode] = useState<Mode>("chat");
  const [screen, setScreen] = useState<Screen>("main");
  const [chats, setChats] = useState<Chat[]>([]);
  const [active, setActive] = useState<Record<Mode, number | null>>({ chat: null, code: null });
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [engine, setEngine] = useState<EngineStatus>(EMPTY_ENGINE);
  const [models, setModels] = useState<LocalModel[]>([]);
  const [hw, setHw] = useState<Hardware | null>(null);
  const [loadingId, setLoadingId] = useState<string | null>(null);
  const [workspaces, setWorkspaces] = useState<string[]>([]);
  const [fresh, setFresh] = useState<Record<Mode, number>>({ chat: 0, code: 0 }); // bump to reset a screen
  const autoloaded = useRef(false);
  const loadingRef = useRef(false); // a model load is in flight (state updates are async, a ref is not)

  const refreshChats = useCallback(async () => setChats(await backend.listChats()), []);
  const [dataReady, setDataReady] = useState(false);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [settingsSection, setSettingsSection] = useState("general");
  const refreshEngine = useCallback(async () => { setEngine(await backend.engineStatus()); setModels(await backend.listModels()); setDataReady(true); }, []);

  useEffect(() => {
    void backend.appInfo().then(setInfo);
    void backend.hardware().then(setHw);
    void backend.listWorkspaces().then(setWorkspaces);
    void refreshChats();
    void refreshEngine();
  }, [refreshChats, refreshEngine]);

  // Theme + language on <html>
  useEffect(() => {
    const root = document.documentElement;
    const dark = settings.theme === "dark" || (settings.theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
    root.dataset.theme = dark ? "dark" : "light";
    root.lang = settings.lang;
  }, [settings.theme, settings.lang]);
  useEffect(() => { applyAppearance(document.documentElement, settings); }, [settings.accent, settings.textSize, settings.density, settings.reduceMotion, settings.highContrast]); // eslint-disable-line react-hooks/exhaustive-deps

  const loadModel = useCallback(async (m: LocalModel) => {
    if (loadingRef.current) return; // one load at a time
    loadingRef.current = true;
    autoloaded.current = true; // any manual load also means "startup auto-load is done"
    setLoadingId(m.id);
    try {
      const s = getSettings();
      await backend.loadModel(m.path, { ctx: Number(s.context) || 8192, idleMinutes: Number(s.idleUnload) || 0, threads: Number(s.threads) || 0, flashAttn: !!s.flash });
      setSetting("lastModel", m.id);
    } catch (e) {
      toast.error(String(e));
    }
    loadingRef.current = false;
    setLoadingId(null);
    await refreshEngine();
  }, [refreshEngine]);

  const unload = useCallback(async () => { try { await backend.unloadModel(); } catch (e) { toast.error(String(e)); } await refreshEngine(); }, [refreshEngine]);

  // Load the last model once, in the background, so the first message is fast.
  useEffect(() => {
    if (autoloaded.current || !settings.autoload || !settings.lastModel || !engine.installed || engine.running || models.length === 0) return;
    const m = models.find((x) => x.id === settings.lastModel);
    if (m) { autoloaded.current = true; void loadModel(m); }
  }, [settings.autoload, settings.lastModel, engine.installed, engine.running, models, loadModel]);

  // Notice if the engine process died.
  useEffect(() => {
    if (!engine.running) return;
    const id = setInterval(() => void refreshEngine(), 8000);
    return () => clearInterval(id);
  }, [engine.running, refreshEngine]);

  // Opt-in, at most once a day: ask whether a newer version exists. Nothing is downloaded.
  useEffect(() => {
    if (!settings.updateCheck || Date.now() - Number(settings.lastUpdateCheck) < 20 * 3600 * 1000) return;
    setSetting("lastUpdateCheck", Date.now());
    void backend.checkUpdate().then((u) => { if (u?.newer) setUpdate(u); }).catch(() => {});
  }, [settings.updateCheck, settings.lastUpdateCheck]);

  // First run: nothing is set up yet, so open the welcome screen once.
  const welcomeChecked = useRef(false);
  useEffect(() => {
    if (!dataReady || welcomeChecked.current) return;
    welcomeChecked.current = true;
    if (!settings.welcomeDone && (!engine.installed || models.length === 0)) setScreen("welcome");
  }, [dataReady, engine.installed, models.length, settings.welcomeDone]);

  /** After a download: refresh the lists and start the model with this file name. */
  const loadByName = useCallback(async (fileName: string) => {
    const ms = await backend.listModels();
    setModels(ms);
    setEngine(await backend.engineStatus());
    const m = ms.find((x) => x.id === fileName);
    if (!m) throw new Error("The downloaded model was not found.");
    await loadModel(m);
  }, [loadModel]);

  /** "Manage models": the welcome flow if nothing is installed yet, otherwise the Models screen. */
  const manage = useCallback(() => setScreen(!engine.installed || models.length === 0 ? "welcome" : "models"), [engine.installed, models.length]);

  const addFolder = useCallback(async () => {
    try {
      const p = await backend.pickFolder();
      if (p) setWorkspaces(await backend.addWorkspace(p));
    } catch (e) { toast.error(String(e)); }
  }, []);

  const goMode = useCallback((m: Mode) => { setMode(m); setScreen("main"); }, []);
  const newChat = useCallback(() => { setActive((a) => ({ ...a, [mode]: null })); setFresh((f) => ({ ...f, [mode]: f[mode] + 1 })); setScreen("main"); }, [mode]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      const k = e.key.toLowerCase();
      if (k === "1") { e.preventDefault(); goMode("chat"); }
      else if (k === "2") { e.preventDefault(); goMode("code"); }
      else if (k === "3") { e.preventDefault(); setScreen("models"); }
      else if (k === "4") { e.preventDefault(); setScreen("settings"); }
      else if (k === "n") { e.preventDefault(); newChat(); }
      else if (k === "b") { e.preventDefault(); setSetting("sidebarOpen", !getSettings().sidebarOpen); }
      else if (k === "k") { e.preventDefault(); setPaletteOpen((o) => !o); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [goMode, newChat]);

  const paletteItems = useMemo<PaletteItem[]>(() => {
    const act = (id: string, label: string, icon: PaletteItem["icon"], run: () => void, hint?: string): PaletteItem => ({ id, label, icon, run, hint, group: "actions" });
    const items: PaletteItem[] = [
      act("new", mode === "code" ? t("nav.newSession") : t("nav.newChat"), "plus", newChat),
      act("chat", t("nav.chat"), "chat", () => goMode("chat"), "Ctrl+1"),
      act("code", t("nav.code"), "code", () => goMode("code"), "Ctrl+2"),
      act("models", t("nav.models"), "cpu", () => setScreen("models"), "Ctrl+3"),
      act("settings", t("nav.settings"), "settings", () => { setScreen("settings"); }, "Ctrl+4"),
      act("diag", t("palette.diagnostics"), "alert", () => { setSettingsSection("diagnostics"); setScreen("settings"); }),
      act("theme", t("palette.theme"), "eye", () => setSetting("theme", document.documentElement.dataset.theme === "dark" ? "light" : "dark")),
      act("sidebar", t("palette.sidebar"), "sidebar", () => setSetting("sidebarOpen", !getSettings().sidebarOpen), "Ctrl+B"),
      ...(["plan", "ask", "accept_edits", "full"] as const).map((pst) => act("posture-" + pst, t(`posture.${pst}` as const), "shield", () => setSetting("posture", pst), t("nav.code"))),
      ...models.map((m) => act("model-" + m.id, m.id.replace(/\.gguf$/i, ""), "cpu", () => void loadModel(m), t("picker.noModel"))),
    ];
    for (const c of chats) items.push({ id: "chat-" + c.id, label: c.title, hint: c.mode === "code" ? t("nav.code") : t("nav.chat"), icon: c.mode === "code" ? "code" : "chat", group: "chats", run: () => { setMode(c.mode === "code" ? "code" : "chat"); setActive((a) => ({ ...a, [c.mode === "code" ? "code" : "chat"]: c.id })); setScreen("main"); } });
    return items;
  }, [chats, models, mode, t, newChat, goMode, loadModel]);

  const activeId = active[mode];
  const activeChat = chats.find((c) => c.id === activeId);
  const title = activeChat?.title ?? "";

  return (
    <div className={"app" + (settings.sidebarOpen ? "" : " no-sidebar")}>
      {settings.sidebarOpen && (
        <Sidebar
          mode={mode} chats={chats} activeId={screen === "main" ? activeId : null}
          engineRunning={engine.running} engineModel={engine.model}
          onMode={goMode} onNew={newChat}
          onOpen={(id, m) => { const target = m ?? mode; setMode(target); setActive((a) => ({ ...a, [target]: id })); setScreen("main"); }}
          onPin={async (id, pinned) => { try { await backend.pinChat(id, pinned); await refreshChats(); } catch (e) { toast.error(String(e)); } }}
          onDelete={async (id) => { await backend.deleteChat(id); if (id === activeId) { setActive((a) => ({ ...a, [mode]: null })); setFresh((f) => ({ ...f, [mode]: f[mode] + 1 })); } await refreshChats(); }}
          onRename={async (id, ti) => { await backend.renameChat(id, ti); await refreshChats(); }}
          onSettings={() => setScreen("settings")} onModels={() => setScreen("models")}
          onCollapse={() => setSetting("sidebarOpen", false)}
          update={update && settings.updateCheck ? { version: update.latest, onOpen: () => void openExternal(update.url) } : null}
        />
      )}
      <main className="main">
        {!settings.sidebarOpen && <button className="icon-btn floating" onClick={() => setSetting("sidebarOpen", true)} aria-label={t("nav.expand")} title={t("nav.expand")}><Icon name="sidebar" /></button>}
        {screen === "main" && (
          <ChatScreen
            key={mode + fresh[mode]} mode={mode} chatId={activeId} title={title}
            onChatCreated={async (id) => { setActive((a) => ({ ...a, [mode]: id })); await refreshChats(); }}
            onChanged={refreshChats}
            engine={engine} models={models} hw={hw} loadingId={loadingId}
            onLoad={(m) => void loadModel(m)} onUnload={() => void unload()} onManage={manage} refreshEngine={refreshEngine} onNewChat={newChat}
            workspaces={workspaces} onAddFolder={() => void addFolder()}
            onRemoveFolder={async (p) => { try { setWorkspaces(await backend.removeWorkspace(p)); } catch (e) { toast.error(String(e)); } }}
          />
        )}
        {screen === "welcome" && <Welcome hw={hw} engine={engine} onLoadModel={loadByName} onDone={() => setScreen("main")} onImported={refreshEngine} />}
        {screen === "models" && <ModelsScreen engine={engine} models={models} hw={hw} loadingId={loadingId} onLoad={(m) => void loadModel(m)} onUnload={() => void unload()} onBack={() => setScreen("main")} refresh={refreshEngine} onLoadByName={loadByName} />}
        {screen === "settings" && <SettingsScreen info={info} hw={hw} initialSection={settingsSection} onBack={() => setScreen("main")} onCleared={async () => { setActive({ chat: null, code: null }); setFresh((f) => ({ chat: f.chat + 1, code: f.code + 1 })); await refreshChats(); }} />}
      </main>
      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} items={paletteItems} />
      <Toasts />
    </div>
  );
}
