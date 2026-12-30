// Auto-fetch for the tag editor and the "fill missing tags" option: find a
// song (or a whole album) on iTunes and Deezer and turn the answer into tag
// fields. URL builders, parsers and the match scoring are pure, so they're
// tested without a network; `getJson` is injected.
//
// Why these two: no key, already on the backend's allowlist, full-size cover
// art, and between them year, track/disc numbers, genre and the explicit flag.
// iTunes is the main source: Deezer's search answers with an empty list in
// countries where it doesn't operate (checked 2026-12-25: "total":289, data
// []), so it only ever adds to what iTunes found. iTunes is spaced 3.1 s apart
// by the backend (Apple's limit), which paces the background filler.

export type JsonGetter = (url: string) => Promise<any>;

export interface TagFields {
  title?: string;
  artist?: string;
  album?: string;
  albumArtist?: string;
  year?: number;
  trackNo?: number;
  trackTotal?: number;
  discNo?: number;
  genre?: string;
  explicit?: boolean;
  /** Full-size cover image URL (downloaded only if the user takes it). */
  coverUrl?: string;
}

export interface TagMatch extends TagFields {
  source: 'itunes' | 'deezer';
  /** Seconds, for telling versions apart. */
  duration?: number;
  /** 0..1: how well it fits what we searched for. */
  score: number;
  /** For album matches: the release's id on its source. */
  albumId?: string;
}

export interface TagQuery {
  title?: string;
  artist?: string;
  album?: string;
  duration?: number;
}

// ── Text matching ───────────────────────────────────────────────────────────

/** Lowercase, drop accents, brackets (feat., remaster, explicit), punctuation. */
export function norm(s: string | undefined): string {
  return (s ?? '')
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/\s*[([][^)\]]*[)\]]/g, ' ')
    .replace(/\b(feat|ft|featuring)\.?\s.*$/, ' ')
    .replace(/&/g, ' and ')
    .replace(/[^a-z0-9\u0400-\u04ff\u3040-\u30ff\u4e00-\u9fff]+/g, ' ')
    .trim();
}

/** Token overlap (Dice) of two strings after norm(): 1 = same words. */
export function similarity(a: string | undefined, b: string | undefined): number {
  const x = norm(a);
  const y = norm(b);
  if (!x || !y) return 0;
  if (x === y) return 1;
  const ta = x.split(' ');
  const tb = new Set(y.split(' '));
  const common = ta.filter((t) => tb.has(t)).length;
  return (2 * common) / (ta.length + tb.size);
}

/** A file name like "03 - Track 03.flac" or "Track 01" carries no real title. */
export function isPlaceholderTitle(title: string | undefined): boolean {
  const t = (title ?? '').trim();
  return !t || /^(track|audio|untitled|unknown)?[\s_-]*\d{0,3}(\.\w{2,4})?$/i.test(t) || /\.(flac|mp3|m4a|wav|ogg|opus)$/i.test(t);
}

export function scoreMatch(q: TagQuery, m: TagFields & { duration?: number }): number {
  const hasTitle = !isPlaceholderTitle(q.title);
  const parts: [number, number][] = [];
  if (hasTitle) parts.push([similarity(q.title, m.title), 0.5]);
  if (q.artist) parts.push([Math.max(similarity(q.artist, m.artist), similarity(q.artist, m.albumArtist)), 0.3]);
  if (q.album) parts.push([similarity(q.album, m.album), hasTitle ? 0.1 : 0.4]);
  if (!parts.length) return 0;
  const weight = parts.reduce((a, [, w]) => a + w, 0);
  let s = parts.reduce((a, [v, w]) => a + v * w, 0) / weight;
  if (q.duration && m.duration) {
    const d = Math.abs(q.duration - m.duration);
    s *= d <= 3 ? 1 : d <= 10 ? 0.85 : 0.6;
  }
  return Math.round(s * 100) / 100;
}

// ── iTunes ──────────────────────────────────────────────────────────────────

const ITUNES = 'https://itunes.apple.com';

export function itunesSongUrl(q: TagQuery): string {
  const term = [q.artist, isPlaceholderTitle(q.title) ? q.album : q.title].filter(Boolean).join(' ');
  return `${ITUNES}/search?${new URLSearchParams({ term, entity: 'song', limit: '10', media: 'music' })}`;
}

