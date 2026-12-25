// YouTube lookups for the add window and Spotlight: names for pasted links
// (oEmbed, no key) and search / playlist browsing (Data API v3, the user's own
// key). URL builders and response parsers are pure so they're tested without a
// network; `ytGet` is the one transport.
//
// Quota: the Data API gives a free key 10,000 units a day. A search costs 100,
// everything else here costs 1, so about 100 searches a day. That is why search
// only ever runs on an explicit Enter/Tab, never per keystroke.
import type { YouTubeItem } from '../types';
import { youTubeWatchUrl } from '../utils/youtube';

export const YT_API_KEY = 'brutal-youtubeApiKey';
const KEY_EVENT = `${YT_API_KEY}-changed`;

export interface YtResult {
  kind: YouTubeItem['kind'];
  ytId: string;
  title: string;
  channel: string;
  thumb: string;
  /** Seconds (videos), once the details call answers. */
  duration?: number;
  views?: number;
  /** Videos in a playlist. */
  count?: number;
}

const API = 'https://www.googleapis.com/youtube/v3';

// ── Key storage (same pattern as the Genius token) ──────────────────────────

export function readYtKey(): string {
  try {
    return localStorage.getItem(YT_API_KEY) || '';
  } catch {
    return '';
  }
}

export function writeYtKey(v: string) {
  const clean = (v || '').trim();
  try {
    if (clean) localStorage.setItem(YT_API_KEY, clean);
    else localStorage.removeItem(YT_API_KEY);
  } catch {
    /* storage full / blocked */
  }
  window.dispatchEvent(new Event(KEY_EVENT));
}

export function onYtKeyChange(fn: () => void): () => void {
  window.addEventListener(KEY_EVENT, fn);
  window.addEventListener('storage', fn);
  return () => {
    window.removeEventListener(KEY_EVENT, fn);
    window.removeEventListener('storage', fn);
  };
}

// ── URLs ────────────────────────────────────────────────────────────────────

export function oembedUrl(item: Pick<YouTubeItem, 'kind' | 'ytId'>): string {
  return `https://www.youtube.com/oembed?format=json&url=${encodeURIComponent(youTubeWatchUrl(item))}`;
}

export function searchUrl(q: string, key: string, max = 12): string {
  const p = new URLSearchParams({
    part: 'snippet',
    type: 'video,playlist',
    maxResults: String(max),
    q,
    key,
  });
  return `${API}/search?${p}`;
}

export function videoDetailsUrl(ids: string[], key: string): string {
  const p = new URLSearchParams({ part: 'contentDetails,statistics', id: ids.join(','), key });
  return `${API}/videos?${p}`;
}

export function playlistDetailsUrl(ids: string[], key: string): string {
  const p = new URLSearchParams({ part: 'contentDetails', id: ids.join(','), key });
  return `${API}/playlists?${p}`;
}

export function playlistItemsUrl(listId: string, key: string, pageToken?: string): string {
  const p = new URLSearchParams({ part: 'snippet', maxResults: '50', playlistId: listId, key });
  if (pageToken) p.set('pageToken', pageToken);
  return `${API}/playlistItems?${p}`;
}

// ── Parsers ─────────────────────────────────────────────────────────────────

export function parseOembed(json: any): { title: string; channel: string } | null {
  if (!json || typeof json.title !== 'string' || !json.title.trim()) return null;
  return { title: json.title.trim(), channel: typeof json.author_name === 'string' ? json.author_name : '' };
}

const decode = (s: string) =>
  s
    .replace(/&amp;/g, '&')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>');

function thumbOf(sn: any, fallbackVideoId?: string): string {
  const t = sn?.thumbnails;
  const url = t?.medium?.url || t?.high?.url || t?.default?.url;
  if (url) return url;
  return fallbackVideoId ? `https://img.youtube.com/vi/${fallbackVideoId}/mqdefault.jpg` : '';
}

export function parseSearch(json: any): YtResult[] {
  const out: YtResult[] = [];
  for (const it of Array.isArray(json?.items) ? json.items : []) {
    const id = it?.id;
    const sn = it?.snippet;
    if (!sn) continue;
    if (id?.kind === 'youtube#video' && typeof id.videoId === 'string') {
      out.push({ kind: 'video', ytId: id.videoId, title: decode(sn.title || ''), channel: decode(sn.channelTitle || ''), thumb: thumbOf(sn, id.videoId) });
    } else if (id?.kind === 'youtube#playlist' && typeof id.playlistId === 'string') {
      out.push({ kind: 'playlist', ytId: id.playlistId, title: decode(sn.title || ''), channel: decode(sn.channelTitle || ''), thumb: thumbOf(sn) });
    }
  }
  return out;
}

