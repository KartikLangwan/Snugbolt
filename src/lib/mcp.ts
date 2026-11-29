// MCP servers: types and helpers shared by the Settings editor and the browser preview.

export interface McpConfig {
  name: string; enabled: boolean; kind: "stdio" | "http"; command: string; args: string[]; env: Record<string, string>;
  url: string; headers: Record<string, string>; trusted: boolean;
}
export interface McpServerInfo { config: McpConfig; running: boolean; error: string | null; tools: { name: string; description: string }[] }

/** Split a command line into arguments, keeping "quoted parts" together. */
export function splitArgs(line: string): string[] {
  const out: string[] = [];
  let cur = "";
  let quote: string | null = null;
  let has = false;
  for (const ch of line.trim()) {
    if (quote) { if (ch === quote) quote = null; else cur += ch; }
    else if (ch === '"' || ch === "'") { quote = ch; has = true; }
    else if (/\s/.test(ch)) { if (cur || has) { out.push(cur); cur = ""; has = false; } }
    else cur += ch;
  }
  if (cur || has) out.push(cur);
  return out;
}

export function joinArgs(args: string[]): string {
  return args.map((a) => (/\s|"/.test(a) || a === "" ? `"${a.replace(/"/g, "'")}"` : a)).join(" ");
}

export const MCP_PRESETS: { id: string; name: string; command: string; args: string[]; needsFolder?: boolean }[] = [
  { id: "files", name: "files", command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem"], needsFolder: true },
  { id: "fetch", name: "fetch", command: "uvx", args: ["mcp-server-fetch"] },
  { id: "memory", name: "memory", command: "npx", args: ["-y", "@modelcontextprotocol/server-memory"] },
];

export function emptyConfig(kind: "stdio" | "http"): McpConfig {
  return { name: "", enabled: true, kind, command: "", args: [], env: {}, url: "", headers: {}, trusted: false };
}
