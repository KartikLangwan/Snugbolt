// Pictures in a message. The picture itself is a small JPEG file in the app's data folder; the message
// text only carries a marker `[[image: file.jpg]]`, so chats stay small and the files can be reused.

export const MAX_IMAGES = 4;
/** Longest side after downscaling. Smaller pictures mean faster answers and less context used. */
export const MAX_SIDE = 1024;

const MARK = /\[\[image: ([A-Za-z0-9._-]+)\]\]\n?/g;

export function withImages(text: string, names: string[]): string {
  return [text.trim(), ...names.map((n) => `[[image: ${n}]]`)].filter(Boolean).join("\n");
}

export function splitImages(content: string): { text: string; images: string[] } {
  const images: string[] = [];
  const text = content.replace(MARK, (_m, n: string) => { images.push(n); return ""; }).trim();
  return { text, images };
}

export function imageMarkers(content: string): string {
  return splitImages(content).images.map((n) => `[[image: ${n}]]`).join("\n");
}

/** Scale (width, height) so the longest side is at most `max`, never enlarging. */
export function fitSize(w: number, h: number, max = MAX_SIDE): { w: number; h: number } {
  const k = Math.min(1, max / Math.max(w, h, 1));
  return { w: Math.max(1, Math.round(w * k)), h: Math.max(1, Math.round(h * k)) };
}

/** A picture file as a `data:` URL. The desktop window only allows `data:` images (its security policy has no `blob:`),
 *  so a file from the picker or the clipboard is read this way instead of through an object URL. */
export function readAsDataUrl(b: Blob): Promise<string> {
  return new Promise((ok, bad) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result));
    r.onerror = () => bad(new Error("That file could not be read."));
    r.readAsDataURL(b);
  });
}

/** Decode a picture, shrink it and re-encode as JPEG (transparent areas become white). */
export async function downscale(src: Blob | string): Promise<string> {
  const url = typeof src === "string" ? src : await readAsDataUrl(src);
  const img = new Image();
  img.decoding = "async";
  await new Promise<void>((ok, bad) => { img.onload = () => ok(); img.onerror = () => bad(new Error("That file is not a picture the app can read.")); img.src = url; });
  const { w, h } = fitSize(img.naturalWidth, img.naturalHeight);
  const c = document.createElement("canvas");
  c.width = w; c.height = h;
  const g = c.getContext("2d");
  if (!g) throw new Error("Pictures are not available here.");
  g.fillStyle = "#fff";
  g.fillRect(0, 0, w, h);
  g.drawImage(img, 0, 0, w, h);
  return c.toDataURL("image/jpeg", 0.85);
}
