// Explicit DETECTION for tracks whose tags say nothing. Pure — no React, no
// network — so the hook (hooks/useExplicitDetect) and a tiny test share one rule.
//
// Two detectors, strongest first:
//   1. Deezer's catalogue flag (`explicit_lyrics`) — label-supplied, the same
//      advisory the stores show. Online, opt-in, matched strictly.
//   2. A lyrics scan — offline, runs on lyrics already embedded or fetched.
//
// Both only ever answer "explicit" or "don't know". Neither claims a song is
// CLEAN: a lyric scan that finds nothing may simply be missing words, and a
// Deezer "not explicit" may be a different edit of the song. Unmarked already
// counts as non-explicit in the filter, so "don't know" costs nothing.
import type { Track } from '../types';
import { normalizeArtist, splitArtists } from '../utils/artistCredits';
import { normalizeTitle } from '../services/recommend';

/** Bump to re-check every track (e.g. after the word list changes). */
export const DETECT_VERSION = 1;

// ─── Lyrics scan ─────────────────────────────────────────────────────────────

/**
 * Words that put a song in "explicit" on any store. Stems — inflections are
 * matched by the patterns below. Mild words (damn, hell, ass, crap) are left out
 * on purpose: they appear in plenty of songs stores sell as clean.
 */
const STRONG: RegExp[] = [
  /\b(?:mother|muh)?f+u+c*k+(?:a|ed|er|ers|in|ing|ings|s|y|boy|face|head|wit)?\b/i,
  /\bf+u+k+(?:in|ing|ed|s)?\b/i,
  /\bmotha?f(?:u|uh|ucka|ucker)\w*/i,
  /\bsh+i+t+(?:s|ty|ted|ting|hole|head|less)?\b/i,
  /\bbull?shit\b/i,
  /\bb+i+t+c+h+(?:es|ez|in|ing|y|ass)?\b/i,
  /\bc+u+n+t+s?\b/i,
  /\bp+u+s+s+y+\b/i,
  /\bdick(?:s|head)?\b/i,
  /\bcock(?:s|sucker)?\b/i,
  /\bwhores?\b/i,
  /\bslut(?:s|ty)?\b/i,
  /\bnigg(?:a|as|az|ah|er|ers)\b/i,
  /\bfaggots?\b/i,
  /\basshole(?:s)?\b/i,
  /\bblow ?job\b/i,
  /\bcum(?:ming|shot)?\b/i,
];

/**
 * Masked forms ("f**k", "sh*t", "b***h") are what radio edits print — the
 * song was censored, so they do NOT count. Stripped before scanning so the
 * stems above can't half-match them.
 */
const MASKED = /\b[a-z][*#@$!_.-]{1,}[a-z]*\b/gi;

/** Every lyric line of a track, plain or synced, as one blob (or ''). */
export function lyricsText(t: Pick<Track, 'lyrics' | 'syncedLyrics'>): string {
  const plain = typeof t.lyrics === 'string' ? t.lyrics : '';
  const synced = Array.isArray(t.syncedLyrics) ? t.syncedLyrics.map((l) => l?.text ?? '').join('\n') : '';
  return plain.length >= synced.length ? plain : synced;
}

/** Count strong-profanity hits in `text`. Exposed for the test. */
export function profanityHits(text: string): number {
  if (!text) return 0;
  const clean = text.replace(MASKED, ' ');
  let hits = 0;
  for (const re of STRONG) {
    const g = new RegExp(re.source, 'gi');
    hits += (clean.match(g) ?? []).length;
  }
  return hits;
}

/**
 * `true` when the lyrics carry strong profanity, else `undefined` (never
 * `false` — see the header). Two hits are required so one misheard word or a
 * stray "cock" (the bird) in a folk song can't flip the badge on its own; a
 * truly explicit song clears that bar many times over.
 */
export function explicitFromLyrics(text: string): boolean | undefined {
  return profanityHits(text) >= 2 ? true : undefined;
}

// ─── Deezer catalogue flag ───────────────────────────────────────────────────

export const DEEZER_HOST = 'api.deezer.com';

/** Strict field search: artist + title, a page wide so we can pick ourselves. */
export function deezerTrackSearchUrl(artist: string, title: string): string {
  const q = `artist:"${artist.replace(/"/g, '')}" track:"${title.replace(/"/g, '')}"`;
  return `https://${DEEZER_HOST}/search/track?q=${encodeURIComponent(q)}&limit=15`;
}

/** The first credited artist — "A feat. B" / "A, B" searches as "A". */
export function primaryArtist(raw: string): string {
  return splitArtists(raw || '')[0] || (raw || '').trim();
}

/** A track worth asking Deezer about: real artist and title. */
export function isDetectable(t: Track): boolean {
  const artist = primaryArtist(t.artist);
  const unknown = /^(unknown|various|unknown artist|various artists)$/i;
  return !!normalizeTitle(t.name) && !!normalizeArtist(artist) && !unknown.test(artist.trim());
}

/**
 * Deezer's verdict for `track`, or `undefined` when no result is clearly the
 * same song.
 *
 * Match = same normalized title AND the wanted artist among the result's
 * artist. Among matches, the one closest in duration wins (that tells an album
 * version from its radio edit). If no duration is known and the matches
 * disagree, we don't guess.
 */
export function parseDeezerExplicit(json: any, track: Track): boolean | undefined {
  const wantTitle = normalizeTitle(track.name);
  const wantArtist = normalizeArtist(primaryArtist(track.artist));
  if (!wantTitle || !wantArtist) return undefined;

  const matches = (json?.data ?? []).filter((r: any) => {
    const title = normalizeTitle(r?.title_short || r?.title || '');
    const artist = normalizeArtist(r?.artist?.name || '');
    return title === wantTitle && artist === wantArtist && typeof r?.explicit_lyrics === 'boolean';
  });
  if (matches.length === 0) return undefined;

  let verdict: boolean;
  const dur = track.duration;
  if (dur && dur > 0) {
    const best = [...matches].sort(
      (a: any, b: any) => Math.abs((a.duration ?? 0) - dur) - Math.abs((b.duration ?? 0) - dur)
    )[0];
    if (Math.abs((best.duration ?? 0) - dur) > 8) {
      // Nothing near our length: only trust a unanimous answer.
      const all = new Set(matches.map((m: any) => m.explicit_lyrics));
      if (all.size !== 1) return undefined;
      verdict = matches[0].explicit_lyrics;
    } else {
      verdict = best.explicit_lyrics;
    }
  } else {
    const all = new Set(matches.map((m: any) => m.explicit_lyrics));
    if (all.size !== 1) return undefined;
    verdict = matches[0].explicit_lyrics;
  }
  return verdict ? true : undefined;
}
