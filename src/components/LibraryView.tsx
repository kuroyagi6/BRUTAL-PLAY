import React from 'react';
import { motion } from 'motion/react';
import { Music, Play, Trash2, Disc, User, ListMusic, ChevronLeft, Zap, List, Bookmark, Plus, Unplug, Pin, PinOff } from 'lucide-react';
import type { Track, Playlist } from '../types';
import { formatTime } from '../utils/format';
import { useI18n } from '../i18n/LanguageContext';
import { sortTracks, type LibrarySortMode } from '../library/trackSort';
import { filterByRating, isExplicit, type RatingFilter } from '../library/explicit';
import { RatingBadge } from './RatingBadge';
import { usePlayer } from '../player/PlayerContext';
import { ShieldAlert, Tag } from 'lucide-react';
import { openTagEditor } from '../tags/tagEditorStore';
import { ArtistPage } from './ArtistPage';
import { useOnlineArtist } from '../hooks/useOnlineArtist';
import { useArtistImages } from '../hooks/useArtistImages';
import { normalizeArtist, splitArtists } from '../utils/artistCredits';
import { useCoverThumbs } from '../hooks/useCoverThumbs';
import { useElementWidth } from '../hooks/useElementWidth';
import { LibraryControls } from './LibraryControls';

export type View = 'songs' | 'albums' | 'artists' | 'genres' | 'playlists' | 'album-detail' | 'artist-detail' | 'genre-detail' | 'playlist-detail' | 'folder-detail';
/** Row look shared by every list in the library: hairline-divided rows, no
 *  per-row boxes or shadows. Only the playing row is filled with the accent. */
const rowClass = (current: boolean, offline = false) =>
  `cursor-pointer flex items-center gap-3 group border-b border-brutal-white/[0.07] transition-colors ${
    offline ? 'opacity-45 ' : ''
  }${current ? 'bg-brutal-neon text-[var(--brutal-on-accent)]' : 'hover:bg-brutal-white/5'}`;

/** Grid tile frame: a thin line; the playing tile gets a thick accent outline. */
const tileClass = (current = false, offline = false) =>
  `cursor-pointer overflow-hidden aspect-square relative group grid-tile border transition-colors ${
    offline ? 'opacity-40 ' : ''
  }${current ? 'border-brutal-neon outline outline-[3px] outline-brutal-neon' : 'border-brutal-white/15 hover:border-brutal-white'}`;

/** Which field an alphabetical sort groups by, for the giant letter dividers.
 *  Non-alphabetical orders (incoming order, duration) get no dividers. */
function sectionKeyFor(mode: LibrarySortMode): ((t: Track) => string) | null {
  switch (mode) {
    case 'A-Z': case 'Z-A': return (t) => t.name;
    case 'ARTIST': return (t) => t.artist;
    case 'ALBUM': return (t) => t.album;
    default: return null;
  }
}

/** The divider letter for a sort key: its first letter without accents
 *  ("É" → "E"), any other script's letter as-is, and "#" for digits/symbols. */
function sectionLetter(key: string): string {
  const ch = (key || '').trim().normalize('NFD').replace(/[\u0300-\u036f]/g, '').charAt(0).toUpperCase();
  return /\p{L}/u.test(ch) ? ch : '#';
}

/** Poster-style now-playing column beside the ledger. CSS shows it only when
 *  the library is very wide (see .ledger-panel in index.css). */
function NowPlayingPanel() {
  const { currentTrack, progress, duration, isPlaying } = usePlayer();
  const { t } = useI18n();
  const ratio = duration > 0 ? Math.min(1, Math.max(0, progress / duration)) : 0;
  return (
    <aside className="ledger-panel flex-col gap-3 pl-4 ml-2 border-l-[3px] border-brutal-white min-h-0 overflow-hidden">
      <div className="text-[10px] uppercase tracking-[0.15em] text-brutal-white/50 pt-1.5">
        {isPlaying ? t('np.playing') : t('np.paused')}
      </div>
      {currentTrack ? (
        <>
          <div className="w-full aspect-square bg-brutal-white/5 overflow-hidden shrink-0 flex items-center justify-center">
            {currentTrack.coverUrl ? (
              <img src={currentTrack.coverUrl} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" decoding="async" />
            ) : (
              <Disc size={48} className="opacity-20" />
            )}
          </div>
          <p className="font-display text-2xl uppercase leading-[0.95] break-words line-clamp-4">{currentTrack.name}</p>
          <p className="text-sm text-brutal-white/65 -mt-1 line-clamp-2">
            {currentTrack.artist}{currentTrack.album ? ` · ${currentTrack.album}` : ''}
          </p>
          <div className="mt-auto pb-4">
            <div className="h-1 bg-brutal-white/15">
              <div className="h-full bg-brutal-neon" style={{ width: `${ratio * 100}%` }} />
            </div>
            <div className="flex justify-between font-mono text-[11px] text-brutal-white/50 mt-1.5">
              <span>{formatTime(progress)}</span>
              <span>{duration > 0 ? formatTime(duration) : '-:--'}</span>
            </div>
          </div>
        </>
      ) : (
        <p className="font-display text-xl uppercase text-brutal-white/20 leading-tight">{t('np.none')}</p>
      )}
    </aside>
  );
}

export type LibraryViewMode = 'DEFAULT' | 'COMPACT' | 'TECHNICAL' | 'GRID';
// Re-exported so existing importers (App.tsx) keep their `from './LibraryView'`.
export type { LibrarySortMode };

