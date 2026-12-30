import React from 'react';
import { Tag, X, Loader2, Search, ImagePlus, Trash2, Check, Music } from 'lucide-react';
import type { Track } from '../types';
import { usePersistentState } from '../hooks/usePersistentState';
import {
  findSong, findAlbum, albumTracks, matchAlbumTracks, isPlaceholderTitle, type TagMatch, type JsonGetter,
} from './tagLookup';

// EDIT TAGS: one song or many. Left, what's being edited ("All" edits shared
// fields at once); middle, the fields and cover; right, AUTO-FETCH from iTunes
// and Deezer with a tick per field. Nothing is written until SAVE: then the
// changes go into the music files (lofty, src-tauri/src/tags.rs) and BRUTAL's
// library, or BRUTAL only.

type Key = 'name' | 'artist' | 'albumArtist' | 'album' | 'year' | 'trackNo' | 'trackTotal' | 'discNo' | 'genre' | 'composer' | 'explicit' | 'lyrics';
type Val = string | number | boolean | null | undefined;
type Values = Partial<Record<Key, Val>>;
type CoverEdit = { blob: Blob; url: string } | null;

const NUM_KEYS: Key[] = ['year', 'trackNo', 'trackTotal', 'discNo'];
const LABEL: Record<Key, string> = {
  name: 'TITLE', artist: 'ARTIST', albumArtist: 'ALBUM ARTIST', album: 'ALBUM', year: 'YEAR', trackNo: 'TRACK',
  trackTotal: 'OF', discNo: 'DISC', genre: 'GENRE', composer: 'COMPOSER', explicit: 'RATING', lyrics: 'LYRICS',
};
/** File-tag field names (tags.rs TagEdit) for each editor key. */
const FILE_KEY: Record<Key, string> = {
  name: 'title', artist: 'artist', albumArtist: 'albumArtist', album: 'album', year: 'year', trackNo: 'track',
  trackTotal: 'trackTotal', discNo: 'disc', genre: 'genre', composer: 'composer', explicit: 'explicit', lyrics: 'lyrics',
};

export interface TagEditorProps {
  tracks: Track[];
  updateTrackDetails: (id: string, updates: Partial<Track>) => Promise<void>;
  setTrackCover: (ids: string[], blob: Blob | null) => Promise<void>;
  onClose: () => void;
  key?: string;
}

const api = () => (window as any).electronAPI;

const getJson: JsonGetter = async (url) => {
  const a = api();
  if (a?.httpGetJson) return a.httpGetJson(url);
  const r = await fetch(url);
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r.json();
};

async function downloadCover(url: string): Promise<Blob> {
  const a = api();
  const type = /\.png(\?|$)/i.test(url) ? 'image/png' : 'image/jpeg';
  if (a?.fetchCover) return new Blob([await a.fetchCover(url)], { type });
  const r = await fetch(url);
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r.blob();
}

