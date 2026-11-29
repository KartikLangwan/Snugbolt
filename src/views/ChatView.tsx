import { useCallback, useEffect, useRef, useState } from "react";
import { backend, type Message } from "../lib/backend";
import { demoReply, streamText } from "../lib/demo";
import { useSettings } from "../lib/settings";
import { useT } from "../lib/useT";

interface Props {
  chatId: number | null;
  onChatCreated: (id: number) => void | Promise<void>;
  onChanged: () => void | Promise<void>;
}

interface Meta { sources: number; results: number }

export function ChatView({ chatId, onChatCreated, onChanged }: Props) {
  const t = useT();
  const settings = useSettings();
  const [messages, setMessages] = useState<Message[]>([]);
  const [meta, setMeta] = useState<Record<number, Meta>>({});
  const [input, setInput] = useState("");
  const [step, setStep] = useState<string | null>(null);
  const [live, setLive] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const idRef = useRef<number | null>(chatId);
  const abortRef = useRef<AbortController | null>(null);
  const bottomRef = useRef<HTMLDivElement>(null);

  // First mount: load the open chat's history.
  useEffect(() => {
    if (chatId !== null) void backend.listMessages(chatId).then(setMessages);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The parent switched chats (not the chat we just created ourselves): reset and load.
  useEffect(() => {
    if (chatId === idRef.current) return;
    abortRef.current?.abort();
    idRef.current = chatId;
    setLive(null); setStep(null); setBusy(false); setMeta({});
    if (chatId === null) setMessages([]);
    else void backend.listMessages(chatId).then(setMessages);
  }, [chatId]);

  useEffect(() => { bottomRef.current?.scrollIntoView({ block: "end" }); }, [messages, live, step]);

  const generate = useCallback(async (cid: number, prompt: string) => {
    const reply = demoReply(prompt, settings.webSearch);
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    setBusy(true);
    let text = "";
    try {
      if (reply.steps.length) {
        setStep(`${t("chat.searching")} · ${t("chat.results", { n: reply.steps[0].results })}`);
        await new Promise((r) => setTimeout(r, 700));
      }
      setLive("");
      for await (const piece of streamText(reply.text, ctrl.signal)) { text += piece; setLive(text); }
    } finally {
      setStep(null); setLive(null); setBusy(false);
      if (text) {
        const saved = await backend.addMessage(cid, "assistant", text, "local");
        setMessages((m) => [...m, saved]);
        setMeta((x) => ({ ...x, [saved.id]: { sources: ctrl.signal.aborted ? 0 : reply.sources, results: reply.steps[0]?.results ?? 0 } }));
        await onChanged();
      }
    }
  }, [settings.webSearch, t, onChanged]);

  const send = useCallback(async () => {
    const text = input.trim();
    if (!text || busy) return;
    setInput("");
    let cid = idRef.current;
    if (cid === null) {
      const title = settings.autoTitle ? text.slice(0, 40) : t("nav.newChat");
      const c = await backend.createChat(title, "chat");
      cid = c.id; idRef.current = c.id;
      await onChatCreated(c.id);
    }
    const saved = await backend.addMessage(cid, "user", text, "local");
    setMessages((m) => [...m, saved]);
    await generate(cid, text);
  }, [input, busy, settings.autoTitle, t, onChatCreated, generate]);

  const retry = useCallback(async () => {
    const cid = idRef.current;
    const lastUser = [...messages].reverse().find((m) => m.role === "user");
    if (cid === null || !lastUser || busy) return;
    await generate(cid, lastUser.content);
  }, [messages, busy, generate]);

  const copy = (s: string) => { try { void navigator.clipboard.writeText(s); } catch { /* clipboard unavailable */ } };

  const onKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
    const wantsSend = settings.enterSends ? !e.shiftKey : e.ctrlKey;
    if (wantsSend) { e.preventDefault(); void send(); }
  };

  const lastAiId = [...messages].reverse().find((m) => m.role === "assistant")?.id;

  return (
    <div className="chat">
      <div className="banner">{t("chat.demoBanner")}</div>
      <div className="messages">
        {messages.length === 0 && live === null && step === null ? (
          <div className="empty-hero">
            <img src="/logo.png" alt="" />
            <h2>{t("chat.empty.title")}</h2>
            <p>{t("chat.empty.sub")}</p>
          </div>
        ) : (
          <div className="messages-inner">
            {messages.map((m) =>
              m.role === "user" ? (
                <div key={m.id} className="msg-user">{m.content}</div>
              ) : (
                <div key={m.id} className="msg-ai">
                  {m.content}
                  {(meta[m.id]?.sources ?? 0) > 0 && (
                    <div className="chips">
                      {Array.from({ length: meta[m.id].sources }, (_, i) => <span key={i} className="pill blue">{i + 1} · {t("chat.source")}</span>)}
                    </div>
                  )}
                  <div className="msg-meta">
                    <span className={"pill " + (m.origin === "cloud" ? "warn" : "ok")}>{m.origin === "cloud" ? t("badge.cloud") : t("badge.local")}</span>
                    <button onClick={() => copy(m.content)}>{t("chat.copy")}</button>
                    {m.id === lastAiId && <button onClick={() => void retry()}>{t("chat.retry")}</button>}
                  </div>
                </div>
              ),
            )}
            {step && <div className="tool-step">⚡ {step}</div>}
            {live !== null && <div className="msg-ai">{live || "…"}</div>}
            <div ref={bottomRef} />
          </div>
        )}
      </div>
      <div className="composer">
        <div className="composer-box">
          <textarea rows={1} value={input} placeholder={t("chat.placeholder")} onChange={(e) => setInput(e.target.value)} onKeyDown={onKey} />
          {busy ? (
            <button className="send" onClick={() => abortRef.current?.abort()}>{t("chat.stop")}</button>
          ) : (
            <button className="send" disabled={!input.trim()} onClick={() => void send()}>{t("chat.send")} ⚡</button>
          )}
        </div>
      </div>
    </div>
  );
}