interface LibraryViewProps {
  view: View;
  setView: (view: View) => void;
  libraryViewMode: LibraryViewMode;
  setLibraryViewMode: (mode: LibraryViewMode) => void;
  librarySortMode: LibrarySortMode;
  setLibrarySortMode: (mode: LibrarySortMode) => void;
  /** Content-rating filter (App-owned & persistent, like the sort mode). */
  ratingFilter: RatingFilter;
  setRatingFilter: (filter: RatingFilter) => void;
  showViewMenu: boolean;
  setShowViewMenu: (show: boolean) => void;
  selectedAlbum: string | null;
  setSelectedAlbum: (album: string) => void;
  selectedArtist: string | null;
  setSelectedArtist: (artist: string) => void;
  selectedGenre: string | null;
  setSelectedGenre: (genre: string) => void;
  selectedPlaylist: string | null;
  setSelectedPlaylist: (id: string) => void;
  selectedFolder: string | null;
  setSelectedFolder: (path: string) => void;
  offlinePaths?: Set<string>;
  onImport?: () => void;
  isMobile?: boolean;
  /**
   * Desktop pins. App owns the list (usePersistentState doesn't sync across
   * hook instances, so re-reading it here would be a second, divergent copy) —
   * these two are the whole interface the library needs.
   */
  isPinned?: (kind: 'album' | 'artist', key: string) => boolean;
  onTogglePin?: (kind: 'album' | 'artist', key: string) => void;
}

