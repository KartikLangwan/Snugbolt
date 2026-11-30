import { useEffect, useState } from "react";
import { backend } from "./backend";
import type { SystemUsage } from "./types";

/** Free memory, read every 15 seconds while `on` (only while a model is loaded, to stay light). */
export function useSystemUsage(on: boolean): SystemUsage | null {
  const [u, setU] = useState<SystemUsage | null>(null);
  useEffect(() => {
    if (!on) { setU(null); return; }
    let alive = true;
    const read = () => { void backend.systemStatus().then((x) => { if (alive) setU(x); }).catch(() => {}); };
    read();
    const id = setInterval(read, 15000);
    return () => { alive = false; clearInterval(id); };
  }, [on]);
  return u;
}
