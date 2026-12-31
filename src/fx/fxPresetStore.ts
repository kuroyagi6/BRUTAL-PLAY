import React from 'react';
import {
  cleanValues, linkPlaylist, unlinkPlaylist, unlinkPreset, uniqueName,
  type FxLinks, type FxPreset, type FxValues,
} from './fxPresets';

/**
 * The FX preset store, module-level so App (desktop icons, cables, auto-apply)
 * and the FX RACK read one copy. usePersistentState instances don't sync with
 * each other, so a second owner would be a divergent copy of the same key.
 *
 * Saved: the presets, which playlist wears which preset, and `base` — the
 * user's own settings, held while a preset is playing so they can be put back
 * (also across a restart that happens mid-preset).
 * Not saved: `audition` (a preset tried from its desktop icon, for one song) and
 * `active` (what the auto-apply is showing right now, for the rack's status).
 */
interface State {
  presets: FxPreset[];
  links: FxLinks;
  base: FxValues | null;
  audition: string | null;
  active: { presetId: string; via: 'playlist' | 'audition'; playlistId?: string } | null;
}

const K_PRESETS = 'brutal-fxPresets';
const K_LINKS = 'brutal-fxLinks';
const K_BASE = 'brutal-fxBase';

function read<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw == null ? fallback : (JSON.parse(raw) as T);
  } catch {
    return fallback;
  }
}
function write(key: string, value: unknown) {
  try {
    if (value == null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch { /* storage full: still works for this run */ }
}

function loadPresets(): FxPreset[] {
  const raw = read<unknown>(K_PRESETS, []);
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((p) => p && typeof p.id === 'string' && typeof p.name === 'string')
    .map((p) => ({ id: p.id, name: p.name, values: cleanValues(p.values) }));
}
function loadLinks(): FxLinks {
  const raw = read<unknown>(K_LINKS, {});
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  return Object.fromEntries(Object.entries(raw as Record<string, unknown>).filter(([, v]) => typeof v === 'string')) as FxLinks;
}

let state: State = {
  presets: loadPresets(),
  links: loadLinks(),
  base: (() => { const b = read<unknown>(K_BASE, null); return b ? cleanValues(b) : null; })(),
  audition: null,
  active: null,
};
const listeners = new Set<() => void>();

function set(patch: Partial<State>) {
  state = { ...state, ...patch };
  if ('presets' in patch) write(K_PRESETS, state.presets);
  if ('links' in patch) write(K_LINKS, state.links);
  if ('base' in patch) write(K_BASE, state.base);
  listeners.forEach((l) => l());
}

export const fxStore = {
  get: () => state,

  /** Save the rack's current sound as a new preset; returns it. */
  create(name: string, values: FxValues): FxPreset {
    const preset = { id: `fx-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`, name: uniqueName(state.presets, name), values };
    set({ presets: [...state.presets, preset] });
    return preset;
  },
  /** Overwrite a preset's sound (the rack's SAVE TO …). */
  save(id: string, values: FxValues) {
    set({ presets: state.presets.map((p) => (p.id === id ? { ...p, values } : p)) });
  },
  rename(id: string, name: string) {
    const others = state.presets.filter((p) => p.id !== id);
    set({ presets: state.presets.map((p) => (p.id === id ? { ...p, name: uniqueName(others, name) } : p)) });
  },
  remove(id: string) {
    set({
      presets: state.presets.filter((p) => p.id !== id),
      links: unlinkPreset(state.links, id),
      audition: state.audition === id ? null : state.audition,
    });
  },
  link(playlistId: string, presetId: string) { set({ links: linkPlaylist(state.links, playlistId, presetId) }); },
  unlink(playlistId: string) { set({ links: unlinkPlaylist(state.links, playlistId) }); },

  setBase(base: FxValues | null) { set({ base }); },
  setAudition(id: string | null) { set({ audition: id }); },
  setActive(active: State['active']) {
    const a = state.active;
    if (a === active || (a && active && a.presetId === active.presetId && a.via === active.via && a.playlistId === active.playlistId)) return;
    set({ active });
  },
};

function subscribe(l: () => void) {
  listeners.add(l);
  return () => { listeners.delete(l); };
}

/** Re-render on any preset change. */
export function useFxStore(): State {
  return React.useSyncExternalStore(subscribe, () => state);
}