export function itunesAlbumSearchUrl(album: string, artist?: string): string {
  const term = [artist, album].filter(Boolean).join(' ');
  return `${ITUNES}/search?${new URLSearchParams({ term, entity: 'album', limit: '6', media: 'music' })}`;
}

export function itunesAlbumTracksUrl(collectionId: string): string {
  return `${ITUNES}/lookup?${new URLSearchParams({ id: collectionId, entity: 'song' })}`;
}

/** Apple's artwork URLs end in "100x100bb.jpg"; ask for a 1000 px one. */
export function bigArtwork(url: string | undefined): string | undefined {
  return url ? url.replace(/\/\d+x\d+(bb)?\.(jpg|png)$/, '/1000x1000bb.$2') : undefined;
}

function itunesFields(r: any): TagFields & { duration?: number } {
  const year = Number(String(r.releaseDate ?? '').slice(0, 4));
  return {
    title: r.trackName ?? undefined,
    artist: r.artistName ?? undefined,
    album: r.collectionName ?? undefined,
    albumArtist: r.collectionArtistName ?? r.artistName ?? undefined,
    year: year > 1800 ? year : undefined,
    trackNo: r.trackNumber || undefined,
    trackTotal: r.trackCount || undefined,
    discNo: r.discNumber || undefined,
    genre: r.primaryGenreName ?? undefined,
    explicit: r.trackExplicitness === 'explicit' ? true : r.trackExplicitness === 'cleaned' || r.trackExplicitness === 'notExplicit' ? false : undefined,
    coverUrl: bigArtwork(r.artworkUrl100),
    duration: r.trackTimeMillis ? Math.round(r.trackTimeMillis / 1000) : undefined,
  };
}

export function parseItunesSongs(json: any, q: TagQuery): TagMatch[] {
  const rows = Array.isArray(json?.results) ? json.results : [];
  return rows
    .filter((r: any) => r?.wrapperType === 'track' && r?.kind === 'song')
    .map((r: any) => {
      const f = itunesFields(r);
      return { ...f, source: 'itunes' as const, score: scoreMatch(q, f), albumId: r.collectionId ? String(r.collectionId) : undefined };
    });
}

export function parseItunesAlbums(json: any, album: string, artist?: string): TagMatch[] {
  const rows = Array.isArray(json?.results) ? json.results : [];
  return rows
    .filter((r: any) => r?.wrapperType === 'collection')
    .map((r: any) => {
      const year = Number(String(r.releaseDate ?? '').slice(0, 4));
      const f: TagFields = {
        album: r.collectionName,
        artist: r.artistName,
        albumArtist: r.artistName,
        year: year > 1800 ? year : undefined,
        trackTotal: r.trackCount || undefined,
        genre: r.primaryGenreName ?? undefined,
        explicit: r.collectionExplicitness === 'explicit' ? true : undefined,
        coverUrl: bigArtwork(r.artworkUrl100),
      };
      return { ...f, source: 'itunes' as const, albumId: String(r.collectionId), score: scoreMatch({ album, artist, title: '' }, f) };
    });
}

/** The songs of an album lookup, in disc/track order. */
export function parseItunesAlbumTracks(json: any): TagMatch[] {
  const rows = Array.isArray(json?.results) ? json.results : [];
  return rows
    .filter((r: any) => r?.wrapperType === 'track')
    .map((r: any) => ({ ...itunesFields(r), source: 'itunes' as const, score: 1 }))
    .sort((a: TagMatch, b: TagMatch) => (a.discNo ?? 1) - (b.discNo ?? 1) || (a.trackNo ?? 0) - (b.trackNo ?? 0));
}

// ── Deezer ──────────────────────────────────────────────────────────────────

const DEEZER = 'https://api.deezer.com';
const quote = (s: string) => `"${s.replace(/"/g, '')}"`;

export function deezerSongUrl(q: TagQuery): string {
  const parts: string[] = [];
  if (q.artist) parts.push(`artist:${quote(q.artist)}`);
  if (!isPlaceholderTitle(q.title)) parts.push(`track:${quote(q.title!)}`);
  else if (q.album) parts.push(`album:${quote(q.album)}`);
  return `${DEEZER}/search?${new URLSearchParams({ q: parts.join(' '), limit: '10' })}`;
}

