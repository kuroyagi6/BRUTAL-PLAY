// Background lyrics fetching, so the stage lyric display and explicit detection
// get lyrics without the LYRICS window being open.
//
// Mounted once in App. Gated by the SAME switches as the window's auto-fetch
// (ONLINE_LYRICS + AUTO), so nothing new leaves the machine that the user had
// not already allowed. Order of work, re-decided before every request:
//   1. the playing track, 2. the next tracks in the queue, 3. the rest of the
//   library, slowly (one lookup every BACKFILL_GAP_MS).
//
// A miss is remembered for MISS_RETRY_MS so a song LRCLIB lacks isn't asked
// about every launch. Hits need no memory: the lyrics land on the track.
import React from 'react';
import type { Track } from '../types';
import { resolveLyrics, queryFromTrack, isQueryable, type LyricsHit } from '../services/lyricsFetch';
import { parseTimestampedLyrics } from '../utils/lrc';

const TRIED_KEY = 'brutal-lyrics-tried';
const MISS_RETRY_MS = 14 * 24 * 3600 * 1000;
const BACKFILL_GAP_MS = 1500;
const OFFLINE_BACKOFF_MS = 5 * 60 * 1000;
/** How far ahead in the queue gets priority over the library backfill. */
const LOOKAHEAD = 2;

// ─── Shared claim registry ──────────────────────────────────────────────────
// The LYRICS window's own auto-fetch and this job must not both ask LRCLIB for
// the same song. Both call claimLyricsFetch() first; only the first wins.

let tried: Record<string, number> | null = null;
const inFlight = new Set<string>();

function triedMap(): Record<string, number> {
  if (tried) return tried;
  try {
    tried = JSON.parse(localStorage.getItem(TRIED_KEY) || '{}') || {};
  } catch {
    tried = {};
  }
  return tried!;
}

let saveTimer: number | null = null;
function saveTried() {
  if (saveTimer !== null) return;
  saveTimer = window.setTimeout(() => {
    saveTimer = null;
    try {
      localStorage.setItem(TRIED_KEY, JSON.stringify(triedMap()));
    } catch {
      /* quota */
    }
  }, 2000);
}

function recentlyTried(id: string): boolean {
  const at = triedMap()[id];
  return !!at && Date.now() - at < MISS_RETRY_MS;
}

/** Reserve an automatic lookup for `id`. False = someone has it / tried lately. */
export function claimLyricsFetch(id: string): boolean {
  if (inFlight.has(id) || recentlyTried(id)) return false;
  inFlight.add(id);
  return true;
}

/** Release a claim. `miss` records it so it isn't retried for a while. */
export function releaseLyricsFetch(id: string, miss: boolean) {
  inFlight.delete(id);
  if (miss) {
    triedMap()[id] = Date.now();
    saveTried();
  }
}

/** The track updates a hit turns into (synced wins; same rule as the window). */
export function lyricsUpdates(hit: LyricsHit): Partial<Track> | null {
  if (hit.synced) {
    const synced = parseTimestampedLyrics(hit.synced);
    if (synced.length) return { syncedLyrics: synced, lyrics: undefined };
  }
  if (hit.plain) return { lyrics: hit.plain, syncedLyrics: undefined };
  return null;
}

// ─── The job ────────────────────────────────────────────────────────────────

const hasLyrics = (t: Track) => !!(t.lyrics || t.syncedLyrics?.length);
const wants = (t: Track | undefined): t is Track =>
  !!t && !hasLyrics(t) && isQueryable(queryFromTrack(t)) && !recentlyTried(t.id) && !inFlight.has(t.id);

function bridgeGetter(): ((url: string) => Promise<any>) | undefined {
  const api = (window as any).electronAPI;
  return api?.httpGetJson ? (url: string) => api.httpGetJson(url) : undefined;
}

export function useLyricsBackground(
  tracks: Track[],
  currentTrack: Track | null,
  queue: string[],
  updateTrackDetails: ((id: string, updates: Partial<Track>) => unknown) | undefined,
  enabled: boolean
): void {
  const live = React.useRef({ tracks, currentTrack, queue, updateTrackDetails, enabled });
  live.current = { tracks, currentTrack, queue, updateTrackDetails, enabled };

  // Wakes the loop early (track change) instead of waiting out a backfill gap.
  const wake = React.useRef<(() => void) | null>(null);
  const running = React.useRef(false);

  /** The next track worth a lookup, priority first. */
  const pick = React.useCallback((): { track: Track; urgent: boolean } | null => {
    const { tracks, currentTrack, queue } = live.current;
    const byId = new Map<string, Track>(tracks.map((t: Track) => [t.id, t] as [string, Track]));
    const cur = currentTrack ? byId.get(currentTrack.id) ?? currentTrack : null;
    if (wants(cur ?? undefined)) return { track: cur!, urgent: true };
    const at = cur ? queue.indexOf(cur.id) : -1;
    if (at >= 0) {
      for (const id of queue.slice(at + 1, at + 1 + LOOKAHEAD)) {
        const t = byId.get(id);
        if (wants(t)) return { track: t, urgent: true };
      }
    }
    const rest = tracks.find(wants);
    return rest ? { track: rest, urgent: false } : null;
  }, []);

  // A new song cuts a backfill nap short so it gets its lyrics right away.
  // (Not on `tracks` changes: every hit changes `tracks`, which would skip the gap.)
  React.useEffect(() => {
    wake.current?.();
  }, [currentTrack?.id]);

  React.useEffect(() => {
    if (!enabled || running.current) return;
    const get = bridgeGetter();
    if (!get) return;
    running.current = true;

    const nap = (ms: number) =>
      new Promise<void>((r) => {
        const h = window.setTimeout(() => {
          wake.current = null;
          r();
        }, ms);
        wake.current = () => {
          window.clearTimeout(h);
          wake.current = null;
          r();
        };
      });

    (async () => {
      try {
        while (live.current.enabled) {
          const next = pick();
          if (!next) return;
          const { track } = next;
          if (!claimLyricsFetch(track.id)) continue;
          let miss = false;
          try {
            const hit = await resolveLyrics(queryFromTrack(track), get);
            const updates = hit ? lyricsUpdates(hit) : null;
            if (updates) live.current.updateTrackDetails?.(track.id, updates);
            else miss = true;
          } catch {
            // Offline: give the claim back unmarked and wait a while.
            releaseLyricsFetch(track.id, false);
            await nap(OFFLINE_BACKOFF_MS);
            continue;
          }
          releaseLyricsFetch(track.id, miss);
          // Playing/queued songs go straight through; the library trickles.
          const following = pick();
          if (following && !following.urgent) await nap(BACKFILL_GAP_MS);
        }
      } finally {
        running.current = false;
      }
    })();
  }, [enabled, currentTrack?.id, tracks, pick]);
}