/** "PT1H2M3S" → 3723. Unknown shapes → undefined. */
export function parseIsoDuration(s: unknown): number | undefined {
  if (typeof s !== 'string') return undefined;
  const m = /^P(?:(\d+)D)?T?(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?$/.exec(s);
  if (!m || s === 'P' || s === 'PT') return undefined;
  const [, d, h, mi, se] = m.map((x) => (x ? Number(x) : 0));
  return d * 86400 + h * 3600 + mi * 60 + se;
}

export function parseVideoDetails(json: any): Map<string, { duration?: number; views?: number }> {
  const map = new Map<string, { duration?: number; views?: number }>();
  for (const it of Array.isArray(json?.items) ? json.items : []) {
    if (typeof it?.id !== 'string') continue;
    const v = Number(it?.statistics?.viewCount);
    map.set(it.id, { duration: parseIsoDuration(it?.contentDetails?.duration), views: Number.isFinite(v) ? v : undefined });
  }
  return map;
}

export function parsePlaylistDetails(json: any): Map<string, number> {
  const map = new Map<string, number>();
  for (const it of Array.isArray(json?.items) ? json.items : []) {
    const n = Number(it?.contentDetails?.itemCount);
    if (typeof it?.id === 'string' && Number.isFinite(n)) map.set(it.id, n);
  }
  return map;
}

/** One page of a playlist's videos. Deleted/private entries are dropped. */
export function parsePlaylistItems(json: any): { items: YtResult[]; next?: string } {
  const items: YtResult[] = [];
  for (const it of Array.isArray(json?.items) ? json.items : []) {
    const sn = it?.snippet;
    const vid = sn?.resourceId?.videoId;
    if (typeof vid !== 'string') continue;
    const title = decode(sn.title || '');
    if (title === 'Deleted video' || title === 'Private video') continue;
    items.push({
      kind: 'video',
      ytId: vid,
      title,
      channel: decode(sn.videoOwnerChannelTitle || sn.channelTitle || ''),
      thumb: thumbOf(sn, vid),
    });
  }
  return { items, next: typeof json?.nextPageToken === 'string' ? json.nextPageToken : undefined };
}

/** Plain-words reason for a failed Data API call (the backend only passes the status). */
export function ytErrorText(err: unknown): string {
  const msg = String((err as any)?.message ?? err ?? '');
  if (/HTTP 400/.test(msg)) return 'YouTube refused the key. Check it in Settings → Online.';
  if (/HTTP 403/.test(msg)) return "YouTube refused: today's search limit is used up, or the YouTube Data API isn't turned on for this key.";
  if (/HTTP 404/.test(msg)) return 'Not found. The playlist may be private.';
  if (/aborted|fetch failed|Failed to fetch|NetworkError/i.test(msg)) return "Couldn't reach YouTube. Check your connection.";
  return 'YouTube lookup failed.';
}

// ── Transport ───────────────────────────────────────────────────────────────

/** JSON GET through the backend (it sets the User-Agent and owns the host
 *  allowlist); falls back to fetch in the browser preview. */
export async function ytGet(url: string): Promise<any> {
  const api = (window as any).electronAPI;
  if (api?.httpGetJson) return api.httpGetJson(url);
  const res = await fetch(url);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

export function formatDuration(s?: number): string {
  if (s === undefined) return '';
  if (s === 0) return 'LIVE'; // live streams report a zero length
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = Math.floor(s % 60).toString().padStart(2, '0');
  return h ? `${h}:${m.toString().padStart(2, '0')}:${sec}` : `${m}:${sec}`;
}

export function formatViews(n?: number): string {
  if (n === undefined) return '';
  if (n >= 1e9) return `${(n / 1e9).toFixed(1).replace(/\.0$/, '')}B views`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1).replace(/\.0$/, '')}M views`;
  if (n >= 1e3) return `${Math.round(n / 1e3)}K views`;
  return `${n} views`;
}

// ── High-level calls ────────────────────────────────────────────────────────

/** Title + channel for a link, no key needed. Null if YouTube doesn't know it. */
export async function lookupTitle(item: Pick<YouTubeItem, 'kind' | 'ytId'>): Promise<{ title: string; channel: string } | null> {
  try {
    return parseOembed(await ytGet(oembedUrl(item)));
  } catch {
    return null;
  }
}

/** Search, then fill in lengths/views/counts (cheap follow-up calls). */
export async function searchYouTube(q: string, key: string): Promise<YtResult[]> {
  const results = parseSearch(await ytGet(searchUrl(q, key)));
  const vids = results.filter((r) => r.kind === 'video').map((r) => r.ytId);
  const lists = results.filter((r) => r.kind === 'playlist').map((r) => r.ytId);
  const [vd, pd] = await Promise.all([
    vids.length ? ytGet(videoDetailsUrl(vids, key)).then(parseVideoDetails).catch(() => null) : null,
    lists.length ? ytGet(playlistDetailsUrl(lists, key)).then(parsePlaylistDetails).catch(() => null) : null,
  ]);
  return results.map((r) =>
    r.kind === 'video' ? { ...r, ...(vd?.get(r.ytId) ?? {}) } : { ...r, count: pd?.get(r.ytId) }
  );
}

/** A playlist's videos (up to `limit`). */
export async function playlistVideos(listId: string, key: string, limit = 200): Promise<YtResult[]> {
  const out: YtResult[] = [];
  let token: string | undefined;
  do {
    const page = parsePlaylistItems(await ytGet(playlistItemsUrl(listId, key, token)));
    out.push(...page.items);
    token = page.next;
  } while (token && out.length < limit);
  return out.slice(0, limit);
}