export function LibraryView({
  view, setView,
  libraryViewMode, setLibraryViewMode, librarySortMode, setLibrarySortMode, ratingFilter, setRatingFilter, showViewMenu, setShowViewMenu,
  selectedAlbum, setSelectedAlbum, selectedArtist, setSelectedArtist,
  selectedGenre, setSelectedGenre, selectedPlaylist, setSelectedPlaylist,
  selectedFolder, setSelectedFolder, offlinePaths,
  onImport, isMobile = false, isPinned, onTogglePin
}: LibraryViewProps) {
  // Player state (transport, playlists) comes from context; the view/selection/
  // sort UI state stays as props (it's App-owned, not player state).
  const {
    playlist, currentIndex, isPlaying, playTrack, removeTrack,
    userPlaylists, createPlaylist, addTrackToPlaylist, removeTrackFromPlaylist, deletePlaylist,
    repeatMode, updateTrackDetails,
  } = usePlayer();
  const { t } = useI18n();

  // Cached artist photos for the artists browse grid. A read-only Map — the
  // grid never fetches; Settings > FETCH_ARTIST_PHOTOS fills the cache.
  const [onlineArtist] = useOnlineArtist();
  const artistImages = useArtistImages(onlineArtist);

  // Small persistent cover thumbnails (see services/thumbCache.ts) — the views
  // below draw these instead of the full-resolution covers. App.tsx warms the
  // cache shortly after launch, so by the time this window opens most thumbs
  // already exist; on-screen misses jump the queue via the hook.
  const thumbFor = useCoverThumbs();

  // Fallback art for an artist with no photo: a cover from a song where they are
  // the MAIN credit. Taking any song's cover put Akon's album on "Ali B" just
  // because Ali B is featured on it. No own cover -> the tile shows an initial.
  const ownCoverTrack = (artist: string, list: Track[]) => {
    const want = normalizeArtist(artist);
    return list.find(t => t.coverUrl && normalizeArtist(splitArtists(t.artist || '')[0] || '') === want);
  };

  // Parent directory of a native file path (used by the folder-detail view).
  const parentDir = (p: string) => {
    const i = Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/'));
    return i > 0 ? p.slice(0, i) : p;
  };

  // A track is offline when its file is currently unreachable (drive removed).
  const isOffline = (track: Track) =>
    !!offlinePaths && !!track.nativePath && offlinePaths.has(track.nativePath.toLowerCase());
  const [showSortMenu, setShowSortMenu] = React.useState(false);
  const [showRatingMenu, setShowRatingMenu] = React.useState(false);

  // Cycle a track's advisory by hand: unmarked → explicit → clean → unmarked.
  // Persists through the player (updateTrackDetails → dbService), so the sign
  // and the filter agree next launch.
  const cycleRating = (track: Track) => {
    const next = track.explicit === undefined ? true : track.explicit === true ? false : undefined;
    updateTrackDetails(track.id, { explicit: next });
  };

  // How much room this panel actually has. The library lives in a draggable
  // window, so the screen size says nothing about it — measure the panel and
  // let the header controls grow when the window is maximized (or just wide)
  // and collapse back to icons when it isn't. 620px is roughly "wider than the
  // default 380px library window, with room for two labelled buttons".
  const [rootRef, rootWidth] = useElementWidth<HTMLDivElement>();
  const roomy = !isMobile && rootWidth >= 620;


  const isRepeat = repeatMode !== 'none';

  // A single O(n) pass builds every grouping the views need: each track's library
  // index, and the tracks under each album/artist/genre. The render then does map
  // lookups instead of re-scanning the whole library once per group or per row —
  // that per-group `filter` and per-row `findIndex` were O(groups·n) / O(rows·n),
  // the main source of lag on a large library.
  const { indexById, tracksByAlbum, tracksByArtist, tracksByGenre } = React.useMemo(() => {
    const indexById = new Map<string, number>();
    const tracksByAlbum = new Map<string, Track[]>();
    const tracksByArtist = new Map<string, Track[]>();
    const tracksByGenre = new Map<string, Track[]>();
    const push = (m: Map<string, Track[]>, k: string, track: Track) => {
      const arr = m.get(k);
      if (arr) arr.push(track);
      else m.set(k, [track]);
    };
    // Artists are grouped per CREDITED PERSON, not per raw tag: "Don Toliver;
    // SZA" files the track under both Don Toliver and SZA instead of creating a
    // third "Don Toliver; SZA" artist. Spellings collapse through
    // normalizeArtist ("Lil Wayne" / "Lil' Wayne"); the first one seen is shown.
    const artistDisplay = new Map<string, string>();
    playlist.forEach((track, i) => {
      indexById.set(track.id, i);
      push(tracksByAlbum, track.album, track);
      const names = splitArtists(track.artist || '');
      for (const name of names.length ? names : [track.artist || '']) {
        const norm = normalizeArtist(name) || name;
        let display = artistDisplay.get(norm);
        if (!display) { display = name; artistDisplay.set(norm, name); }
        push(tracksByArtist, display, track);
      }
      push(tracksByGenre, track.genre || 'Unknown Genre', track);
    });
    return { indexById, tracksByAlbum, tracksByArtist, tracksByGenre };
  }, [playlist]);

  // Map insertion order is first-appearance order — the same order the old
  // `new Set(playlist.map(...))` produced, so DEFAULT sort is unchanged.
  const sortKeys = (keys: string[]) => {
    if (librarySortMode === 'A-Z') return [...keys].sort((a, b) => a.localeCompare(b));
    if (librarySortMode === 'Z-A') return [...keys].sort((a, b) => b.localeCompare(a));
    return keys;
  };
  const albums = React.useMemo(
    () => sortKeys([...tracksByAlbum.keys()]),
    [tracksByAlbum, librarySortMode]
  );
  const artists = React.useMemo(
    () => sortKeys([...tracksByArtist.keys()]),
    [tracksByArtist, librarySortMode]
  );
  const genres = React.useMemo(
    () => sortKeys([...tracksByGenre.keys()]),
    [tracksByGenre, librarySortMode]
  );

  const filteredTracks = React.useMemo(() => {
    let tracks = playlist;
    if (view === 'album-detail' && selectedAlbum) {
      tracks = playlist.filter(t => t.album === selectedAlbum);
    } else if (view === 'artist-detail' && selectedArtist) {
      tracks = playlist.filter(t => t.artist === selectedArtist);
    } else if (view === 'genre-detail' && selectedGenre) {
      tracks = playlist.filter(t => (t.genre || 'Unknown Genre') === selectedGenre);
    } else if (view === 'folder-detail' && selectedFolder) {
      tracks = playlist.filter(t => t.nativePath && parentDir(t.nativePath) === selectedFolder);
    } else if (view === 'playlist-detail' && selectedPlaylist) {
      const p = userPlaylists.find(pl => pl.id === selectedPlaylist);
      if (p) {
        tracks = playlist.filter(t => p.trackIds.includes(t.id));
      } else {
        tracks = [];
      }
    }
    
    return sortTracks(filterByRating(tracks, ratingFilter), librarySortMode);
  }, [playlist, view, selectedAlbum, selectedArtist, selectedGenre, selectedPlaylist, selectedFolder, userPlaylists, librarySortMode, ratingFilter]);

  const renderPlaylistHeader = () => {
    if (view === 'album-detail' || view === 'artist-detail' || view === 'genre-detail' || view === 'playlist-detail' || view === 'folder-detail') {
      let titleText = '';
      let backView: View = 'albums';
      if (view === 'album-detail') { titleText = selectedAlbum || ''; backView = 'albums'; }
      if (view === 'artist-detail') { titleText = selectedArtist || ''; backView = 'artists'; }
      if (view === 'genre-detail') { titleText = selectedGenre || ''; backView = 'genres'; }
      if (view === 'folder-detail') {
        const p = selectedFolder || '';
        const i = Math.max(p.lastIndexOf('\\'), p.lastIndexOf('/'));
        titleText = (i >= 0 ? p.slice(i + 1) : p) || p;
        backView = 'songs';
      }
      if (view === 'playlist-detail') {
        const p = userPlaylists.find(pl => pl.id === selectedPlaylist);
        titleText = p ? p.name : '';
        backView = 'playlists';
      }

      // Pin the album to the desktop as a wirable icon. The artist page has its
      // own PIN button in its hero; this covers album-detail, whose header is
      // the only chrome it has.
      const pinnable = view === 'album-detail' && !!titleText && !!onTogglePin;
      const albumPinned = pinnable && !!isPinned?.('album', titleText);

      return (
        <div className="flex items-center justify-between mb-4 relative">
          <div className="flex items-center gap-4">
            <button onClick={() => setView(backView)} className="p-1.5 border border-brutal-white/25 hover:border-brutal-white transition-colors">
              <ChevronLeft size={18} />
            </button>
            <h3 className={`text-xl font-display uppercase text-brutal-white truncate ${roomy ? 'max-w-[420px]' : 'max-w-[150px]'}`}>
              {titleText}
            </h3>
            <span className="font-mono text-xs text-brutal-white/45 shrink-0">{filteredTracks.length}</span>
            {filteredTracks.length > 0 && (
              <button
                onClick={() => openTagEditor(filteredTracks.map((tr) => tr.id))}
                title={`Edit the tags of these ${filteredTracks.length} songs together`}
                className="p-1 flex items-center justify-center border border-brutal-white/25 hover:border-brutal-white transition-colors"
              >
                <Tag size={14} />
              </button>
            )}
            {pinnable && (
              <button
                onClick={() => onTogglePin?.('album', titleText)}
                title={albumPinned ? 'Remove this album from the desktop' : 'Pin this album to the desktop as a wirable icon'}
                className={`p-1 flex items-center justify-center border transition-colors ${
                  albumPinned
                    ? 'bg-brutal-white text-brutal-black border-brutal-white'
                    : 'border-brutal-white/25 hover:border-brutal-white'
                }`}
              >
                {albumPinned ? <PinOff size={14} /> : <Pin size={14} />}
              </button>
            )}
          </div>
          {/* The artist page is one designed layout, not a browse list, so it
              ignores the view modes — hide the control there rather than
              leave a button that visibly does nothing. SORT still applies. */}
          <LibraryControls
              roomy={roomy}
              hideView={view === 'artist-detail'}
              libraryViewMode={libraryViewMode}
              setLibraryViewMode={setLibraryViewMode}
              librarySortMode={librarySortMode}
              setLibrarySortMode={setLibrarySortMode}
              ratingFilter={ratingFilter}
              setRatingFilter={setRatingFilter}
              showViewMenu={showViewMenu}
              setShowViewMenu={setShowViewMenu}
              showSortMenu={showSortMenu}
              setShowSortMenu={setShowSortMenu}
              showRatingMenu={showRatingMenu}
              setShowRatingMenu={setShowRatingMenu}
            />
        </div>
      );
    }
    return (
      <div className="flex items-center justify-between mb-4 relative">
        <div className="flex items-baseline gap-3 min-w-0">
          <h3 className="text-2xl font-display uppercase text-brutal-white truncate">
            {view === 'songs' ? t('lib.allSongs') : view === 'albums' ? t('lib.albums') : view === 'artists' ? t('lib.artists') : view === 'genres' ? t('lib.genres') : t('lib.playlists')}
          </h3>
          <span className="font-mono text-xs text-brutal-white/45 shrink-0">
            {view === 'songs' ? playlist.length : view === 'albums' ? albums.length : view === 'artists' ? artists.length : view === 'genres' ? genres.length : userPlaylists.length}
          </span>
        </div>
          <LibraryControls
            roomy={roomy}
            libraryViewMode={libraryViewMode}
            setLibraryViewMode={setLibraryViewMode}
            librarySortMode={librarySortMode}
            setLibrarySortMode={setLibrarySortMode}
            ratingFilter={ratingFilter}
            setRatingFilter={setRatingFilter}
            showViewMenu={showViewMenu}
            setShowViewMenu={setShowViewMenu}
            showSortMenu={showSortMenu}
            setShowSortMenu={setShowSortMenu}
            showRatingMenu={showRatingMenu}
            setShowRatingMenu={setShowRatingMenu}
          />
      </div>
    );
  };

  const renderMainContent = () => {
    if (view === 'albums') {
      if (libraryViewMode === 'GRID') {
        return (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(168px,calc(50%-8px)),1fr))] auto-rows-max gap-5 overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
            {albums.map((album) => {
              const albumTracks = (tracksByAlbum.get(album) ?? []);
              const firstCover = thumbFor(albumTracks.find(t => t.coverUrl));
              return (
                <div
                  key={album}
                  onClick={() => {
                    setSelectedAlbum(album);
                    setView('album-detail');
                  }}
                  className={tileClass()}
                >
                  {firstCover ? (
                    <img src={firstCover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <div className="w-full h-full flex items-center justify-center bg-brutal-white/5">
                      <Disc size={32} className="opacity-20" />
                    </div>
                  )}
                  <div className="absolute bottom-0 left-0 right-0 bg-brutal-black/85 px-2 py-1.5">
                    <p className="text-xs font-medium truncate text-brutal-white">
                      {album}
                    </p>
                  </div>
                </div>
              );
            })}
          </div>
        );
      }

      return (
        <div className="cv-list overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
          {albums.map((album) => {
            const albumTracks = (tracksByAlbum.get(album) ?? []);
            const firstCover = thumbFor(albumTracks.find(t => t.coverUrl));

            if (libraryViewMode === 'COMPACT') {
              return (
                <div
                  key={album}
                  onClick={() => {
                    setSelectedAlbum(album);
                    setView('album-detail');
                  }}
                  className={`${rowClass(false)} px-2 py-1.5 justify-between`}
                >
                  <p className="truncate text-sm flex-1">{album}</p>
                  <span className="font-mono text-xs opacity-50">{albumTracks.length} {t('u.trk')}</span>
                </div>
              );
            }

            if (libraryViewMode === 'TECHNICAL') {
              return (
                <div
                  key={album}
                  onClick={() => {
                    setSelectedAlbum(album);
                    setView('album-detail');
                  }}
                  className={`${rowClass(false)} px-2 py-1.5 text-xs !flex-col !items-stretch !gap-0.5`}
                >
                  <div className="flex justify-between items-center">
                    <span className="font-bold truncate">{(album as string).toUpperCase()}</span>
                    <span className="opacity-60">{albumTracks.length} {t('u.tracks')}</span>
                  </div>
                  <div className="flex gap-3 opacity-40 group-hover:opacity-100 transition-opacity mt-1">
                    <span>{t('lbl.artist')}: {albumTracks[0]?.artist?.toUpperCase() || t('unknown')}</span>
                  </div>
                </div>
              );
            }

            return (
              <div
                key={album}
                onClick={() => {
                  setSelectedAlbum(album);
                  setView('album-detail');
                }}
                className={`${rowClass(false)} px-2 py-1.5`}
              >
                <div className="w-9 h-9 flex items-center justify-center bg-brutal-white/5 overflow-hidden flex-shrink-0">
                  {firstCover ? (
                    <img src={firstCover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <Disc size={24} className="opacity-20" />
                  )}
                </div>
                <div className="flex-1 min-w-0">
                  <p className="truncate text-sm leading-tight">
                    {album}
                  </p>
                  <p className="truncate text-xs opacity-60 mt-0.5">
                    {albumTracks.length} {t('u.tracks')} · {albumTracks[0]?.artist}
                  </p>
                </div>
              </div>
            );
          })}
        </div>
      );
    }

    if (view === 'artists') {
      if (libraryViewMode === 'GRID') {
        return (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(168px,calc(50%-8px)),1fr))] auto-rows-max gap-5 overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
            {artists.map((artist) => {
              const artistTracks = (tracksByArtist.get(artist) ?? []);
              // A real artist photo if one is cached, else fall back to album art
              // from their tracks — the grid still looks right offline. Thumb
              // size on purpose: the full-size photo (~1000px) made the browse
              // grid fetch+decode one XL image per tile, which is the scroll lag.
              const firstCover =
                artistImages.get(artist) ?? thumbFor(ownCoverTrack(artist, artistTracks));
              return (
                <div
                  key={artist}
                  onClick={() => {
                    setSelectedArtist(artist);
                    setView('artist-detail');
                  }}
                  className={tileClass()}
                >
                  {firstCover ? (
                    <img src={firstCover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <div className="w-full h-full flex items-center justify-center bg-brutal-white/5">
                      <User size={32} className="opacity-20" />
                    </div>
                  )}
                  <div className="absolute bottom-0 left-0 right-0 bg-brutal-black/85 px-2 py-1.5">
                    <p className="text-xs font-medium truncate text-brutal-white">
                      {artist}
                    </p>
                  </div>
                </div>
              );
            })}
          </div>
        );
      }

      // DEFAULT: a wall of round artist photos. A full-width row per artist left
      // most of a wide window empty and made the photo a 36px speck; a wrapping
      // grid fills the width and gives every face real size.
      if (libraryViewMode === 'DEFAULT') {
        return (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(124px,calc(50%-12px)),1fr))] auto-rows-max gap-x-7 gap-y-8 overflow-y-auto pr-3 h-full custom-scrollbar pb-6 pt-2 px-1">
            {artists.map((artist) => {
              const artistTracks = (tracksByArtist.get(artist) ?? []);
              const firstCover =
                artistImages.get(artist) ?? thumbFor(ownCoverTrack(artist, artistTracks));
              const albumCount = new Set(artistTracks.map(t => t.album)).size;
              return (
                <button
                  key={artist}
                  type="button"
                  onClick={() => {
                    setSelectedArtist(artist);
                    setView('artist-detail');
                  }}
                  className="group flex flex-col items-center text-center min-w-0 cursor-pointer"
                >
                  <div className="w-full max-w-[132px] aspect-square rounded-full overflow-hidden bg-brutal-white/[0.06] ring-1 ring-brutal-white/10 group-hover:ring-brutal-white/60 transition-shadow flex items-center justify-center">
                    {firstCover ? (
                      <img src={firstCover} className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-300" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                    ) : (
                      <span className="text-3xl font-bold opacity-30 select-none">{(artist.trim()[0] || '?').toUpperCase()}</span>
                    )}
                  </div>
                  <p className="mt-2 w-full truncate text-sm font-medium leading-tight">{artist}</p>
                  <p className="w-full truncate text-[11px] opacity-50 mt-0.5">
                    {artistTracks.length} {t('u.tracks')} · {albumCount} {t('u.albums')}
                  </p>
                </button>
              );
            })}
          </div>
        );
      }

      return (
        <div className="cv-list overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
          {artists.map((artist) => {
            const artistTracks = (tracksByArtist.get(artist) ?? []);
            // Cached artist photo first, album art as the offline fallback.
            const firstCover =
              artistImages.get(artist) ?? thumbFor(ownCoverTrack(artist, artistTracks));

            if (libraryViewMode === 'COMPACT') {
              return (
                <div
                  key={artist}
                  onClick={() => {
                    setSelectedArtist(artist);
                    setView('artist-detail');
                  }}
                  className={`${rowClass(false)} px-2 py-1.5 justify-between`}
                >
                  <p className="truncate text-sm flex-1">{artist}</p>
                  <span className="font-mono text-xs opacity-50">{artistTracks.length} {t('u.rel')}</span>
                </div>
              );
            }

            if (libraryViewMode === 'TECHNICAL') {
              return (
                <div
                  key={artist}
                  onClick={() => {
                    setSelectedArtist(artist);
                    setView('artist-detail');
                  }}
                  className={`${rowClass(false)} px-2 py-1.5 text-xs !flex-col !items-stretch !gap-0.5`}
                >
                  <div className="flex justify-between items-center">
                    <span className="font-bold truncate">{(artist as string).toUpperCase()}</span>
                    <span className="opacity-60">{artistTracks.length} {t('u.releases')}</span>
                  </div>
                  <div className="flex gap-3 opacity-40 group-hover:opacity-100 transition-opacity mt-1">
                    <span>{t('u.albums')}: {Array.from(new Set(artistTracks.map(t => t.album))).length}</span>
                  </div>
                </div>
              );
            }

            return (
              <div
                key={artist}
                onClick={() => {
                  setSelectedArtist(artist);
                  setView('artist-detail');
                }}
                className={`${rowClass(false)} px-2 py-1.5`}
              >
                <div className="w-9 h-9 flex items-center justify-center bg-brutal-white/5 overflow-hidden flex-shrink-0">
                  {firstCover ? (
                    <img src={firstCover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <User size={24} className="opacity-20" />
                  )}
                </div>
                <div className="flex-1 min-w-0">
                  <p className="truncate text-sm leading-tight">
                    {artist}
                  </p>
                  <p className="truncate text-xs opacity-60 mt-0.5">
                    {artistTracks.length} {t('u.releases')} · {Array.from(new Set(artistTracks.map(t => t.album))).length} {t('u.albums')}
                  </p>
                </div>
              </div>
            );
          })}
        </div>
      );
    }

    if (view === 'genres') {
      if (libraryViewMode === 'GRID') {
        return (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(168px,calc(50%-8px)),1fr))] auto-rows-max gap-5 overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
            {genres.map((genre) => {
              const genreTracks = (tracksByGenre.get(genre) ?? []);
              const firstCover = thumbFor(genreTracks.find(t => t.coverUrl));
              return (
                <div
                  key={genre}
                  onClick={() => {
                    setSelectedGenre(genre);
                    setView('genre-detail');
                  }}
                  className={tileClass()}
                >
                  {firstCover ? (
                    <img src={firstCover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <div className="w-full h-full flex items-center justify-center bg-brutal-white/5">
                      <Bookmark size={32} className="opacity-20" />
                    </div>
                  )}
                  <div className="absolute bottom-0 left-0 right-0 bg-brutal-black/85 px-2 py-1.5">
                    <p className="text-xs font-medium truncate text-brutal-white">
                      {genre}
                    </p>
                  </div>
                </div>
              );
            })}
          </div>
        );
      }

      return (
        <div className="cv-list overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
          {genres.map((genre) => {
            const genreTracks = (tracksByGenre.get(genre) ?? []);
            const firstCover = thumbFor(genreTracks.find(t => t.coverUrl));

            if (libraryViewMode === 'COMPACT') {
              return (
                <div
                  key={genre}
                  onClick={() => {
                    setSelectedGenre(genre);
                    setView('genre-detail');
                  }}
                  className={`${rowClass(false)} px-2 py-1.5 justify-between`}
                >
                  <p className="truncate text-sm flex-1">{genre}</p>
                  <span className="font-mono text-xs opacity-50">{genreTracks.length} {t('u.trk')}</span>
                </div>
              );
            }

            if (libraryViewMode === 'TECHNICAL') {
              return (
                <div
                  key={genre}
                  onClick={() => {
                    setSelectedGenre(genre);
                    setView('genre-detail');
                  }}
                  className={`${rowClass(false)} px-2 py-1.5 text-xs !flex-col !items-stretch !gap-0.5`}
                >
                  <div className="flex justify-between items-center">
                    <span className="font-bold truncate">{(genre as string).toUpperCase()}</span>
                    <span className="opacity-60">{genreTracks.length} {t('u.tracks')}</span>
                  </div>
                </div>
              );
            }

            return (
              <div
                key={genre}
                onClick={() => {
                  setSelectedGenre(genre);
                  setView('genre-detail');
                }}
                className={`${rowClass(false)} px-2 py-1.5`}
              >
                <div className="w-9 h-9 flex items-center justify-center bg-brutal-white/5 overflow-hidden flex-shrink-0">
                  {firstCover ? (
                    <img src={firstCover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <Bookmark size={24} className="opacity-20" />
                  )}
                </div>
                <div className="flex-1 min-w-0">
                  <p className="truncate text-sm leading-tight">
                    {genre}
                  </p>
                  <p className="truncate text-xs opacity-60 mt-0.5">
                    {genreTracks.length} {t('u.tracks')}
                  </p>
                </div>
              </div>
            );
          })}
        </div>
      );
    }

    if (view === 'playlists') {
      return (
        <div className="space-y-4 overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
          <div className="p-3 border border-brutal-white/15">
             <form onSubmit={async (e) => {
               e.preventDefault();
               const val = (e.target as any).elements.pname.value;
               if (val) {
                 await createPlaylist(val);
                 (e.target as any).reset();
               }
             }} className="flex gap-2">
               <input name="pname" type="text" placeholder={t('pl.newName')} className="brutal-input flex-1 text-xs" />
               <button type="submit" className="px-2.5 border border-brutal-white/40 hover:bg-brutal-white hover:text-brutal-black transition-colors"><Plus size={16} /></button>
             </form>
          </div>
          <div>
            {userPlaylists.map(p => {
               return (
                 <div
                   key={p.id}
                   onClick={() => { setSelectedPlaylist(p.id); setView('playlist-detail'); }}
                   className={`${rowClass(false)} px-2 py-1.5 justify-between`}
                 >
                   <div className="flex items-center gap-4 flex-1">
                     <div className="w-9 h-9 flex items-center justify-center bg-brutal-white/5 overflow-hidden flex-shrink-0">
                       <List size={24} className="opacity-20" />
                     </div>
                     <div className="flex-1 min-w-0">
                       <p className="truncate text-sm leading-tight">
                         {p.name}
                       </p>
                       <p className="truncate text-xs opacity-60 mt-0.5">
                         {p.trackIds.length} {t('u.tracks')}
                       </p>
                     </div>
                   </div>
                   <button onClick={async (e) => { e.stopPropagation(); await deletePlaylist(p.id); }} className="p-2 opacity-0 group-hover:opacity-100 transition-opacity hover:text-brutal-neon">
                     <Trash2 size={16} />
                   </button>
                 </div>
               );
            })}
          </div>
        </div>
      );
    }

    // The artist page owns its whole layout — hero, stats, albums row, its own
    // tracks AND the features an exact-tag filter used to hide — so it renders
    // INSTEAD of the shared track list, not above it. Everything below is
    // untouched by it.
    if (view === 'artist-detail' && selectedArtist) {
      return (
        <ArtistPage
          artist={selectedArtist}
          tracks={playlist}
          librarySortMode={librarySortMode}
          onSelectAlbum={(album) => {
            setSelectedAlbum(album);
            setView('album-detail');
          }}
          isOffline={isOffline}
          pinned={!!isPinned?.('artist', selectedArtist)}
          onTogglePin={onTogglePin ? () => onTogglePin('artist', selectedArtist) : undefined}
        />
      );
    }

    if (view === 'songs' || view === 'album-detail' || view === 'genre-detail' || view === 'playlist-detail' || view === 'folder-detail') {
      if (libraryViewMode === 'GRID') {
        return (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(min(168px,calc(50%-8px)),1fr))] auto-rows-max gap-5 overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
            {filteredTracks.map((track) => {
              const globalIndex = indexById.get(track.id) ?? -1;
              const offline = isOffline(track);
              const cover = thumbFor(track);
              return (
                <div
                  key={track.id}
                  onClick={() => playTrack(globalIndex, filteredTracks.map(t => t.id))}
                  className={tileClass(currentIndex === globalIndex, offline)}
                >
                  {offline && (
                    <span className="absolute top-1 right-1 z-10 bg-brutal-black border border-red-500 text-red-500 p-0.5" title="OFFLINE">
                      <Unplug size={12} />
                    </span>
                  )}
                  {track.explicit !== undefined && (
                    <RatingBadge track={track} className="absolute top-1 left-1 z-10" />
                  )}
                  {cover ? (
                    <img src={cover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                  ) : (
                    <div className="w-full h-full flex items-center justify-center bg-brutal-white/5">
                      <Music size={32} className="opacity-20" />
                    </div>
                  )}
                  <div className="absolute bottom-0 left-0 right-0 bg-brutal-black/85 px-2 py-1.5">
                    <p className="text-xs font-medium truncate text-brutal-white">
                      {track.name}
                    </p>
                  </div>
                </div>
              );
            })}
          </div>
        );
      }

      // DEFAULT + COMPACT: the ledger. Columns (artist / album / genre) appear
      // as the list gets wider (container queries in index.css), A–Z sorts get
      // giant letter dividers, and very wide windows add the now-playing panel.
      if ((libraryViewMode === 'DEFAULT' || libraryViewMode === 'COMPACT') && filteredTracks.length > 0) {
        const withCover = libraryViewMode === 'DEFAULT';
        const sectionKey = sectionKeyFor(librarySortMode);
        const sectionCounts = new Map<string, number>();
        if (sectionKey) {
          for (const tr of filteredTracks) {
            const l = sectionLetter(sectionKey(tr));
            sectionCounts.set(l, (sectionCounts.get(l) ?? 0) + 1);
          }
        }
        const queueIds = filteredTracks.map(tr => tr.id);
        const rows: React.ReactNode[] = [];
        let lastLetter = '';
        filteredTracks.forEach((track, i) => {
          const globalIndex = indexById.get(track.id) ?? -1;
          const offline = isOffline(track);
          const current = currentIndex === globalIndex;
          if (sectionKey) {
            const letter = sectionLetter(sectionKey(track));
            if (letter !== lastLetter) {
              lastLetter = letter;
              rows.push(
                <div key={`sec-${letter}-${i}`} className="flex items-end gap-3 px-2 pt-5 pb-1 border-b border-brutal-white/25">
                  <span className="font-display text-4xl leading-[0.8]">{letter}</span>
                  <span className="font-mono text-xs text-brutal-white/45 pb-0.5">{sectionCounts.get(letter)} {sectionCounts.get(letter) === 1 ? t('u.track') : t('u.tracks')}</span>
                </div>
              );
            }
          }
          const cover = withCover ? thumbFor(track) : undefined;
          rows.push(
            <div
              key={track.id}
              onClick={() => playTrack(globalIndex, queueIds)}
              onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); openTagEditor([track.id]); }}
              className={`${rowClass(current, offline)} ledger-cols ${withCover ? 'py-1.5' : 'py-1'}`}
            >
              {/* Track number; the playing row shows bouncing bars (or a play
                  mark while paused) in its place. */}
              <span className={`flex justify-end font-mono text-[11px] ${current ? '' : 'opacity-40'}`}>
                {current ? (
                  isPlaying ? (
                    <span className="flex items-end gap-[2px] h-3">
                      <motion.span animate={{ height: [3, 10, 3] }} transition={{ repeat: Infinity, duration: 0.5 }} className="w-[3px] bg-current" />
                      <motion.span animate={{ height: [7, 3, 7] }} transition={{ repeat: Infinity, duration: 0.4 }} className="w-[3px] bg-current" />
                      <motion.span animate={{ height: [3, 9, 3] }} transition={{ repeat: Infinity, duration: 0.6 }} className="w-[3px] bg-current" />
                    </span>
                  ) : (
                    <Play size={11} fill="currentColor" />
                  )
                ) : (
                  globalIndex + 1
                )}
              </span>
              <div className="flex items-center gap-3 min-w-0">
                {withCover && (
                  <div className="w-8 h-8 shrink-0 overflow-hidden bg-brutal-white/5 flex items-center justify-center">
                    {cover ? (
                      <img src={cover} className="w-full h-full object-cover" alt="" referrerPolicy="no-referrer" loading="lazy" decoding="async" />
                    ) : (
                      <Music size={13} className="opacity-30" />
                    )}
                  </div>
                )}
                <div className="flex-1 min-w-0">
                  <p className={`truncate text-sm leading-tight flex items-center gap-2 ${current ? 'font-bold' : ''}`}>
                    <span className="truncate">{track.name}</span>
                    <RatingBadge track={track} />
                  </p>
                  {/* Artist under the title only while the list is too narrow
                      for its own column. */}
                  <p className="lc-inline truncate text-xs opacity-60 mt-0.5">{track.artist}</p>
                </div>
                {offline && (
                  <span className="flex items-center gap-1 font-mono text-[10px] uppercase text-red-500 border border-red-500/60 px-1.5 py-0.5 shrink-0" title="File offline — drive not connected">
                    <Unplug size={12} /> OFFLINE
                  </span>
                )}
                  <div className="flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity">
                    <button
                      onClick={(e) => { e.stopPropagation(); openTagEditor([track.id]); }}
                      className="p-1.5 border border-current/25 hover:border-current transition-colors"
                      title="Edit tags (or right-click the song)"
                    >
                      <Tag size={14} />
                    </button>
                    <button
                      onClick={(e) => { e.stopPropagation(); cycleRating(track); }}
                      className={`p-1.5 border transition-colors ${
                        isExplicit(track)
                          ? 'border-current bg-brutal-white text-brutal-black'
                          : 'border-current/25 hover:border-current'
                      }`}
                      title={t('tip.markRating')}
                    >
                      <ShieldAlert size={14} />
                    </button>
                    {userPlaylists.length > 0 && (
                      <select 
                        className="bg-brutal-black border border-brutal-white/40 text-brutal-white font-mono text-[10px] p-1 w-24 outline-none focus:border-brutal-white"
                        onChange={(e) => { e.stopPropagation(); e.target.value && addTrackToPlaylist(e.target.value, track.id); e.target.value = ""; }}
                        onClick={e => e.stopPropagation()}
                      >
                        <option value="">{t('pl.add')}</option>
                        {userPlaylists.map(p => (
                          <option key={p.id} value={p.id}>{p.name}</option>
                        ))}
                      </select>
                    )}
                    {view === 'playlist-detail' ? (
                      <button 
                        onClick={(e) => {
                          e.stopPropagation();
                          if (selectedPlaylist) removeTrackFromPlaylist(selectedPlaylist, track.id);
                        }}
                        className="p-1.5 hover:bg-brutal-white hover:text-brutal-black transition-colors"
                        title={t('tip.removeFromPlaylist')}
                      >
                        <Trash2 size={14} />
                      </button>
                    ) : (
                      <button 
                        onClick={(e) => {
                          e.stopPropagation();
                          removeTrack(track.id);
                        }}
                        className="p-1.5 hover:bg-brutal-white hover:text-brutal-black transition-colors"
                        title={t('tip.deleteTrack')}
                      >
                        <Trash2 size={14} />
                      </button>
                    )}
                  </div>
              </div>
              <span className="lc-artist truncate text-[13px] opacity-80">{track.artist}</span>
              <span className="lc-album truncate text-[13px] opacity-60">{track.album}</span>
              <span className="lc-genre truncate text-[13px] opacity-50">{track.genre || '—'}</span>
              <span className="font-mono text-xs opacity-60 text-right">{formatTime(track.duration || 0)}</span>
            </div>
          );
        });

        return (
          <div className="ledger-host h-full">
          <div className="ledger-shell h-full">
            <div className="ledger flex flex-col min-h-0">
              <div className="ledger-cols border-b-[3px] border-brutal-white pr-5 py-1.5 text-[10px] uppercase tracking-[0.15em] text-brutal-white/50 shrink-0">
                <span className="text-right">#</span>
                <span>{t('col.title')}</span>
                <span className="lc-artist">{t('col.artist')}</span>
                <span className="lc-album">{t('col.album')}</span>
                <span className="lc-genre">{t('col.genre')}</span>
                <span className="text-right">{t('col.time')}</span>
              </div>
              <div className="cv-list overflow-y-auto pr-2 flex-1 min-h-0 custom-scrollbar pb-4 [scrollbar-gutter:stable]">
                {rows}
              </div>
            </div>
            <NowPlayingPanel />
          </div>
          </div>
        );
      }

      return (
        <div className="cv-list overflow-y-auto pr-2 h-full custom-scrollbar pb-4">
            {filteredTracks.length === 0 ? (
              <motion.div
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                className="text-center py-16 flex flex-col items-center justify-center border border-dashed border-brutal-white/20"
              >
                <div className="w-20 h-20 border-4 border-dashed border-brutal-white/20 flex items-center justify-center mb-6">
                   <Plus className="text-brutal-white/20" size={40} />
                </div>
                <p className="font-display text-2xl uppercase tracking-tighter mb-2">{t('empty.title')}</p>
                <p className="font-mono text-[10px] text-brutal-white/40 uppercase mb-8">{t('empty.sub')}</p>
                <button
                  onClick={() => onImport?.()}
                  className="brutal-btn bg-brutal-neon text-brutal-black hover:bg-brutal-white"
                >
                  {t('empty.cta')}
                </button>
              </motion.div>
            ) : (
              filteredTracks.map((track) => {
                const globalIndex = indexById.get(track.id) ?? -1;
                const offline = isOffline(track);

                if (libraryViewMode === 'TECHNICAL') {
                  return (
                    <div
                      key={track.id}
                      onClick={() => playTrack(globalIndex, filteredTracks.map(t => t.id))}
                      className={`${rowClass(currentIndex === globalIndex, offline)} px-2 py-1.5 text-xs`}
                    >
                      <span className="flex items-center gap-1.5 min-w-0 flex-1">
                        <span className={`truncate text-sm ${currentIndex === globalIndex ? 'font-bold' : ''}`}>{track.name}</span>
                        <RatingBadge track={track} />
                      </span>
                      <span className="font-mono uppercase opacity-55 shrink-0 w-12">{track.codec || '—'}</span>
                      <span className="font-mono opacity-55 shrink-0 w-12 text-right">{track.bitrate ? `${Math.round(track.bitrate / 1000)}k` : '—'}</span>
                      <span className="font-mono opacity-55 shrink-0 w-16 text-right">{track.sampleRate ? `${(track.sampleRate / 1000).toFixed(1)} kHz` : '—'}</span>
                      <span className="font-mono opacity-70 shrink-0 w-10 text-right">{formatTime(track.duration || 0)}</span>
                    </div>
                  );
                }
                return null;
              })
            )}
        </div>
      );
    }

    return null;
  };

  const navPadding = isMobile ? 'py-2.5' : 'py-2';
  const navIconSize = isMobile ? 16 : 14;
  const navTextSize = isMobile ? 'text-sm' : 'text-xs';

  return (
    <div ref={rootRef} className={isMobile ? "brutal-card p-4 h-[500px] lg:h-[750px] flex flex-col" : "flex flex-col h-full p-4"}>
      <nav className="flex gap-5 mb-3 border-b border-brutal-white/12 overflow-x-auto overflow-y-hidden no-scrollbar shrink-0">
        {([
          ['songs', ListMusic, t('lib.songs'), view === 'songs' || view === 'album-detail' || view === 'artist-detail' || view === 'genre-detail' || view === 'playlist-detail' || view === 'folder-detail'],
          ['albums', Disc, t('lib.albums'), view === 'albums'],
          ['artists', User, t('lib.artists'), view === 'artists'],
          ['genres', Bookmark, t('lib.genres'), view === 'genres'],
          ['playlists', List, t('lib.playlists'), view === 'playlists'],
        ] as const).map(([target, Icon, label, active]) => (
          <button
            key={target}
            onClick={() => setView(target)}
            className={`flex items-center gap-1.5 shrink-0 -mb-px border-b-[3px] ${navPadding} ${navTextSize} font-medium tracking-wide uppercase transition-colors ${
              active
                ? 'border-brutal-white text-brutal-white'
                : 'border-transparent text-brutal-white/50 hover:text-brutal-white'
            }`}
          >
            <Icon size={navIconSize} />
            <span>{label}</span>
          </button>
        ))}
      </nav>
      {renderPlaylistHeader()}
      <div className="flex-1 overflow-hidden">
        {renderMainContent()}
      </div>
    </div>
  );
}