async function blobToBase64(b: Blob): Promise<string> {
  const bytes = new Uint8Array(await b.arrayBuffer());
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

const empty = (v: Val) => v === undefined || v === null || v === '';
const same = (a: Val, b: Val) => (empty(a) && empty(b)) || a === b;

function baseOf(t: Track, file?: any): Values {
  return {
    name: t.name,
    artist: t.artist === 'Unknown Artist' ? '' : t.artist,
    album: t.album === 'Unknown Album' ? '' : t.album,
    albumArtist: t.albumArtist ?? file?.albumArtist ?? undefined,
    year: t.year ?? file?.year ?? undefined,
    trackNo: t.trackNo ?? file?.track ?? undefined,
    trackTotal: t.trackTotal ?? file?.trackTotal ?? undefined,
    discNo: t.discNo ?? file?.disc ?? undefined,
    genre: (t.genre === 'Unknown Genre' ? undefined : t.genre) ?? file?.genre ?? undefined,
    composer: t.composer ?? file?.composer ?? undefined,
    explicit: t.explicit,
    lyrics: t.lyrics ?? file?.lyrics ?? undefined,
  };
}

export const TagEditor = ({ tracks, updateTrackDetails, setTrackCover, onClose }: TagEditorProps) => {
  const ids = React.useMemo(() => tracks.map((t) => t.id), [tracks]);
  const byId = React.useMemo(() => new Map(tracks.map((t) => [t.id, t])), [tracks]);
  const multi = tracks.length > 1;
  const [active, setActive] = React.useState<string>(multi ? 'all' : ids[0]);
  const scope = active === 'all' ? ids : [active];

  // What the files say, for the fields BRUTAL's importer doesn't keep.
  const [fileTags, setFileTags] = React.useState<Record<string, any>>({});
  React.useEffect(() => {
    const a = api();
    if (!a?.readTags) return;
    let alive = true;
    (async () => {
      for (const t of tracks.slice(0, 300)) {
        if (!t.nativePath) continue;
        try {
          const tags = await a.readTags(t.nativePath);
          if (alive) setFileTags((m) => ({ ...m, [t.id]: tags }));
        } catch {
          /* unreadable: the editor still works from BRUTAL's own data */
        }
      }
    })();
    return () => {
      alive = false;
    };
  }, [tracks]);

  const base = React.useCallback((id: string) => baseOf(byId.get(id)!, fileTags[id]), [byId, fileTags]);

  const [edits, setEdits] = React.useState<Record<string, Values>>({});
  const [covers, setCovers] = React.useState<Record<string, CoverEdit>>({});
  const current = (id: string, k: Key): Val => (edits[id] && k in edits[id] ? edits[id][k] : base(id)[k]);
  const changed = (id: string, k: Key) => !!edits[id] && k in edits[id] && !same(edits[id][k], base(id)[k]);

  const setField = (k: Key, v: Val, only: string[] = scope) =>
    setEdits((e) => {
      const n = { ...e };
      for (const id of only) n[id] = { ...(n[id] ?? {}), [k]: v };
      return n;
    });

  const coverUrlOf = (id: string) => (id in covers ? covers[id]?.url : byId.get(id)?.coverUrl);
  const setCover = (blob: Blob | null, only: string[] = scope) => {
    const url = blob ? URL.createObjectURL(blob) : undefined;
    setCovers((c) => {
      const n = { ...c };
      for (const id of only) n[id] = blob ? { blob, url: url! } : null;
      return n;
    });
  };

  const changeCount = ids.reduce(
    (a, id) => a + (Object.keys(LABEL) as Key[]).filter((k) => changed(id, k)).length + (id in covers ? 1 : 0),
    0
  );
  const dirty = changeCount > 0;

  // ── Field rendering ──
  const fieldState = (k: Key) => {
    const vals = scope.map((id) => current(id, k));
    const first = vals[0];
    const mixed = vals.some((v) => !same(v, first));
    return { value: mixed ? '' : first, mixed, changed: scope.some((id) => changed(id, k)) };
  };

  // A render call, not a component: a component defined in here would remount
  // its input on every keystroke and drop the cursor.
  const field = (k: Key, wide?: boolean) => {
    const st = fieldState(k);
    const isNum = NUM_KEYS.includes(k);
    return (
      <label key={k} className={`block min-w-0 ${wide ? 'col-span-2' : ''}`}>
        <span className="block text-[9px] tracking-[0.12em] text-brutal-white/50 mb-0.5">{LABEL[k]}</span>
        <input
          value={st.value === undefined || st.value === null ? '' : String(st.value)}
          placeholder={st.mixed ? `${scope.length} different` : ''}
          inputMode={isNum ? 'numeric' : undefined}
          onChange={(e: { target: { value: string } }) => {
            const raw = e.target.value;
            if (isNum) {
              const digits = raw.replace(/\D/g, '').slice(0, 4);
              setField(k, digits ? Number(digits) : null);
            } else setField(k, raw);
          }}
          className={`w-full min-w-0 bg-brutal-black border px-2 py-1 text-[12px] text-brutal-white focus:outline-none placeholder:italic placeholder:text-brutal-white/35 ${
            st.changed ? 'border-[#C1272D] shadow-[inset_3px_0_0_#C1272D]' : 'border-brutal-white/35 focus:border-brutal-white'
          }`}
        />
      </label>
    );
  };

  // ── Cover ──
  const coverInput = React.useRef<HTMLInputElement>(null);
  const coverShown = (() => {
    const urls = scope.map(coverUrlOf);
    return urls.every((u) => u === urls[0]) ? urls[0] : 'mixed';
  })();
  const onPasteCover = (e: React.ClipboardEvent) => {
    const f = [...(e.clipboardData?.files ?? [])].find((x) => x.type.startsWith('image/'));
    if (f) {
      e.preventDefault();
      setCover(f);
    }
  };

  // ── Auto-fetch ──
  const albumMode = active === 'all' && multi;
  const [matches, setMatches] = React.useState<TagMatch[] | null>(null);
  const [pick, setPick] = React.useState(0);
  const [fetching, setFetching] = React.useState(false);
  const [fetchErr, setFetchErr] = React.useState<string | null>(null);
  const [tracklist, setTracklist] = React.useState<Map<string, TagMatch> | null>(null);
  const [ticks, setTicks] = React.useState<Set<string>>(new Set());

  const common = (k: Key) => {
    const st = fieldState(k);
    return st.mixed ? undefined : (st.value as string | undefined);
  };

  const runFetch = async () => {
    setFetching(true);
    setFetchErr(null);
    setMatches(null);
    setTracklist(null);
    try {
      const found = albumMode
        ? await findAlbum(String(common('album') ?? ''), (common('albumArtist') || common('artist')) as string | undefined, getJson)
        : await findSong(
            {
              title: String(current(active, 'name') ?? ''),
              artist: String(current(active, 'artist') ?? ''),
              album: String(current(active, 'album') ?? ''),
              duration: byId.get(active)?.duration,
            },
            getJson
          );
      setMatches(found);
      setPick(0);
      if (!found.length) setFetchErr('Nothing found. Fix the artist or title a little and try again.');
    } catch {
      setFetchErr("Couldn't reach iTunes or Deezer.");
    } finally {
      setFetching(false);
    }
  };

  // Single songs with gaps look themselves up as soon as the editor opens.
  const autoRan = React.useRef(false);
  React.useEffect(() => {
    if (autoRan.current || multi) return;
    const t = tracks[0];
    if (!t) return;
    const missing = !t.coverUrl || !t.genre || !t.year || isPlaceholderTitle(t.name) || t.album === 'Unknown Album';
    if (missing) {
      autoRan.current = true;
      void runFetch();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const chosen = matches?.[pick];

  // Album mode: load the release's tracklist and pair it with the files.
  React.useEffect(() => {
    if (!albumMode || !chosen) return;
    let alive = true;
    setTracklist(null);
    albumTracks(chosen, getJson)
      .then((tl) => {
        if (!alive) return;
        setTracklist(
          matchAlbumTracks(
            ids.map((id) => ({ id, title: String(current(id, 'name') ?? ''), duration: byId.get(id)?.duration, trackNo: current(id, 'trackNo') as number | undefined })),
            tl
          )
        );
      })
      .catch(() => alive && setTracklist(new Map()));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [albumMode, chosen]);

  // Rows to tick: found value vs what's there now.
  type Row = { key: string; label: string; from: string; to: string; preTick: boolean };
  const rows: Row[] = React.useMemo(() => {
    if (!chosen) return [];
    const out: Row[] = [];
    const show = (v: Val) => (empty(v) ? '—' : v === true ? 'Explicit' : v === false ? 'Clean' : String(v));
    const keys: Key[] = albumMode
      ? ['album', 'albumArtist', 'year', 'genre', 'trackTotal']
      : ['name', 'artist', 'album', 'albumArtist', 'year', 'trackNo', 'trackTotal', 'discNo', 'genre', 'explicit'];
    for (const k of keys) {
      const to = (chosen as any)[k === 'name' ? 'title' : k] as Val;
      if (empty(to)) continue;
      const fromVals = scope.map((id) => current(id, k));
      const mixed = fromVals.some((v) => !same(v, fromVals[0]));
      const from = mixed ? 'mixed' : fromVals[0];
      if (!mixed && same(from, to)) continue;
      const fromEmpty = !mixed && (empty(from) || (k === 'name' && isPlaceholderTitle(String(from))));
      out.push({ key: k, label: LABEL[k], from: mixed ? 'mixed' : show(from), to: show(to), preTick: fromEmpty });
    }
    if (chosen.coverUrl) {
      const none = scope.every((id) => !coverUrlOf(id));
      out.push({ key: 'cover', label: 'COVER', from: none ? 'none' : 'current', to: '1000 × 1000', preTick: none });
    }
    if (albumMode && tracklist && tracklist.size) {
      const placeholders = ids.filter((id) => isPlaceholderTitle(String(current(id, 'name') ?? ''))).length;
      out.push({
        key: 'titles',
        label: 'TITLES + NUMBERS',
        from: `${tracklist.size} of ${ids.length} songs matched`,
        to: [...tracklist.values()].slice(0, 2).map((m) => m.title).join(', ') + (tracklist.size > 2 ? '…' : ''),
        preTick: placeholders > 0,
      });
    }
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chosen, tracklist, albumMode, active, edits, fileTags, covers]);

  React.useEffect(() => {
    setTicks(new Set(rows.filter((r) => r.preTick).map((r) => r.key)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chosen, tracklist]);

  const [applying, setApplying] = React.useState(false);
  const applyTicked = async () => {
    if (!chosen) return;
    setApplying(true);
    try {
      for (const r of rows) {
        if (!ticks.has(r.key) || r.key === 'cover' || r.key === 'titles') continue;
        const k = r.key as Key;
        setField(k, (chosen as any)[k === 'name' ? 'title' : k]);
      }
      if (ticks.has('titles') && tracklist) {
        setEdits((e) => {
          const n = { ...e };
          for (const [id, m] of tracklist) {
            n[id] = { ...(n[id] ?? {}), name: m.title, trackNo: m.trackNo, ...(m.discNo ? { discNo: m.discNo } : {}), ...(m.explicit !== undefined ? { explicit: m.explicit } : {}) };
          }
          return n;
        });
      }
      if (ticks.has('cover') && chosen.coverUrl) {
        try {
          setCover(await downloadCover(chosen.coverUrl));
        } catch {
          setFetchErr("The cover couldn't be downloaded; the other fields were applied.");
        }
      }
    } finally {
      setTicks(new Set());
      setApplying(false);
    }
  };

  // ── Save ──
  const [target, setTarget] = usePersistentState<'files' | 'brutal'>('brutal-tagSaveTarget', 'files');
  const [saving, setSaving] = React.useState(false);
  const [result, setResult] = React.useState<string | null>(null);

  const save = async () => {
    setSaving(true);
    setResult(null);
    const failed: string[] = [];
    let saved = 0;
    let wroteFiles = 0;
    let noFile = 0;
    try {
      const coverGroups = new Map<Blob | null, string[]>();
      for (const id of ids) {
        const t = byId.get(id)!;
        const keys = (Object.keys(LABEL) as Key[]).filter((k) => changed(id, k));
        const hasCover = id in covers;
        if (!keys.length && !hasCover) continue;

        if (target === 'files' && !(t.nativePath && api()?.writeTags)) noFile++;
        if (target === 'files' && t.nativePath && api()?.writeTags) {
          const edit: Record<string, unknown> = {};
          for (const k of keys) {
            const v = edits[id][k];
            edit[FILE_KEY[k]] = empty(v) ? null : v;
          }
          if (hasCover) {
            const c = covers[id];
            edit.cover = c ? { mime: c.blob.type || 'image/jpeg', data: await blobToBase64(c.blob) } : null;
          }
          try {
            await api().writeTags(t.nativePath, edit);
            wroteFiles++;
          } catch (e) {
            failed.push(`${t.name}: ${String((e as any)?.message ?? e)}`);
          }
        }

        const upd: Partial<Track> = {};
        for (const k of keys) {
          const v = edits[id][k];
          if (k === 'name') upd.name = empty(v) ? t.name : String(v);
          else if (k === 'artist') upd.artist = empty(v) ? 'Unknown Artist' : String(v);
          else if (k === 'album') upd.album = empty(v) ? 'Unknown Album' : String(v);
          else if (k === 'genre') upd.genre = empty(v) ? 'Unknown Genre' : String(v);
          else if (k === 'explicit') upd.explicit = typeof v === 'boolean' ? v : undefined;
          else if (NUM_KEYS.includes(k)) (upd as any)[k] = empty(v) ? undefined : Number(v);
          else (upd as any)[k] = empty(v) ? undefined : String(v);
        }
        if (keys.length) await updateTrackDetails(id, upd);
        if (hasCover) {
          const blob = covers[id]?.blob ?? null;
          coverGroups.set(blob, [...(coverGroups.get(blob) ?? []), id]);
        }
        saved++;
      }
      for (const [blob, group] of coverGroups) await setTrackCover(group, blob);
      setEdits({});
      setCovers({});
      if (failed.length) {
        setResult(`Saved ${saved} in BRUTAL, but ${failed.length} file${failed.length === 1 ? '' : 's'} couldn't be written: ${failed[0]}${failed.length > 1 ? ' …' : ''}`);
      } else {
        const songs = `${saved} ${saved === 1 ? 'song' : 'songs'}`;
        setResult(
          target === 'brutal'
            ? `Saved ${songs} in BRUTAL.`
            : noFile === saved
              ? `Saved ${songs} in BRUTAL (no music file on disk to write to).`
              : `Saved ${songs}: ${wroteFiles} ${wroteFiles === 1 ? 'file' : 'files'} written${noFile ? `, ${noFile} with no file on disk saved in BRUTAL only` : ''}.`
        );
      }
    } finally {
      setSaving(false);
    }
  };

  // Escape closes; with unsaved changes it asks for a second press.
  const [confirmClose, setConfirmClose] = React.useState(false);
  const closeRef = React.useRef(() => {});
  closeRef.current = () => {
    if (dirty && !confirmClose) setConfirmClose(true);
    else onClose();
  };
  React.useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeRef.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const explicitState = fieldState('explicit');
  const single = active !== 'all' ? byId.get(active) : undefined;

  return (
    <div className="fixed inset-0 z-[9000] flex items-center justify-center p-4 bg-brutal-black/70 pointer-events-auto" onClick={() => closeRef.current()}>
      <div
        role="dialog"
        aria-label="Edit tags"
        onClick={(e: React.MouseEvent) => e.stopPropagation()}
        onPaste={onPasteCover}
        className="w-[min(1000px,96vw)] h-[min(640px,92vh)] flex flex-col bg-brutal-black border-[3px] border-brutal-white shadow-[8px_8px_0_0_rgba(0,0,0,0.85)] text-brutal-white"
      >
        <div className="shrink-0 flex items-center gap-2 px-3 py-1.5 bg-brutal-white text-brutal-black border-b-[3px] border-brutal-black">
          <Tag size={14} />
          <span className="text-xs font-medium tracking-[0.08em] truncate">
            EDIT TAGS · {multi ? `${tracks.length} SONGS` : tracks[0]?.name}
          </span>
          <span className="flex-1" />
          <button type="button" onClick={() => closeRef.current()} aria-label="Close" className="p-0.5 hover:bg-brutal-black hover:text-brutal-white">
            <X size={14} />
          </button>
        </div>

        <div className="flex-1 min-h-0 flex">
          {multi && (
            <div className="w-44 shrink-0 border-r border-brutal-white/15 overflow-y-auto custom-scrollbar text-[11px]">
              <p className="px-3 pt-2.5 pb-1.5 text-[10px] tracking-[0.14em] text-brutal-white/50">EDITING</p>
              {[{ id: 'all', label: `ALL ${tracks.length} SONGS` }, ...tracks.map((t) => ({ id: t.id, label: t.name }))].map((r) => {
                const t = byId.get(r.id);
                const gaps = t && (!t.coverUrl || !t.genre || isPlaceholderTitle(t.name) || t.album === 'Unknown Album');
                const edited = r.id === 'all' ? dirty : (Object.keys(LABEL) as Key[]).some((k) => changed(r.id, k)) || r.id in covers;
                return (
                  <button
                    key={r.id}
                    type="button"
                    onClick={() => setActive(r.id)}
                    className={`w-full text-left flex items-center gap-2 px-3 py-1.5 border-l-[3px] ${
                      active === r.id ? 'border-brutal-white bg-brutal-white/8' : 'border-transparent hover:bg-brutal-white/5'
                    }`}
                  >
                    <span className={`w-1.5 h-1.5 shrink-0 ${r.id === 'all' ? 'bg-transparent' : gaps ? 'bg-[#C1272D]' : 'bg-brutal-white/30'}`} />
                    <span className={`truncate ${r.id === 'all' ? 'font-medium' : ''}`}>{r.label}</span>
                    {edited && <span className="ml-auto text-[9px] text-[#C1272D]">●</span>}
                  </button>
                );
              })}
              <p className="px-3 py-2 text-[10px] text-brutal-white/40 leading-snug">Red dot: missing tags. ● edited, not saved.</p>
            </div>
          )}

          {/* Fields */}
          <div className="flex-1 min-w-0 overflow-y-auto custom-scrollbar p-4">
            <div className="flex gap-4">
              <div className="shrink-0 w-32">
                <div
                  className="w-32 h-32 border-2 border-brutal-white bg-brutal-white/5 overflow-hidden flex items-center justify-center relative cursor-pointer"
                  onClick={() => coverInput.current?.click()}
                  onDragOver={(e: React.DragEvent) => e.preventDefault()}
                  onDrop={(e: React.DragEvent) => {
                    e.preventDefault();
                    const f = [...e.dataTransfer.files].find((x) => x.type.startsWith('image/'));
                    if (f) setCover(f);
                  }}
                  title="Click, drop an image, or paste one (Ctrl+V)"
                >
                  {coverShown && coverShown !== 'mixed' ? (
                    <img src={coverShown} alt="" className="w-full h-full object-cover" />
                  ) : coverShown === 'mixed' ? (
                    <span className="text-[10px] text-brutal-white/50 italic">different covers</span>
                  ) : (
                    <Music size={28} className="opacity-25" />
                  )}
                  <span className="absolute inset-x-0 bottom-0 bg-black/75 text-[9px] tracking-[0.1em] text-center py-0.5">DROP · PASTE · CLICK</span>
                </div>
                <input
                  ref={coverInput}
                  type="file"
                  accept="image/*"
                  className="hidden"
                  onChange={(e: { target: HTMLInputElement }) => {
                    const f = e.target.files?.[0];
                    if (f) setCover(f);
                    e.target.value = '';
                  }}
                />
                <div className="flex gap-1 mt-1.5">
                  <button type="button" className="set-btn flex-1 justify-center" onClick={() => coverInput.current?.click()}>
                    <ImagePlus size={11} />
                  </button>
                  <button type="button" className="set-btn flex-1 justify-center" onClick={() => setCover(null)} title="Remove the cover">
                    <Trash2 size={11} />
                  </button>
                </div>
              </div>
              <div className="flex-1 min-w-0 grid grid-cols-2 gap-x-3 gap-y-2 content-start">
                {field('name', true)}
                {field('artist')}
                {field('albumArtist')}
                {field('album', true)}
                <div className="col-span-2 grid grid-cols-4 gap-3">
                  {field('year')}
                  {field('trackNo')}
                  {field('trackTotal')}
                  {field('discNo')}
                </div>
                {field('genre')}
                {field('composer')}
              </div>
            </div>

            <div className="mt-4 flex flex-wrap items-center gap-3">
              <span className="text-[9px] tracking-[0.12em] text-brutal-white/50">RATING</span>
              <div className="flex border border-brutal-white/35 text-[10px] tracking-[0.08em]">
                {([['CLEAN', false], ['EXPLICIT', true], ['UNMARKED', null]] as const).map(([label, v]) => {
                  const on = !explicitState.mixed && (v === null ? empty(explicitState.value) : explicitState.value === v);
                  return (
                    <button
                      key={label}
                      type="button"
                      onClick={() => setField('explicit', v)}
                      className={`px-2 py-1 ${on ? 'bg-brutal-white text-brutal-black' : 'hover:bg-brutal-white/10'}`}
                    >
                      {label}
                    </button>
                  );
                })}
              </div>
              {explicitState.mixed && <span className="text-[10px] italic text-brutal-white/40">mixed</span>}
            </div>

            {single && (
              <label className="block mt-4">
                <span className="block text-[9px] tracking-[0.12em] text-brutal-white/50 mb-0.5">
                  LYRICS {single.syncedLyrics?.length ? <span className="normal-case tracking-normal">(synced lyrics are kept separately)</span> : null}
                </span>
                <textarea
                  value={String(current(single.id, 'lyrics') ?? '')}
                  onChange={(e: { target: { value: string } }) => setField('lyrics', e.target.value, [single.id])}
                  rows={5}
                  className={`w-full resize-y bg-brutal-black border px-2 py-1.5 text-[12px] leading-relaxed text-brutal-white focus:outline-none ${
                    changed(single.id, 'lyrics') ? 'border-[#C1272D]' : 'border-brutal-white/35 focus:border-brutal-white'
                  }`}
                />
              </label>
            )}
            {single?.nativePath && (
              <p className="mt-3 text-[10px] text-brutal-white/35 font-code truncate" title={single.nativePath}>{single.nativePath}</p>
            )}
          </div>

          {/* Auto-fetch */}
          <div className="w-64 shrink-0 border-l border-brutal-white/15 flex flex-col min-h-0">
            <div className="shrink-0 flex items-center justify-between px-3 pt-2.5 pb-2">
              <span className="text-[10px] tracking-[0.14em] text-brutal-white/50">AUTO-FETCH {albumMode ? '· ALBUM' : ''}</span>
              <button type="button" className="set-btn" onClick={runFetch} disabled={fetching}>
                {fetching ? <Loader2 size={11} className="animate-spin" /> : <Search size={11} />} {matches ? 'AGAIN' : 'FIND'}
              </button>
            </div>
            <div className="flex-1 min-h-0 overflow-y-auto custom-scrollbar">
              {!matches && !fetching && !fetchErr && (
                <p className="px-3 text-[11px] text-brutal-white/45 leading-relaxed">
                  {albumMode
                    ? 'Finds the album on iTunes and Deezer and matches its tracklist to these songs, even ones named "Track 01".'
                    : 'Looks the song up on iTunes and Deezer. You pick what to take.'}
                </p>
              )}
              {fetching && <p className="px-3 text-[11px] text-brutal-white/50 flex items-center gap-2"><Loader2 size={12} className="animate-spin" /> Looking it up…</p>}
              {fetchErr && <p className="px-3 text-[11px] text-[#ff6b6b] leading-snug">{fetchErr}</p>}
              {matches?.slice(0, 4).map((m, i) => (
                <button
                  key={`${m.source}-${i}`}
                  type="button"
                  onClick={() => setPick(i)}
                  className={`mx-3 mb-1.5 w-[calc(100%-1.5rem)] text-left flex gap-2 p-1.5 border ${i === pick ? 'border-brutal-white bg-brutal-white/8' : 'border-brutal-white/25 hover:border-brutal-white/60'}`}
                >
                  <span className="w-9 h-9 shrink-0 bg-brutal-white/10 overflow-hidden">
                    {m.coverUrl && <img src={m.coverUrl.replace(/1000x1000/, '100x100')} alt="" className="w-full h-full object-cover" referrerPolicy="no-referrer" />}
                  </span>
                  <span className="min-w-0">
                    <span className="block text-[11px] font-medium truncate">{albumMode ? m.album : m.title}</span>
                    <span className="block text-[10px] text-brutal-white/50 truncate">
                      {[m.artist, m.year, albumMode ? (m.trackTotal ? `${m.trackTotal} tracks` : '') : m.album].filter(Boolean).join(' · ')}
                    </span>
                    <span className="block text-[9px] text-brutal-white/35 uppercase tracking-[0.08em]">{m.source} · {Math.round(m.score * 100)}% match</span>
                  </span>
                </button>
              ))}
              {chosen && (
                <div className="px-3 pt-1">
                  {albumMode && !tracklist && <p className="text-[10px] text-brutal-white/45 py-1">Reading the tracklist…</p>}
                  {rows.length === 0 && (!albumMode || tracklist) && <p className="text-[11px] text-brutal-white/45 py-1">Everything already matches.</p>}
                  {rows.map((r) => (
                    <button
                      key={r.key}
                      type="button"
                      onClick={() => setTicks((s) => { const n = new Set(s); n.has(r.key) ? n.delete(r.key) : n.add(r.key); return n; })}
                      className="w-full text-left flex gap-2 py-1.5 border-t border-brutal-white/12 text-[11px]"
                    >
                      <span className={`mt-0.5 w-3 h-3 shrink-0 border border-brutal-white ${ticks.has(r.key) ? 'bg-brutal-white shadow-[2px_2px_0_#C1272D]' : ''}`} />
                      <span className="min-w-0">
                        <span className="block text-[9px] tracking-[0.12em] text-brutal-white/50">{r.label}</span>
                        <span className="block truncate"><s className="text-brutal-white/40">{r.from}</s> → {r.to}</span>
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
            {chosen && rows.length > 0 && (
              <div className="shrink-0 p-3 border-t border-brutal-white/15">
                <button type="button" className="set-key w-full justify-center" onClick={applyTicked} disabled={!ticks.size || applying}>
                  {applying ? <Loader2 size={12} className="animate-spin" /> : <Check size={12} />} APPLY TICKED
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="shrink-0 flex flex-wrap items-center gap-3 px-3 py-2.5 border-t-[3px] border-brutal-white">
          <span className="text-[10px] tracking-[0.1em] text-brutal-white/55">SAVE TO</span>
          <div className="flex border border-brutal-white/35 text-[10px] tracking-[0.08em]">
            {([['files', 'THE MUSIC FILES'], ['brutal', 'BRUTAL ONLY']] as const).map(([v, label]) => (
              <button key={v} type="button" onClick={() => setTarget(v)} className={`px-2 py-1 ${target === v ? 'bg-brutal-white text-brutal-black' : 'hover:bg-brutal-white/10'}`}>
                {label}
              </button>
            ))}
          </div>
          <span className="flex-1 min-w-0 text-[11px] text-brutal-white/55 truncate" title={result ?? undefined}>
            {confirmClose ? 'Unsaved changes. Press Esc again to throw them away.' : result ?? (dirty ? `${changeCount} ${changeCount === 1 ? 'change' : 'changes'}, not saved yet` : 'No changes')}
          </span>
          <button type="button" className="set-btn" disabled={!dirty || saving} onClick={() => { setEdits({}); setCovers({}); setConfirmClose(false); }}>
            UNDO
          </button>
          <button type="button" className="set-key" disabled={!dirty || saving} onClick={save}>
            {saving ? <Loader2 size={12} className="animate-spin" /> : null} SAVE {multi ? `${ids.filter((id) => (Object.keys(LABEL) as Key[]).some((k) => changed(id, k)) || id in covers).length} SONGS` : ''}
          </button>
        </div>
      </div>
    </div>
  );
};
