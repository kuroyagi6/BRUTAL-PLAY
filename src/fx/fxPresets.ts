// FX presets: a saved sound (EQ, drive, reverb, echo, width) that a playlist can
// be wired to. Playing that playlist fades its preset in; playing anything else
// fades back to the user's own settings. Pure math and data only — no React, no
// audio nodes — so the rules are testable (fxPresets.test.ts).
//
// Not in a preset on purpose: volume, speed, crossfade and normalize. Those are
// how you listen, not how a kind of music should sound.

export interface FxValues {
  bass: number;
  mid: number;
  treble: number;
  drive: number;
  reverb: number;
  delay: number;
  /** Seconds; one of the rack's fixed echo times. */
  delayTime: number;
  width: number;
}

export interface FxPreset {
  id: string;
  name: string;
  values: FxValues;
}

/** playlist id → preset id. A playlist takes at most one preset. */
export type FxLinks = Record<string, string>;

export const FLAT: FxValues = { bass: 0, mid: 0, treble: 0, drive: 0, reverb: 0, delay: 0, delayTime: 0.3, width: 100 };

const RANGES: Record<keyof FxValues, [number, number]> = {
  bass: [-12, 12], mid: [-12, 12], treble: [-12, 12],
  drive: [0, 100], reverb: [0, 100], delay: [0, 100],
  delayTime: [0.05, 1], width: [0, 200],
};

const clampNum = (v: unknown, [lo, hi]: [number, number], dflt: number) =>
  typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : dflt;

/** Coerce anything read back from storage into valid values (missing → flat). */
export function cleanValues(v: unknown): FxValues {
  const o = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>;
  const out = {} as FxValues;
  (Object.keys(FLAT) as (keyof FxValues)[]).forEach((k) => { out[k] = clampNum(o[k], RANGES[k], FLAT[k]); });
  return out;
}

export function sameValues(a: FxValues, b: FxValues): boolean {
  return (Object.keys(FLAT) as (keyof FxValues)[]).every((k) => Math.abs(a[k] - b[k]) < 1e-6);
}

/**
 * The preset a playing source asks for, or null. Only playlists carry presets;
 * a folder, album, video, or playback started from Library/Spotlight (source
 * null) plays with the user's own settings.
 */
export function presetForSource(
  presets: FxPreset[],
  links: FxLinks,
  source: { kind: string; key: string } | null,
): FxPreset | null {
  if (!source || source.kind !== 'playlist') return null;
  const id = links[source.key];
  return (id && presets.find((p) => p.id === id)) || null;
}

/**
 * A point on the glide from `a` to `b` (t in 0..1). Sliders move in whole
 * steps like the rack's own; the echo time is a fixed choice, so it switches
 * halfway instead of sliding through values the rack can't show.
 */
export function lerpValues(a: FxValues, b: FxValues, t: number): FxValues {
  const k = Math.min(1, Math.max(0, t));
  const mix = (x: number, y: number) => Math.round(x + (y - x) * k);
  return {
    bass: mix(a.bass, b.bass),
    mid: mix(a.mid, b.mid),
    treble: mix(a.treble, b.treble),
    drive: mix(a.drive, b.drive),
    reverb: mix(a.reverb, b.reverb),
    delay: mix(a.delay, b.delay),
    delayTime: k < 0.5 ? a.delayTime : b.delayTime,
    width: Math.round((a.width + (b.width - a.width) * k) / 5) * 5,
  };
}

/** Link a playlist to a preset (replacing any preset it had). */
export function linkPlaylist(links: FxLinks, playlistId: string, presetId: string): FxLinks {
  return { ...links, [playlistId]: presetId };
}

export function unlinkPlaylist(links: FxLinks, playlistId: string): FxLinks {
  if (!(playlistId in links)) return links;
  const { [playlistId]: _gone, ...rest } = links;
  return rest;
}

/** Drop every link to a deleted preset. */
export function unlinkPreset(links: FxLinks, presetId: string): FxLinks {
  return Object.fromEntries(Object.entries(links).filter(([, p]) => p !== presetId));
}

/** A name not already taken: "GYM", then "GYM 2", "GYM 3"… */
export function uniqueName(presets: FxPreset[], wanted: string): string {
  const base = wanted.trim().toUpperCase().slice(0, 24) || 'PRESET';
  const taken = new Set(presets.map((p) => p.name));
  if (!taken.has(base)) return base;
  for (let n = 2; ; n++) if (!taken.has(`${base} ${n}`)) return `${base} ${n}`;
}
