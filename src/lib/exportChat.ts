import { splitImages } from "./images";
import { splitAttachments } from "./attachments";
import type { Item } from "./types";

/** A readable Markdown copy of a conversation (for the Export button). */
export function chatToMarkdown(title: string, items: Item[], appName = "Snugbolt"): string {
  const out: string[] = [`# ${title || "Chat"}`, "", `_Exported from ${appName}. Generated on your PC._`, ""];
  for (const it of items) {
    if (it.kind === "user") {
      const { text: t0, files } = splitAttachments(it.text);
      const { text, images } = splitImages(t0);
      out.push(`**You:** ${text}`);
      for (const f of files) out.push(`> Attached: ${f.name}`);
      if (images.length) out.push(`> ${images.length} picture${images.length > 1 ? "s" : ""} attached`);
      out.push("");
    } else if (it.kind === "ai") {
      out.push(`**${appName}:**`, "", it.text, "");
    } else if (it.kind === "tool") {
      const c = it.card;
      out.push(`> Tool: ${c.summary ?? c.name} (${c.status})`);
      if (c.name === "run_command" && c.args.command) out.push("> ```", `> $ ${c.args.command}`, "> ```");
      out.push("");
    } else if (it.kind === "sources") {
      out.push("Sources:", ...it.items.map((s, i) => `${i + 1}. [${s.title}](${s.url})`), "");
    }
  }
  return out.join("\n").replace(/\n{3,}/g, "\n\n").trim() + "\n";
}

export function safeFileName(title: string): string {
  return (title.trim() || "chat").replace(/[\\/:*?"<>|\n\r]+/g, " ").replace(/\s+/g, " ").slice(0, 60).trim() + ".md";
}
