// "Fill missing tags automatically" (Settings → Online). In the background,
// one song at a time, looks up songs with gaps (no cover, genre, year, album
// artist, track number) and fills ONLY the empty fields, in BRUTAL's library.
// It never overwrites anything, never writes the music files (that's what the
// editor's SAVE is for), and skips a song it isn't sure about.
//
// Each song is asked once: `tagsCheckedAt` is set whether or not a match was
// found. Pace: iTunes allows ~20 requests a minute (the backend spaces them
// 3.1 s apart), so a large library fills over a while, playing song first.
import React from 'react';
import type { Track } from '../types';
import { makeFlagHook } from '../hooks/useLocalFlag';
import { findSong, isPlaceholderTitle, AUTO_FILL_MIN_SCORE, type JsonGetter, type TagMatch } from './tagLookup';

/** Default OFF: it sends titles and artists to Apple and Deezer. */
export const useAutoTags = makeFlagHook('brutal-autoTags');

const api = () => (window as any).electronAPI;

const getJson: JsonGetter = async (url) => {
  const a = api();
  if (a?.httpGetJson) return a.httpGetJson(url);
  const r = await fetch(url);
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r.json();
};

/** Worth a lookup: never asked, a real title and artist, and something missing. */
export function needsTags(t: Track): boolean {
  if (t.tagsCheckedAt) return false;
  if (isPlaceholderTitle(t.name) || !t.artist || t.artist === 'Unknown Artist') return false;
  return !t.coverUrl || noGenre(t) || !t.year || !t.albumArtist || !t.trackNo;
}

/** The empty fields a match can fill (nothing that already has a value). */
export function fillFrom(t: Track, m: TagMatch): Partial<Track> {
  const out: Partial<Track> = {};
  const sameAlbum = !t.album || t.album === 'Unknown Album' || !m.album || norm(t.album) === norm(m.album);
  if ((!t.album || t.album === 'Unknown Album') && m.album) out.album = m.album;
  if (noGenre(t) && m.genre) out.genre = m.genre;
  if (!t.year && m.year) out.year = m.year;
  if (t.explicit === undefined && m.explicit !== undefined) out.explicit = m.explicit;
  // Album-specific numbers only when it's the same release.
  if (sameAlbum) {
    if (!t.albumArtist && m.albumArtist) out.albumArtist = m.albumArtist;
    if (!t.trackNo && m.trackNo) out.trackNo = m.trackNo;
    if (!t.trackTotal && m.trackTotal) out.trackTotal = m.trackTotal;
    if (!t.discNo && m.discNo) out.discNo = m.discNo;
  }
  return out;
}

const noGenre = (t: Track) => !t.genre || t.genre === 'Unknown Genre';
const norm = (s: string) => s.toLowerCase().replace(/\s*[([][^)\]]*[)\]]/g, '').replace(/[^a-z0-9]+/g, ' ').trim();

export function useTagAutoFill(
  playlist: Track[],
  currentTrack: Track | null | undefined,
  updateTrackDetails: (id: string, updates: Partial<Track>) => Promise<void>,
  setTrackCover: (ids: string[], blob: Blob | null) => Promise<void>,
  enabled: boolean
) {
  const latest = React.useRef({ playlist, currentTrack, updateTrackDetails, setTrackCover });
  latest.current = { playlist, currentTrack, updateTrackDetails, setTrackCover };
  const tried = React.useRef(new Set<string>());

  React.useEffect(() => {
    if (!enabled) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const next = (): Track | undefined => {
      const { playlist: list, currentTrack: cur } = latest.current;
      if (cur && !tried.current.has(cur.id) && needsTags(cur)) return cur;
      return list.find((t) => !tried.current.has(t.id) && needsTags(t));
    };

    const step = async () => {
      if (stopped) return;
      const t = next();
      if (!t) {
        timer = setTimeout(step, 60_000); // new imports get picked up later
        return;
      }
      tried.current.add(t.id);
      let wait = 1500;
      try {
        const found = await findSong({ title: t.name, artist: t.artist, album: t.album, duration: t.duration }, getJson);
        const best = found[0];
        const { updateTrackDetails: update, setTrackCover: cover } = latest.current;
        const fill = best && best.score >= AUTO_FILL_MIN_SCORE ? fillFrom(t, best) : {};
        if (stopped) return;
        await update(t.id, { ...fill, tagsCheckedAt: Date.now() });
        if (best && best.score >= AUTO_FILL_MIN_SCORE && !t.coverUrl && best.coverUrl && api()?.fetchCover) {
          const bytes = await api().fetchCover(best.coverUrl);
          if (!stopped) await cover([t.id], new Blob([bytes], { type: 'image/jpeg' }));
        }
      } catch {
        wait = 30_000; // offline or refused: back off, try the next song later
      }
      timer = setTimeout(step, wait);
    };

    timer = setTimeout(step, 8000); // let startup settle first
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
  }, [enabled]);
}
