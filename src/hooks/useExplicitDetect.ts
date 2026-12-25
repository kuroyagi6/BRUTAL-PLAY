// Fills the EXPLICIT sign on tracks whose tags carry no advisory, so the RATING
// filter works on a library that was never tagged. Rules live in
// library/explicitDetect; this hook only schedules them and writes results
// through the existing updateTrackDetails seam (persists like a hand-mark).
//
// - Lyrics scan: always on, offline. Re-runs when lyrics arrive (embedded,
//   pasted, or fetched from LRCLIB).
// - Deezer lookup: only when the user turns on ONLINE_EXPLICIT_DETECTION — it
//   sends artist + title to Deezer. Runs once per track in the background.
//
// Never touches a track that is already marked (tag, title convention, or hand),
// and never re-checks a track it already checked — so cycling a track back to
// unmarked by hand sticks.
import React from 'react';
import type { Track } from '../types';
import { makeFlagHook } from './useLocalFlag';
import {
  DETECT_VERSION,
  deezerTrackSearchUrl,
  explicitFromLyrics,
  isDetectable,
  lyricsText,
  parseDeezerExplicit,
  primaryArtist,
} from '../library/explicitDetect';

/** The opt-in that gates the Deezer half. Default OFF. */
export const useOnlineExplicit = makeFlagHook('brutal-onlineExplicit');

const STORE_KEY = 'brutal-explicit-detect';
/** Pause between Deezer lookups — a background job, not a race. */
const ONLINE_GAP_MS = 600;
/** Lyrics scanned per tick before yielding to the UI. */
const LYRICS_BATCH = 150;

interface Checked {
  v: number;
  /** track ids whose lyrics were scanned (keyed with lyric length, so new lyrics re-scan). */
  lyrics: Record<string, number>;
  /** track ids Deezer was asked about. */
  online: string[];
}

function readChecked(): { lyrics: Map<string, number>; online: Set<string> } {
  try {
    const raw = localStorage.getItem(STORE_KEY);
    const parsed = raw ? (JSON.parse(raw) as Checked) : null;
    if (parsed && parsed.v === DETECT_VERSION) {
      return { lyrics: new Map(Object.entries(parsed.lyrics ?? {})), online: new Set(parsed.online ?? []) };
    }
  } catch {
    /* fall through */
  }
  return { lyrics: new Map(), online: new Set() };
}

function bridgeGetter(): ((url: string) => Promise<any>) | undefined {
  const api = (window as any).electronAPI;
  return api?.httpGetJson ? (url: string) => api.httpGetJson(url) : undefined;
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export function useExplicitDetect(
  tracks: Track[],
  updateTrackDetails: ((id: string, updates: Partial<Track>) => unknown) | undefined,
  onlineEnabled: boolean
): void {
  const checked = React.useRef(readChecked());
  const tracksRef = React.useRef(tracks);
  tracksRef.current = tracks;
  const updateRef = React.useRef(updateTrackDetails);
  updateRef.current = updateTrackDetails;

  // Coalesce writes: a first scan over a big library checks thousands of ids.
  const saveTimer = React.useRef<number | null>(null);
  const save = React.useCallback(() => {
    if (saveTimer.current !== null) return;
    saveTimer.current = window.setTimeout(() => {
      saveTimer.current = null;
      const c = checked.current;
      const out: Checked = { v: DETECT_VERSION, lyrics: Object.fromEntries(c.lyrics), online: [...c.online] };
      try {
        localStorage.setItem(STORE_KEY, JSON.stringify(out));
      } catch {
        /* quota — worst case we re-check next launch */
      }
    }, 1500);
  }, []);

  const mark = React.useCallback((id: string) => {
    updateRef.current?.(id, { explicit: true });
  }, []);

  // ── Lyrics scan (offline) ──────────────────────────────────────────────────
  React.useEffect(() => {
    // updateTrackDetails is recreated every render; read it via the ref and keep
    // it out of the deps, or every progress tick would cancel the scan.
    if (!updateRef.current) return;
    const todo = tracks.filter((t) => {
      if (t.explicit !== undefined) return false;
      const len = lyricsText(t).length;
      return len > 0 && checked.current.lyrics.get(t.id) !== len;
    });
    if (todo.length === 0) return;

    let cancelled = false;
    let i = 0;
    const tick = () => {
      if (cancelled) return;
      for (const end = Math.min(i + LYRICS_BATCH, todo.length); i < end; i++) {
        const t = todo[i];
        const text = lyricsText(t);
        checked.current.lyrics.set(t.id, text.length);
        if (explicitFromLyrics(text)) mark(t.id);
      }
      save();
      if (i < todo.length) window.setTimeout(tick, 0);
    };
    const h = window.setTimeout(tick, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(h);
    };
  }, [tracks, mark, save]);

  // ── Deezer lookup (online, opt-in) ─────────────────────────────────────────
  const running = React.useRef(false);
  const enabledRef = React.useRef(onlineEnabled);
  enabledRef.current = onlineEnabled;

  React.useEffect(() => {
    if (!onlineEnabled || running.current || !updateRef.current) return;
    const get = bridgeGetter();
    if (!get) return;

    const pending = () =>
      tracksRef.current.filter(
        (t) => t.explicit === undefined && !checked.current.online.has(t.id) && isDetectable(t)
      );
    if (pending().length === 0) return;

    running.current = true;
    (async () => {
      try {
        // Re-read the queue each pass so imports made mid-run are picked up.
        for (let queue = pending(); queue.length > 0 && enabledRef.current; queue = pending()) {
          for (const t of queue) {
            if (!enabledRef.current) return;
            // Re-read the live track: it may have been hand-marked meanwhile.
            const live = tracksRef.current.find((x) => x.id === t.id);
            if (!live || live.explicit !== undefined) {
              checked.current.online.add(t.id);
              continue;
            }
            let json: any;
            try {
              json = await get(deezerTrackSearchUrl(primaryArtist(live.artist), live.name));
            } catch {
              // Offline / blocked: stop and try again next time, without
              // marking anything checked.
              return;
            }
            checked.current.online.add(t.id);
            save();
            if (parseDeezerExplicit(json, live)) mark(t.id);
            await sleep(ONLINE_GAP_MS);
          }
        }
      } finally {
        running.current = false;
      }
    })();
    // `tracks` re-triggers after an import so new tracks get looked up.
  }, [onlineEnabled, tracks, mark, save]);
}