export function deezerAlbumSearchUrl(album: string, artist?: string): string {
  const q = [artist ? `artist:${quote(artist)}` : '', `album:${quote(album)}`].filter(Boolean).join(' ');
  return `${DEEZER}/search/album?${new URLSearchParams({ q, limit: '6' })}`;
}

export const deezerAlbumUrl = (id: string) => `${DEEZER}/album/${encodeURIComponent(id)}`;
export const deezerTrackUrl = (id: string) => `${DEEZER}/track/${encodeURIComponent(id)}`;

export function parseDeezerSongs(json: any, q: TagQuery): (TagMatch & { trackId: string })[] {
  const rows = Array.isArray(json?.data) ? json.data : [];
  return rows
    .filter((r: any) => r?.type === 'track' || r?.title)
    .map((r: any) => {
      const f: TagFields & { duration?: number } = {
        title: r.title,
        artist: r.artist?.name,
        album: r.album?.title,
        explicit: typeof r.explicit_lyrics === 'boolean' ? r.explicit_lyrics : undefined,
        coverUrl: r.album?.cover_xl ?? r.album?.cover_big ?? undefined,
        duration: r.duration || undefined,
      };
      return { ...f, source: 'deezer' as const, score: scoreMatch(q, f), trackId: String(r.id), albumId: r.album?.id ? String(r.album.id) : undefined };
    });
}

/** /track/{id}: adds year, track and disc numbers, album artist. */
export function parseDeezerTrack(json: any): TagFields {
  const year = Number(String(json?.release_date ?? json?.album?.release_date ?? '').slice(0, 4));
  return {
    year: year > 1800 ? year : undefined,
    trackNo: json?.track_position || undefined,
    discNo: json?.disk_number || undefined,
    albumArtist: json?.album?.artist?.name ?? json?.artist?.name ?? undefined,
  };
}

/** /album/{id}: genre, year, track count, cover, and the tracklist. */
export function parseDeezerAlbum(json: any): { fields: TagFields; tracks: TagMatch[] } {
  const year = Number(String(json?.release_date ?? '').slice(0, 4));
  const fields: TagFields = {
    album: json?.title,
    albumArtist: json?.artist?.name,
    artist: json?.artist?.name,
    year: year > 1800 ? year : undefined,
    trackTotal: json?.nb_tracks || undefined,
    genre: json?.genres?.data?.[0]?.name ?? undefined,
    explicit: typeof json?.explicit_lyrics === 'boolean' ? json.explicit_lyrics : undefined,
    coverUrl: json?.cover_xl ?? json?.cover_big ?? undefined,
  };
  const rows = Array.isArray(json?.tracks?.data) ? json.tracks.data : [];
  const tracks = rows.map((r: any, i: number) => ({
    ...fields,
    title: r.title,
    artist: r.artist?.name ?? fields.artist,
    trackNo: i + 1,
    explicit: typeof r.explicit_lyrics === 'boolean' ? r.explicit_lyrics : fields.explicit,
    duration: r.duration || undefined,
    source: 'deezer' as const,
    score: 1,
  }));
  return { fields, tracks };
}

export function parseDeezerAlbums(json: any, album: string, artist?: string): TagMatch[] {
  const rows = Array.isArray(json?.data) ? json.data : [];
  return rows.map((r: any) => {
    const f: TagFields = {
      album: r.title,
      artist: r.artist?.name,
      albumArtist: r.artist?.name,
      trackTotal: r.nb_tracks || undefined,
      explicit: typeof r.explicit_lyrics === 'boolean' ? r.explicit_lyrics : undefined,
      coverUrl: r.cover_xl ?? r.cover_big ?? undefined,
    };
    return { ...f, source: 'deezer' as const, albumId: String(r.id), score: scoreMatch({ album, artist, title: '' }, f) };
  });
}

// ── Album → files ───────────────────────────────────────────────────────────

export interface FileForMatch {
  id: string;
  title?: string;
  duration?: number;
  trackNo?: number;
}

/**
 * Pair the files being edited with an album's tracklist. Order of evidence:
 * a real title that matches, then a track number (from tags or the file name),
 * then the closest length. Each album track is used once.
 */
