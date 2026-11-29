// Appearance choices: accent colour, text size, density, motion, contrast. Applied as attributes on <html>.
export const ACCENTS = [
  { id: "blue", color: "#3a6fee" },
  { id: "violet", color: "#7a5af8" },
  { id: "teal", color: "#0e9aa7" },
  { id: "green", color: "#1f9d62" },
  { id: "orange", color: "#e8710a" },
  { id: "pink", color: "#d6336c" },
] as const;

export const TEXT_ZOOM: Record<string, number> = { small: 0.92, normal: 1, large: 1.12, xlarge: 1.25 };

export function textZoom(size: unknown): number {
  return TEXT_ZOOM[String(size)] ?? 1;
}

export function accentId(v: unknown): string {
  return ACCENTS.some((a) => a.id === v) ? String(v) : "blue";
}

export function applyAppearance(root: HTMLElement, s: { accent: unknown; textSize: unknown; density: unknown; reduceMotion: unknown; highContrast: unknown }) {
  root.dataset.accent = accentId(s.accent);
  root.dataset.density = s.density === "compact" ? "compact" : "comfortable";
  root.dataset.motion = s.reduceMotion ? "reduced" : "full";
  root.dataset.contrast = s.highContrast ? "high" : "normal";
  root.style.setProperty("--ui-zoom", String(textZoom(s.textSize)));
}
