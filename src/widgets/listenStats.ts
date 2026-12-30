// Today's listening, for the STATS widget: time spent playing and how many
// songs were played (a song counts once it has played 30 seconds). Music and
// YouTube both count. Kept on this computer only; resets at midnight.
//
// BRUTAL kept no listening history before this (2026-12-25), so it starts at 0.
import React from 'react';

export interface DayStats {
  day: string;
  seconds: number;
  songs: number;
  /** Ids already counted today, so replaying a song doesn't count it twice. */
  counted: string[];
}

const KEY = 'brutal-listenStats';
export const COUNT_AFTER_S = 30;

export const today = (d = new Date()) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;

const fresh = (day: string): DayStats => ({ day, seconds: 0, songs: 0, counted: [] });

/** One second of playback of `trackId` (pure). `playedOnTrack` is seconds so far on it. */
export function tick(s: DayStats, day: string, trackId: string | null, playedOnTrack: number): DayStats {
  const base = s.day === day ? s : fresh(day);
  const next = { ...base, seconds: base.seconds + 1 };
  if (trackId && playedOnTrack >= COUNT_AFTER_S && !base.counted.includes(trackId)) {
    next.songs = base.songs + 1;
    next.counted = [...base.counted, trackId];
  }
  return next;
}

function load(): DayStats {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const s = JSON.parse(raw);
      if (s && typeof s.day === 'string') return { ...fresh(s.day), ...s };
    }
  } catch {
    /* start fresh */
  }
  return fresh(today());
}

let stats = typeof localStorage === 'undefined' ? fresh(today()) : load();
const listeners = new Set<() => void>();
const save = () => {
  try {
    localStorage.setItem(KEY, JSON.stringify(stats));
  } catch {
    /* ignore */
  }
};

/** Today's numbers (yesterday's read as zero). */
export function useListenStats(): DayStats {
  const s = React.useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => stats,
    () => stats
  );
  return s.day === today() ? s : fresh(today());
}

/** Count while something plays. Mounted once, in App. */
export function useListenCounter(isPlaying: boolean, trackId: string | null | undefined) {
  const played = React.useRef<{ id: string | null; s: number }>({ id: null, s: 0 });
  const id = trackId ?? null;
  React.useEffect(() => {
    if (played.current.id !== id) played.current = { id, s: 0 };
  }, [id]);
  React.useEffect(() => {
    if (!isPlaying) return;
    let n = 0;
    const t = setInterval(() => {
      played.current.s += 1;
      stats = tick(stats, today(), played.current.id, played.current.s);
      listeners.forEach((l) => l());
      if (++n % 10 === 0) save();
    }, 1000);
    return () => {
      clearInterval(t);
      save();
    };
  }, [isPlaying]);
}

export function formatListen(seconds: number): string {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return h ? `${h}h ${m}m` : `${m}m`;
}
