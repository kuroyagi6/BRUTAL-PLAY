// The song BRUTAL reopens on: the last one selected, and how far into it.
// Kept in localStorage (`brutal-lastTrack`), written at most every few seconds
// while playing. Pure helpers + a tiny store so the engine only calls two fns.

export interface LastTrack {
  id: string;
  /** Seconds into the song. */
  t: number;
}

const KEY = 'brutal-lastTrack';

export function loadLastTrack(): LastTrack | null {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || 'null');
    if (!v || typeof v.id !== 'string' || !v.id) return null;
    const t = Number(v.t);
    return { id: v.id, t: isFinite(t) && t > 0 ? t : 0 };
  } catch {
    return null;
  }
}

export function saveLastTrack(v: LastTrack): void {
  try {
    localStorage.setItem(KEY, JSON.stringify({ id: v.id, t: Math.floor(v.t) }));
  } catch {
    /* storage full / blocked: reopening on the first song is the fallback */
  }
}

/** Where to pick a song back up: not in the first or last few seconds. */
export function resumeAt(saved: number, duration: number): number {
  if (!isFinite(saved) || saved < 5) return 0;
  if (isFinite(duration) && duration > 0 && saved > duration - 10) return 0;
  return saved;
}
