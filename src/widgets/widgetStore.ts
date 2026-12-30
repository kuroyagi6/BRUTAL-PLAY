// Which desktop widgets are switched on (desktop right-click → ADD WIDGET).
// A module store so the menu registry, App and the widget layer all read the
// same answer without threading props. Persisted to localStorage.
//
// 'youtube' is the pinned YouTube player: on = the player lives on the desktop
// as a card instead of in its window.
import { useSyncExternalStore } from 'react';

export type WidgetId = 'youtube' | 'nowPlaying' | 'upNext' | 'lyricLine' | 'stats' | 'radar';

export const WIDGET_ORDER: WidgetId[] = ['youtube', 'nowPlaying', 'upNext', 'lyricLine', 'stats', 'radar'];

const KEY = 'brutal-widgets';
// Radar was always shown when its opt-in was on, so it stays on by default.
const DEFAULT: WidgetId[] = ['radar'];

function load(): Set<WidgetId> {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const arr = JSON.parse(raw);
      if (Array.isArray(arr)) return new Set(arr.filter((x): x is WidgetId => WIDGET_ORDER.includes(x)));
    }
  } catch {
    /* fall through to defaults */
  }
  return new Set(DEFAULT);
}

let on = load();
const listeners = new Set<() => void>();

export function widgetOn(id: WidgetId): boolean {
  return on.has(id);
}

export function setWidget(id: WidgetId, value: boolean) {
  if (on.has(id) === value) return;
  const next = new Set(on);
  if (value) next.add(id);
  else next.delete(id);
  on = next;
  try {
    localStorage.setItem(KEY, JSON.stringify([...on]));
  } catch {
    /* storage full or blocked: still works for this session */
  }
  listeners.forEach((l) => l());
}

export const toggleWidget = (id: WidgetId) => setWidget(id, !on.has(id));

export function useWidgets(): Set<WidgetId> {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => on,
    () => on
  );
}
