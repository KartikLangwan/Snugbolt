import { useCallback, useEffect, useState } from "react";
import { backend, type AppInfo, type Chat } from "./lib/backend";
import { useSettings } from "./lib/settings";
import { useT } from "./lib/useT";
import { Sidebar } from "./components/Sidebar";
import { ChatView } from "./views/ChatView";
import { CodeView } from "./views/CodeView";
import { ModelsView } from "./views/ModelsView";
import { SettingsView } from "./views/SettingsView";

export type View = "chat" | "code" | "models" | "settings";

export default function App() {
  const t = useT();
  const settings = useSettings();
  const [view, setView] = useState<View>("chat");
  const [chats, setChats] = useState<Chat[]>([]);
  const [activeId, setActiveId] = useState<number | null>(null);
  const [info, setInfo] = useState<AppInfo | null>(null);

  const refresh = useCallback(async () => setChats(await backend.listChats()), []);

  useEffect(() => {
    void backend.appInfo().then(setInfo);
    void refresh();
  }, [refresh]);

  // Theme + language on <html>
  useEffect(() => {
    const root = document.documentElement;
    const dark = settings.theme === "dark" || (settings.theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
    root.dataset.theme = dark ? "dark" : "light";
    root.lang = settings.lang;
  }, [settings.theme, settings.lang]);

  const newChat = useCallback(() => {
    setActiveId(null);
    setView("chat");
  }, []);

  // Keyboard shortcuts: Ctrl+1..4 views, Ctrl+N new chat
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      const map: Record<string, View> = { "1": "chat", "2": "code", "3": "models", "4": "settings" };
      if (map[e.key]) { e.preventDefault(); setView(map[e.key]); }
      else if (e.key.toLowerCase() === "n") { e.preventDefault(); newChat(); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [newChat]);

  const mode = view === "code" ? "code" : "chat";
  const titles: Record<View, string> = { chat: t("nav.chat"), code: t("nav.code"), models: t("nav.models"), settings: t("nav.settings") };

  return (
    <div className="app">
      <Sidebar
        chats={chats} activeId={activeId} view={view}
        onNew={newChat} onView={setView}
        onOpen={(id) => { setActiveId(id); setView("chat"); }}
        onDelete={async (id) => { await backend.deleteChat(id); if (id === activeId) setActiveId(null); await refresh(); }}
      />
      <div className="main">
        <header className="topbar">
          <div className="group">
            {view === "chat" || view === "code" ? (
              <div className="seg" role="tablist" aria-label="Mode">
                <button role="tab" aria-selected={mode === "chat"} className={mode === "chat" ? "on" : ""} onClick={() => setView("chat")}>{t("nav.chat")}</button>
                <button role="tab" aria-selected={mode === "code"} className={mode === "code" ? "on" : ""} onClick={() => setView("code")}>{t("nav.code")}</button>
              </div>
            ) : (
              <span className="page-title">{titles[view]}</span>
            )}
          </div>
          <div className="group">
            <span className="pill plain">{t("top.noModel")}</span>
            <span className="pill ok">● {t("badge.local")}</span>
            <span className="pill plain">{settings.webSearch ? t("top.webSearchOn") : t("top.webSearchOff")}</span>
          </div>
        </header>
        <div className="content">
          {view === "chat" && <ChatView chatId={activeId} onChatCreated={async (id) => { setActiveId(id); await refresh(); }} onChanged={refresh} />}
          {view === "code" && <CodeView />}
          {view === "models" && <ModelsView />}
          {view === "settings" && <SettingsView info={info} onCleared={async () => { setActiveId(null); await refresh(); }} />}
        </div>
      </div>
    </div>
  );
}
