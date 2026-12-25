import React from 'react';
import { Youtube, X, Play, Plus, Check, ListVideo, ExternalLink, Loader2 } from 'lucide-react';
import type { YouTubeItem } from '../types';
import { parseYouTube, youTubeThumb } from '../utils/youtube';
import { formatDuration, formatViews, lookupTitle, playlistVideos, ytErrorText, type YtResult } from './ytApi';
import { useYouTubeSearch } from './useYouTubeSearch';
import { useYtKey } from './useYtKey';
import { youTubeLinksIn } from './useYouTubeLinkDrop';

// ADD FROM YOUTUBE: the one place to bring YouTube onto the desktop.
//   SEARCH       — YouTube search (needs the user's free key; Enter only).
//   PASTE LINKS  — any number of links at once; names fill in by themselves.
//   PLAYLIST     — open a playlist to add it whole or pick videos from it.
// Pure UI over useYouTube's add/play calls; it never touches the player.

type Tab = 'search' | 'paste' | 'playlist';
type Target = { kind: YouTubeItem['kind']; ytId: string; name?: string; channel?: string };

export interface YouTubeAddDialogProps {
  onAddMany: (entries: { name?: string; urlOrId: string; channel?: string }[]) => number;
  has: (kind: YouTubeItem['kind'], ytId: string) => boolean;
  onPlay: (t: Target) => void;
  onOpenSettings: () => void;
  onClose: () => void;
  initialQuery?: string;
}

const linkOf = (r: { kind: YouTubeItem['kind']; ytId: string }) =>
  r.kind === 'playlist' ? `https://www.youtube.com/playlist?list=${r.ytId}` : `https://youtu.be/${r.ytId}`;

