import type { Track } from '../types';

// Instant auto-mix: turn the whole library into a coherent playlist in one click,
// with nothing but the metadata already on each Track (genre / artist / album —
// there is no BPM or mood analysis in this app). Pure and self-contained: it takes
// a track list and returns a name + ordered ids, touching no React state, no DB,
// and no audio engine. The caller persists the result through the ordinary
// createPlaylist path, so an auto-mix is indistinguishable from a hand-made one.

export interface AutoMix {
  /** Display name for the new playlist, e.g. "AUTO_MIX // ROCK". */
  name: string;
  /** Ordered track ids to seed the playlist with. */
  trackIds: string[];
}

/** How many tracks a generated mix aims for when the library is larger than this. */
export const DEFAULT_MIX_SIZE = 30;

const norm = (s: string | undefined): string => (s ?? '').trim().toLowerCase();

// Genres we can't group on — the import fallbacks. Treated as "no genre" so a mix
// never coheres around the word "Unknown".
const isRealGenre = (g: string): boolean => g !== '' && g !== 'unknown genre';
const isRealArtist = (a: string): boolean => a !== '' && a !== 'unknown artist';

/** Fisher–Yates with an injectable RNG, so ordering is testable and unbiased. */
function shuffle<T>(items: T[], rnd: () => number): T[] {
  const out = items.slice();
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(rnd() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

/** The most common real genre in the list, or '' when none is usable. */
function dominantGenre(tracks: Track[]): string {
  const counts = new Map<string, { label: string; n: number }>();
  for (const t of tracks) {
    const g = norm(t.genre);
    if (!isRealGenre(g)) continue;
    const entry = counts.get(g) ?? { label: (t.genre as string).trim(), n: 0 };
    entry.n += 1;
    counts.set(g, entry);
  }
  let best = '';
  let bestN = 0;
  for (const { label, n } of counts.values()) {
    if (n > bestN) {
      bestN = n;
      best = label;
    }
  }
  return best;
}

const label = (s: string): string => s.toUpperCase();

/**
 * Build a coherent-but-fresh playlist from `tracks`.
 *
 * Strategy: pick a random seed track, then score every track by how close it is
 * to the seed — same genre (+3), same artist (+2), same album (+1) — plus a small
 * random jitter so the same seed yields a slightly different mix each time and the
 * result never degenerates into "every track by one artist". The top `size` tracks
 * are taken and shuffled, so the playlist opens somewhere in the cluster rather
 * than always on the seed. Named after the seed's genre (or artist as a fallback).
 *
 * Returns null only for an empty library. A tiny library is simply shuffled whole.
 *
 * `rnd` defaults to Math.random; pass a seeded generator in tests.
 */
export function buildAutoMix(
  tracks: Track[],
  opts: { size?: number; rnd?: () => number } = {}
): AutoMix | null {
  const size = opts.size ?? DEFAULT_MIX_SIZE;
  const rnd = opts.rnd ?? Math.random;

  if (tracks.length === 0) return null;

  // Small library: there's nothing to "select", so just shuffle everything and
  // name it after whatever genre dominates (or a generic MIX).
  if (tracks.length <= size) {
    const g = dominantGenre(tracks);
    return {
      name: g ? `AUTO_MIX // ${label(g)}` : 'AUTO_MIX',
      trackIds: shuffle(tracks, rnd).map((t) => t.id),
    };
  }

  const seed = tracks[Math.floor(rnd() * tracks.length)];
  const seedGenre = norm(seed.genre);
  const seedArtist = norm(seed.artist);
  const seedAlbum = norm(seed.album);
  const genreUsable = isRealGenre(seedGenre);

  const scored = tracks.map((t) => {
    let score = rnd() * 1.5; // jitter: keeps mixes varied and avoids ties
    if (genreUsable && norm(t.genre) === seedGenre) score += 3;
    if (isRealArtist(seedArtist) && norm(t.artist) === seedArtist) score += 2;
    if (seedAlbum !== '' && norm(t.album) === seedAlbum) score += 1;
    return { t, score };
  });
  scored.sort((a, b) => b.score - a.score);
  const picked = scored.slice(0, size).map((s) => s.t);

  // Name after the thing the mix actually cohered around.
  const named = genreUsable ? seed.genre! : isRealArtist(seedArtist) ? seed.artist : '';
  return {
    name: named ? `AUTO_MIX // ${label(named.trim())}` : 'AUTO_MIX',
    trackIds: shuffle(picked, rnd).map((t) => t.id),
  };
}
