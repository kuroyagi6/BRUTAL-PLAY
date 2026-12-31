import React from 'react';

/**
 * Pinned windows: a window pinned in place keeps its exact spot and shape
 * (free size, a snapped half/quarter, or maximized), can't be moved, resized,
 * stowed or closed, sits behind normal windows like a desktop widget, and
 * reopens where it was the next time BRUTAL starts.
 *
 * A module-level store keyed by window id (the same ids winState uses:
 * a panel id, `folder:<path>`, `playlist:<id>`, `video:<path>`), saved to
 * localStorage. BrutalWindow reads/writes it; the window manager asks it before
 * stowing or toggling; App reads it at startup to reopen pinned windows.
 */
export interface PinnedRect {
  x: number;
  y: number;
  width: number;
  height: number;
  maximized: boolean;
}

const KEY = 'brutal-windowPins';

function load(): Record<string, PinnedRect> {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) || '{}');
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
    const out: Record<string, PinnedRect> = {};
    for (const [id, r] of Object.entries(raw as Record<string, any>)) {
      if (r && [r.x, r.y, r.width, r.height].every((n) => typeof n === 'number' && Number.isFinite(n))) {
        out[id] = { x: r.x, y: r.y, width: r.width, height: r.height, maximized: !!r.maximized };
      }
    }
    return out;
  } catch {
    return {};
  }
}

let pins: Record<string, PinnedRect> = load();
const listeners = new Set<() => void>();

function commit(next: Record<string, PinnedRect>) {
  pins = next;
  try { localStorage.setItem(KEY, JSON.stringify(pins)); } catch { /* storage full: still pinned this run */ }
  listeners.forEach((l) => l());
}

export const isWindowPinned = (id: string) => id in pins;
export const pinnedRect = (id: string): PinnedRect | null => pins[id] ?? null;
export const pinnedWindowIds = () => Object.keys(pins);

export function pinWindow(id: string, rect: PinnedRect) {
  commit({ ...pins, [id]: rect });
}

export function unpinWindow(id: string) {
  if (!(id in pins)) return;
  const { [id]: _gone, ...rest } = pins;
  commit(rest);
}

function subscribe(l: () => void) {
  listeners.add(l);
  return () => { listeners.delete(l); };
}

/** Re-render when any pin changes; returns the current pin map. */
export function useWindowPins(): Record<string, PinnedRect> {
  return React.useSyncExternalStore(subscribe, () => pins);
}