export function matchAlbumTracks(files: FileForMatch[], tracks: TagMatch[]): Map<string, TagMatch> {
  const out = new Map<string, TagMatch>();
  const free = new Set(tracks.map((_, i) => i));
  const take = (fileId: string, i: number) => {
    out.set(fileId, tracks[i]);
    free.delete(i);
  };
  const numberFromName = (t?: string) => {
    const m = /(?:^|\D)(\d{1,3})(?:\D|$)/.exec(t ?? '');
    return m ? Number(m[1]) : undefined;
  };
  // 1. Titles.
  for (const f of files) {
    if (isPlaceholderTitle(f.title)) continue;
    let best = -1;
    let bestScore = 0.7;
    for (const i of free) {
      const s = similarity(f.title, tracks[i].title);
      if (s > bestScore) [best, bestScore] = [i, s];
    }
    if (best >= 0) take(f.id, best);
  }
  // 2. Track numbers.
  for (const f of files) {
    if (out.has(f.id)) continue;
    const n = f.trackNo ?? numberFromName(f.title);
    if (!n) continue;
    const i = [...free].find((j) => (tracks[j].trackNo ?? j + 1) === n);
    if (i !== undefined && (!f.duration || !tracks[i].duration || Math.abs(f.duration - tracks[i].duration!) <= 10)) take(f.id, i);
  }
  // 3. Lengths.
  for (const f of files) {
    if (out.has(f.id) || !f.duration) continue;
    let best = -1;
    let bestD = 4;
    for (const i of free) {
      const d = Math.abs((tracks[i].duration ?? 1e9) - f.duration);
      if (d < bestD) [best, bestD] = [i, d];
    }
    if (best >= 0) take(f.id, best);
  }
  return out;
}

// ── High-level ──────────────────────────────────────────────────────────────

const byScore = (a: TagMatch, b: TagMatch) => b.score - a.score;

/** Song candidates from iTunes and Deezer (with its track details). */
export async function findSong(q: TagQuery, get: JsonGetter): Promise<TagMatch[]> {
  const deezer = get(deezerSongUrl(q))
    .then((j) => parseDeezerSongs(j, q).sort(byScore).slice(0, 3))
    .then((rows) =>
      Promise.all(
        rows.map(async (r) => {
          const extra = await get(deezerTrackUrl(r.trackId)).then(parseDeezerTrack).catch(() => ({}));
          const { trackId: _t, ...rest } = r;
          return { ...rest, ...extra } as TagMatch;
        })
      )
    )
    .catch(() => [] as TagMatch[]);
  const itunes = get(itunesSongUrl(q)).then((j) => parseItunesSongs(j, q).sort(byScore).slice(0, 4)).catch(() => [] as TagMatch[]);
  const all = [...(await itunes), ...(await deezer)].sort(byScore);
  // Deezer often lacks genre; borrow it from an iTunes hit for the same song.
  for (const m of all) {
    if (m.genre) continue;
    const twin = all.find((o) => o !== m && o.genre && similarity(o.title, m.title) > 0.8 && similarity(o.artist, m.artist) > 0.6);
    if (twin) m.genre = twin.genre;
  }
  return all;
}

/** Album candidates from both sources. */
export async function findAlbum(album: string, artist: string | undefined, get: JsonGetter): Promise<TagMatch[]> {
  const [it, dz] = await Promise.all([
    get(itunesAlbumSearchUrl(album, artist)).then((j) => parseItunesAlbums(j, album, artist)).catch(() => []),
    get(deezerAlbumSearchUrl(album, artist)).then((j) => parseDeezerAlbums(j, album, artist)).catch(() => []),
  ]);
  return [...it, ...dz].sort(byScore).slice(0, 6);
}

/** An album's full tracklist (and, for Deezer, its genre/year). */
export async function albumTracks(m: TagMatch, get: JsonGetter): Promise<TagMatch[]> {
  if (!m.albumId) return [];
  if (m.source === 'itunes') return parseItunesAlbumTracks(await get(itunesAlbumTracksUrl(m.albumId)));
  return parseDeezerAlbum(await get(deezerAlbumUrl(m.albumId))).tracks;
}

/** How sure the background filler must be before it touches a track. */
export const AUTO_FILL_MIN_SCORE = 0.85;