export const YouTubeAddDialog = ({ onAddMany, has, onPlay, onOpenSettings, onClose, initialQuery = '' }: YouTubeAddDialogProps) => {
  const [tab, setTab] = React.useState<Tab>('search');
  // Re-render after an add so ADD flips to ADDED.
  const [, bump] = React.useReducer((n: number) => n + 1, 0);
  const add = (entries: { name?: string; urlOrId: string; channel?: string }[]) => {
    const n = onAddMany(entries);
    bump();
    return n;
  };
  const [openList, setOpenList] = React.useState<string>('');
  // Escape closes from anywhere (focus can drop to <body> after a button disables).
  const closeRef = React.useRef(onClose);
  closeRef.current = onClose;
  React.useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && closeRef.current();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  return (
    <div
      className="fixed inset-0 z-[9000] flex items-center justify-center p-4 bg-brutal-black/70 pointer-events-auto"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-label="Add from YouTube"
        className="w-full max-w-xl max-h-[85vh] flex flex-col bg-brutal-black border-[3px] border-brutal-white shadow-[8px_8px_0_0_rgba(0,0,0,0.85)] text-brutal-white"
        onClick={(e: React.MouseEvent) => e.stopPropagation()}
      >
        <div className="shrink-0 flex items-center gap-2 px-3 py-1.5 bg-brutal-white text-brutal-black border-b-[3px] border-brutal-black">
          <Youtube size={14} />
          <span className="text-xs font-medium tracking-[0.08em]">ADD FROM YOUTUBE</span>
          <span className="flex-1" />
          <button type="button" onClick={onClose} aria-label="Close" className="p-0.5 hover:bg-brutal-black hover:text-brutal-white">
            <X size={14} />
          </button>
        </div>

        <div className="shrink-0 flex px-4 border-b border-brutal-white/20" role="tablist">
          {([['search', 'SEARCH'], ['paste', 'PASTE LINKS'], ['playlist', 'PLAYLIST']] as const).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              onClick={() => setTab(id)}
              className={`px-2.5 py-2 text-[11px] tracking-[0.12em] border-b-[3px] -mb-px ${
                tab === id ? 'border-brutal-white text-brutal-white' : 'border-transparent text-brutal-white/55 hover:text-brutal-white'
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="flex-1 min-h-0 flex flex-col">
          {tab === 'search' && (
            <SearchTab
              initialQuery={initialQuery}
              has={has}
              add={add}
              onPlay={onPlay}
              onOpenSettings={onOpenSettings}
              onOpenList={(id) => {
                setOpenList(id);
                setTab('playlist');
              }}
            />
          )}
          {tab === 'paste' && <PasteTab has={has} add={add} />}
          {tab === 'playlist' && <PlaylistTab key={openList} initial={openList} has={has} add={add} onPlay={onPlay} onOpenSettings={onOpenSettings} />}
        </div>
      </div>
    </div>
  );
};

// ── Shared row ──────────────────────────────────────────────────────────────

const ResultRow = ({ r, added, onAdd, onPlay, onOpen }: { r: YtResult; added: boolean; onAdd: () => void; onPlay?: () => void; onOpen?: () => void; key?: string }) => {
  const meta = [r.channel, r.kind === 'video' ? formatViews(r.views) : r.count !== undefined ? `${r.count} videos` : 'Playlist']
    .filter(Boolean)
    .join(' · ');
  return (
    <div className="flex items-center gap-3 px-4 py-2 border-t border-brutal-white/15">
      <div className="relative w-16 h-9 shrink-0 bg-brutal-white/10 overflow-hidden">
        {r.thumb ? <img src={r.thumb} alt="" className="w-full h-full object-cover" referrerPolicy="no-referrer" loading="lazy" /> : <ListVideo size={14} className="m-auto mt-2.5 opacity-40" />}
        <span className="absolute right-0.5 bottom-0.5 bg-black/80 text-white text-[9px] leading-none px-0.5 py-px">
          {r.kind === 'playlist' ? 'LIST' : formatDuration(r.duration)}
        </span>
      </div>
      <div className="flex-1 min-w-0">
        <p className="text-xs font-medium truncate" title={r.title}>{r.title}</p>
        <p className="text-[11px] text-brutal-white/50 truncate">{meta}</p>
      </div>
      {onOpen && (
        <button type="button" className="set-btn" onClick={onOpen} title="Show the videos in this playlist">
          OPEN
        </button>
      )}
      {onPlay && (
        <button type="button" className="set-btn" onClick={onPlay} aria-label={`Play ${r.title}`} title="Play now">
          <Play size={11} fill="currentColor" />
        </button>
      )}
      <button
        type="button"
        onClick={onAdd}
        disabled={added}
        className={added ? 'set-btn !opacity-100 bg-brutal-white text-brutal-black border-brutal-white' : 'set-btn'}
      >
        {added ? <><Check size={11} /> ADDED</> : <><Plus size={11} /> ADD</>}
      </button>
    </div>
  );
};

const NeedKey = ({ onOpenSettings, query }: { onOpenSettings: () => void; query: string }) => (
  <div className="m-4 p-3 border border-dashed border-brutal-white/30 text-xs text-brutal-white/70 leading-relaxed">
    Searching needs your own free YouTube key, added once in Settings → Online. Pasting links works without one.
    <div className="flex gap-2 mt-3">
      <button type="button" className="set-key" onClick={onOpenSettings}>OPEN SETTINGS</button>
      {query.trim() && (
        <a className="set-btn" href={`https://www.youtube.com/results?search_query=${encodeURIComponent(query.trim())}`} target="_blank" rel="noreferrer">
          <ExternalLink size={11} /> SEARCH ON YOUTUBE.COM
        </a>
      )}
    </div>
  </div>
);

// ── SEARCH ──────────────────────────────────────────────────────────────────

const SearchTab = ({
  initialQuery, has, add, onPlay, onOpenSettings, onOpenList,
}: {
  initialQuery: string;
  has: YouTubeAddDialogProps['has'];
  add: (e: { name?: string; urlOrId: string; channel?: string }[]) => number;
  onPlay: (t: Target) => void;
  onOpenSettings: () => void;
  onOpenList: (id: string) => void;
}) => {
  const search = useYouTubeSearch();
  const [q, setQ] = React.useState(initialQuery);
  const inputRef = React.useRef<HTMLInputElement>(null);
  React.useEffect(() => {
    inputRef.current?.focus();
    if (initialQuery.trim()) search.run(initialQuery);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A pasted link in the search box just becomes that video.
  const asLink = parseYouTube(q);

  return (
    <>
      <form
        className="shrink-0 flex gap-2 px-4 py-3"
        onSubmit={(e: React.FormEvent) => {
          e.preventDefault();
          if (asLink) add([{ urlOrId: q }]);
          else search.run(q);
        }}
      >
        <input
          ref={inputRef}
          value={q}
          onChange={(e: { target: { value: string } }) => setQ(e.target.value)}
          placeholder="Song, artist, or a YouTube link"
          aria-label="Search YouTube"
          className="flex-1 min-w-0 bg-brutal-black border border-brutal-white/40 focus:border-brutal-white px-2.5 py-1.5 text-[13px] text-brutal-white focus:outline-none"
        />
        <button type="submit" className="set-key" disabled={!q.trim() || (!asLink && !search.hasKey)}>
          {asLink ? 'ADD LINK' : 'SEARCH'}
        </button>
      </form>
      <div className="flex-1 min-h-0 overflow-y-auto custom-scrollbar">
        {!search.hasKey && !asLink ? (
          <NeedKey onOpenSettings={onOpenSettings} query={q} />
        ) : search.loading ? (
          <p className="px-4 py-6 text-xs text-brutal-white/50 flex items-center gap-2"><Loader2 size={13} className="animate-spin" /> Searching YouTube…</p>
        ) : search.error ? (
          <p className="px-4 py-6 text-xs text-[#ff6b6b]">{search.error}</p>
        ) : search.query && !search.results.length ? (
          <p className="px-4 py-6 text-xs text-brutal-white/50">Nothing found for “{search.query}”.</p>
        ) : (
          search.results.map((r) => (
            <ResultRow
              key={`${r.kind}:${r.ytId}`}
              r={r}
              added={has(r.kind, r.ytId)}
              onAdd={() => add([{ name: r.title, urlOrId: linkOf(r), channel: r.channel }])}
              onPlay={() => onPlay({ kind: r.kind, ytId: r.ytId, name: r.title, channel: r.channel })}
              onOpen={r.kind === 'playlist' ? () => onOpenList(r.ytId) : undefined}
            />
          ))
        )}
      </div>
      <p className="shrink-0 px-4 py-2.5 border-t border-brutal-white/15 text-[11px] text-brutal-white/45">
        Enter searches. Each search uses 1 of about 100 a day on your key. Added videos become desktop tiles.
      </p>
    </>
  );
};

// ── PASTE LINKS ─────────────────────────────────────────────────────────────

const PasteTab = ({ has, add }: { has: YouTubeAddDialogProps['has']; add: (e: { name?: string; urlOrId: string; channel?: string }[]) => number }) => {
  const [text, setText] = React.useState('');
  const [names, setNames] = React.useState<Record<string, { title: string; channel: string } | null>>({});
  const [result, setResult] = React.useState<string | null>(null);

  const links = React.useMemo(() => {
    const seen = new Set<string>();
    const out: { url: string; kind: YouTubeItem['kind']; ytId: string }[] = [];
    for (const url of youTubeLinksIn(text)) {
      const p = parseYouTube(url)!;
      const k = `${p.kind}:${p.ytId}`;
      if (seen.has(k)) continue;
      seen.add(k);
      out.push({ url, ...p });
    }
    return out;
  }, [text]);

  // Look up each new link's name (no key needed).
  React.useEffect(() => {
    for (const l of links) {
      const k = `${l.kind}:${l.ytId}`;
      if (k in names) continue;
      setNames((n) => ({ ...n, [k]: null }));
      void lookupTitle(l).then((meta) => setNames((n) => ({ ...n, [k]: meta ?? { title: '', channel: '' } })));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [links]);

  const fresh = links.filter((l) => !has(l.kind, l.ytId));

  return (
    <>
      <div className="shrink-0 px-4 pt-3">
        <textarea
          value={text}
          onChange={(e: { target: { value: string } }) => { setText(e.target.value); setResult(null); }}
          placeholder={'Paste YouTube links, one per line\nhttps://youtu.be/…\nhttps://www.youtube.com/playlist?list=…'}
          aria-label="YouTube links"
          rows={4}
          autoFocus
          className="w-full resize-none bg-brutal-black border border-brutal-white/40 focus:border-brutal-white px-2.5 py-2 font-code text-[12px] text-brutal-white focus:outline-none"
        />
      </div>
      <div className="flex-1 min-h-0 overflow-y-auto custom-scrollbar mt-2">
        {links.map((l) => {
          const k = `${l.kind}:${l.ytId}`;
          const meta = names[k];
          const thumb = youTubeThumb(l);
          return (
            <div key={k} className="flex items-center gap-3 px-4 py-1.5 border-t border-brutal-white/15">
              <div className="w-12 h-7 shrink-0 bg-brutal-white/10 overflow-hidden">
                {thumb ? <img src={thumb} alt="" className="w-full h-full object-cover" referrerPolicy="no-referrer" /> : <ListVideo size={12} className="m-auto mt-2 opacity-40" />}
              </div>
              <div className="flex-1 min-w-0">
                <p className="text-xs truncate">{meta === undefined || meta === null ? 'Looking up the name…' : meta.title || "YouTube didn't give a name"}</p>
                <p className="text-[11px] text-brutal-white/45 truncate">
                  {meta && !meta.title ? 'It may be private, removed, or a finished live stream.' : meta?.channel || (l.kind === 'playlist' ? 'Playlist' : 'Video')}
                </p>
              </div>
              {has(l.kind, l.ytId) && <span className="text-[10px] tracking-[0.08em] text-brutal-white/50">ON DESKTOP</span>}
            </div>
          );
        })}
        {!links.length && text.trim() && <p className="px-4 py-3 text-xs text-brutal-white/50">No YouTube links found in that text.</p>}
      </div>
      <div className="shrink-0 flex items-center gap-3 px-4 py-2.5 border-t border-brutal-white/15">
        <span className="flex-1 text-[11px] text-brutal-white/45">
          {result ?? 'No key needed. You can also drop a link on the desktop, or press Ctrl+V there.'}
        </span>
        <button
          type="button"
          className="set-key"
          disabled={!fresh.length}
          onClick={() => {
            const n = add(fresh.map((l) => {
              const meta = names[`${l.kind}:${l.ytId}`];
              return { urlOrId: l.url, name: meta?.title || undefined, channel: meta?.channel || undefined };
            }));
            setResult(`Added ${n} ${n === 1 ? 'tile' : 'tiles'} to the desktop.`);
          }}
        >
          ADD {fresh.length > 1 ? `ALL ${fresh.length}` : ''}
        </button>
      </div>
    </>
  );
};

// ── PLAYLIST ────────────────────────────────────────────────────────────────

const PlaylistTab = ({
  initial, has, add, onPlay, onOpenSettings,
}: {
  initial: string;
  key?: string;
  has: YouTubeAddDialogProps['has'];
  add: (e: { name?: string; urlOrId: string; channel?: string }[]) => number;
  onPlay: (t: Target) => void;
  onOpenSettings: () => void;
}) => {
  const [key] = useYtKey();
  const [input, setInput] = React.useState(initial ? `https://www.youtube.com/playlist?list=${initial}` : '');
  const [videos, setVideos] = React.useState<YtResult[] | null>(null);
  const [loading, setLoading] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const [listName, setListName] = React.useState<string>('');

  const parsed = parseYouTube(input);
  const listId = parsed?.kind === 'playlist' ? parsed.ytId : '';

  const load = React.useCallback(
    (id: string) => {
      if (!id) return;
      setError(null);
      setVideos(null);
      void lookupTitle({ kind: 'playlist', ytId: id }).then((m) => setListName(m?.title || ''));
      if (!key) return;
      setLoading(true);
      playlistVideos(id, key)
        .then(setVideos)
        .catch((e) => setError(ytErrorText(e)))
        .finally(() => setLoading(false));
    },
    [key]
  );
  React.useEffect(() => {
    if (initial) load(initial);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const freshVideos = (videos ?? []).filter((v) => !has('video', v.ytId));

  return (
    <>
      <form
        className="shrink-0 flex gap-2 px-4 py-3"
        onSubmit={(e: React.FormEvent) => {
          e.preventDefault();
          load(listId);
        }}
      >
        <input
          value={input}
          onChange={(e: { target: { value: string } }) => setInput(e.target.value)}
          placeholder="Paste a YouTube playlist link (yours or anyone's public one)"
          aria-label="Playlist link"
          className="flex-1 min-w-0 bg-brutal-black border border-brutal-white/40 focus:border-brutal-white px-2.5 py-1.5 text-[13px] text-brutal-white focus:outline-none"
        />
        <button type="submit" className="set-key" disabled={!listId}>OPEN</button>
      </form>

      {listId && (
        <div className="shrink-0 flex flex-wrap items-center gap-2 px-4 pb-3">
          <span className="flex-1 min-w-0 text-xs font-medium truncate">{listName || 'Playlist'}</span>
          <button
            type="button"
            className="set-btn"
            disabled={has('playlist', listId)}
            onClick={() => add([{ urlOrId: `https://www.youtube.com/playlist?list=${listId}`, name: listName || undefined }])}
          >
            {has('playlist', listId) ? <><Check size={11} /> ON DESKTOP</> : <><Plus size={11} /> ADD AS ONE TILE</>}
          </button>
          <button type="button" className="set-btn" onClick={() => onPlay({ kind: 'playlist', ytId: listId, name: listName })}>
            <Play size={11} fill="currentColor" /> PLAY
          </button>
          {videos && freshVideos.length > 0 && (
            <button
              type="button"
              className="set-btn"
              onClick={() => add(freshVideos.map((v) => ({ urlOrId: linkOf(v), name: v.title, channel: v.channel })))}
            >
              <Plus size={11} /> ADD ALL {freshVideos.length} AS TILES
            </button>
          )}
        </div>
      )}

      <div className="flex-1 min-h-0 overflow-y-auto custom-scrollbar">
        {!listId ? (
          <p className="px-4 py-3 text-xs text-brutal-white/50 leading-relaxed">
            Add a whole playlist as one tile (plays through in order), or open it to pick single videos.
          </p>
        ) : !key ? (
          <NeedKey onOpenSettings={onOpenSettings} query="" />
        ) : loading ? (
          <p className="px-4 py-6 text-xs text-brutal-white/50 flex items-center gap-2"><Loader2 size={13} className="animate-spin" /> Opening the playlist…</p>
        ) : error ? (
          <p className="px-4 py-6 text-xs text-[#ff6b6b]">{error}</p>
        ) : videos ? (
          videos.length ? (
            videos.map((v) => (
              <ResultRow
                key={v.ytId}
                r={v}
                added={has('video', v.ytId)}
                onAdd={() => add([{ urlOrId: linkOf(v), name: v.title, channel: v.channel }])}
                onPlay={() => onPlay({ kind: 'video', ytId: v.ytId, name: v.title, channel: v.channel })}
              />
            ))
          ) : (
            <p className="px-4 py-6 text-xs text-brutal-white/50">This playlist has no public videos.</p>
          )
        ) : (
          <p className="px-4 py-3 text-xs text-brutal-white/50">Press OPEN to see its videos.</p>
        )}
      </div>
    </>
  );
};
