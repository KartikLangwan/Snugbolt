// One API for the UI. Inside Tauri it calls Rust; in a plain browser (dev preview, screenshots)
// it falls back to a small in-memory store so the UI can be developed and tested anywhere.
import { invoke } from "@tauri-apps/api/core";

export interface Chat { id: number; title: string; mode: string; updated_at: number }
export interface Message { id: number; chat_id: number; role: string; content: string; origin: string; created_at: number }
export interface AppInfo { name: string; version: string; portable: boolean; tagline: string; runtime: "tauri" | "browser" }
export type Fit = "gpu" | "tight" | "partial" | "too_big";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const mem = { chats: [] as Chat[], messages: [] as Message[], nextChat: 1, nextMsg: 1 };
const nowS = () => Math.floor(Date.now() / 1000);

export const backend = {
  async appInfo(): Promise<AppInfo> {
    if (inTauri) return { ...(await invoke<Omit<AppInfo, "runtime">>("app_info")), runtime: "tauri" };
    return { name: "Snugbolt", version: "0.1.0", portable: false, tagline: "Fast AI that stays home.", runtime: "browser" };
  },
  async listChats(): Promise<Chat[]> {
    if (inTauri) return invoke("list_chats");
    return [...mem.chats].sort((a, b) => b.updated_at - a.updated_at || b.id - a.id);
  },
  async createChat(title: string, mode: string): Promise<Chat> {
    if (inTauri) return invoke("create_chat", { title, mode });
    const c = { id: mem.nextChat++, title, mode, updated_at: nowS() };
    mem.chats.push(c);
    return c;
  },
  async renameChat(id: number, title: string): Promise<void> {
    if (inTauri) return invoke("rename_chat", { id, title });
    const c = mem.chats.find((x) => x.id === id);
    if (c) c.title = title;
  },
  async deleteChat(id: number): Promise<void> {
    if (inTauri) return invoke("delete_chat", { id });
    mem.chats = mem.chats.filter((c) => c.id !== id);
    mem.messages = mem.messages.filter((m) => m.chat_id !== id);
  },
  async listMessages(chatId: number): Promise<Message[]> {
    if (inTauri) return invoke("list_messages", { chatId });
    return mem.messages.filter((m) => m.chat_id === chatId);
  },
  async addMessage(chatId: number, role: string, content: string, origin = "local"): Promise<Message> {
    if (inTauri) return invoke("add_message", { chatId, role, content, origin });
    const m = { id: mem.nextMsg++, chat_id: chatId, role, content, origin, created_at: nowS() };
    mem.messages.push(m);
    const c = mem.chats.find((x) => x.id === chatId);
    if (c) c.updated_at = nowS();
    return m;
  },
  async clearAll(): Promise<void> {
    if (inTauri) return invoke("clear_all_data");
    mem.chats = [];
    mem.messages = [];
  },
  async modelFit(modelBytes: number, vramBytes: number, ramBytes: number): Promise<Fit> {
    if (inTauri) return invoke("model_fit", { modelBytes, vramBytes, ramBytes });
    return estimateFitMirror(modelBytes, vramBytes, ramBytes);
  },
};

/** Mirror of snugbolt_core::fit::estimate_fit for browser preview only. Parity is unit-tested. */
export function estimateFitMirror(model: number, vram: number, ram: number): Fit {
  const MB = 1024 * 1024;
  const need = model + 700 * MB;
  const usable = Math.floor(vram / 10) * 9;
  if (vram > 0 && need <= Math.floor((usable * 9) / 10)) return "gpu";
  if (vram > 0 && need <= usable) return "tight";
  if (need <= Math.floor(ram / 10) * 7) return "partial";
  return "too_big";
}
