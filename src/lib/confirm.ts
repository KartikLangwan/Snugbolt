// An in-app confirmation. `window.confirm` is not reliable inside the desktop window (Cancel can still go on),
// so destructive actions ask with this: it resolves true only when the user presses the OK button.
import { useSyncExternalStore } from "react";

export interface ConfirmRequest { id: number; text: string; ok: string; danger: boolean; resolve: (v: boolean) => void }

let current: ConfirmRequest | null = null;
let n = 0;
const subs = new Set<() => void>();
const emit = () => subs.forEach((s) => s());

export function confirmDialog(text: string, ok: string, danger = true): Promise<boolean> {
  return new Promise((resolve) => {
    // A second question while one is open: the first one is cancelled.
    current?.resolve(false);
    current = { id: ++n, text, ok, danger, resolve: (v) => { if (current?.id === n) current = null; emit(); resolve(v); } };
    emit();
  });
}

export function useConfirm(): ConfirmRequest | null {
  return useSyncExternalStore((cb) => { subs.add(cb); return () => subs.delete(cb); }, () => current);
}
