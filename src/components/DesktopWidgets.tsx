import React from 'react';
import { Radar, ExternalLink, Search, Music, Loader2, ChevronRight, Play, Pause, SkipBack, SkipForward, Maximize2, X } from 'lucide-react';
import type { Track } from '../types';
import { usePlayer } from '../player/PlayerContext';
import { resolveQueue } from '../audio/queue';
import { resolveSyncedLyrics, activeLineIndex } from '../utils/lrc';
import { useListenStats, formatListen } from '../widgets/listenStats';
import { useWidgets, type WidgetId } from '../widgets/widgetStore';
import { DesktopIcon, type IconPos } from './DesktopIcon';
import { youtubeSearchUrl, type SuggestedTrack } from '../services/recommend';
import type { UseRadar } from '../hooks/useRadar';

// Desktop widgets: live cards that sit on the canvas next to the icons.
//
// A widget is a DesktopIcon with a bigger child — it reuses that wrapper rather
// than growing its own drag code, so widgets are movable, clamped to the desktop
// and immune to the native-image-drag bug for free, and there is exactly one
// pointer-drag implementation on the desktop.
//
// Container is pointer-events:none so gaps still reach the desktop right-click
// menu; each card opts back in. Same z-layer as the icons.
//
// This layer READS a report. It never scans: a scan is dozens of requests and
// belongs to an explicit button in the RADAR window, not to something that
// happens because the desktop rendered.

export const RADAR_WIDGET_ID = 'widget:radar';


const PEEK = 3; // suggestions shown on the card; the window has the full list

const MiniRow: React.FC<{ track: SuggestedTrack }> = React.memo(
  ({ track }: { track: SuggestedTrack }) => (
    <div className="flex items-center gap-2 group/row">
      <div className="w-7 h-7 border border-brutal-white/40 overflow-hidden shrink-0 flex items-center justify-center">
        {track.coverUrl ? (
          <img
            src={track.coverUrl}
            alt=""
            className="w-full h-full object-cover grayscale group-hover/row:grayscale-0 transition-all"
            referrerPolicy="no-referrer"
            loading="lazy"
            decoding="async"
          />
        ) : (
          <Music size={12} className="opacity-30" />
        )}
      </div>
      <div className="flex-1 min-w-0">
        <p className="font-mono text-[9px] uppercase truncate text-brutal-white leading-tight">
          {track.title}
        </p>
        <p className="font-mono text-[8px] uppercase truncate text-brutal-white/40 leading-tight">
          {track.artist}
        </p>
      </div>
      {track.link && (
        <a
          href={track.link}
          target="_blank"
          rel="noreferrer"
          title="Open on Deezer"
          onClick={(e: React.MouseEvent) => e.stopPropagation()}
          className="p-1 text-brutal-white/30 hover:text-brutal-neon transition-colors shrink-0"
        >
          <ExternalLink size={11} />
        </a>
      )}
      <a
        href={youtubeSearchUrl(track)}
        target="_blank"
        rel="noreferrer"
        title="Search YouTube"
        onClick={(e: React.MouseEvent) => e.stopPropagation()}
        className="p-1 text-brutal-white/30 hover:text-brutal-neon transition-colors shrink-0"
      >
        <Search size={11} />
      </a>
    </div>
  )
);

interface RadarWidgetProps {
  radar: UseRadar;
  /** Open the full RADAR window. */
  onOpen: () => void;
}

// The card itself. Double-click (like every other desktop object) opens the
// window; the header button does too, for discoverability.
const RadarWidget: React.FC<RadarWidgetProps> = ({ radar, onOpen }: RadarWidgetProps) => {
  const { visible, scanning, progress, report } = radar;
  const peek = visible.tracks.slice(0, PEEK);

  return (
    <div
      onDoubleClick={onOpen}
      title="RADAR — double-click to open the full report"
      className="pointer-events-auto w-64 bg-brutal-black/80 border-2 border-brutal-white shadow-[4px_4px_0px_0px_var(--brutal-shadow-color)] p-2.5 space-y-2 cursor-move select-none"
    >
      <div className="flex items-center gap-2">
        {scanning ? (
          <Loader2 size={13} className="text-brutal-neon animate-spin shrink-0" />
        ) : (
          <Radar size={13} className="text-brutal-neon shrink-0" />
        )}
        <p className="font-display text-[11px] uppercase tracking-tighter text-brutal-white flex-1 truncate">
          RADAR
        </p>
        <button
          onClick={(e: React.MouseEvent) => {
            e.stopPropagation();
            onOpen();
          }}
          title="Open the RADAR window"
          className="text-brutal-white/40 hover:text-brutal-neon transition-colors"
        >
          <ChevronRight size={14} />
        </button>
      </div>

      {scanning && progress ? (
        <div className="space-y-1">
          <p className="font-mono text-[8px] uppercase text-brutal-neon truncate">
            {progress.current}
          </p>
          <div className="h-1 bg-brutal-white/10">
            <div
              className="h-full bg-brutal-neon transition-all"
              style={{ width: `${progress.total ? (progress.done / progress.total) * 100 : 0}%` }}
            />
          </div>
        </div>
      ) : !report ? (
        <p className="font-mono text-[8px] uppercase text-brutal-white/40 leading-relaxed">
          NO_SCAN_YET — OPEN TO SCAN YOUR LIBRARY
        </p>
      ) : peek.length === 0 ? (
        <p className="font-mono text-[8px] uppercase text-brutal-white/40">NOTHING_MISSING</p>
      ) : (
        <>
          <div className="space-y-1.5">
            {peek.map((t) => (
              <MiniRow key={t.id} track={t} />
            ))}
          </div>
          {visible.tracks.length > PEEK && (
            <p className="font-mono text-[8px] uppercase text-brutal-white/30 pt-1 border-t border-brutal-white/10">
              +{visible.tracks.length - PEEK} MORE // {visible.artists.length} NEW ARTIST
              {visible.artists.length === 1 ? '' : 'S'}
            </p>
          )}
        </>
      )}
    </div>
  );
};

// ── Shared card chrome ──────────────────────────────────────────────────────

const CARD =
  'pointer-events-auto bg-brutal-black/85 border-2 border-brutal-white shadow-[4px_4px_0px_0px_var(--brutal-shadow-color)] p-2.5 cursor-move select-none text-brutal-white';

const Label = ({ children, right }: { children: React.ReactNode; right?: React.ReactNode }) => (
  <div className="flex items-center gap-2 mb-1.5">
    <p className="flex-1 font-mono text-[10px] tracking-[0.14em] uppercase text-brutal-white/50 truncate">{children}</p>
    {right}
  </div>
);

const stop = (e: React.SyntheticEvent) => e.stopPropagation();

// ── NOW PLAYING ─────────────────────────────────────────────────────────────

export interface WidgetTransport {
  track: Track | null;
  isPlaying: boolean;
  progress: number;
  duration: number;
  source: 'music' | 'youtube';
  togglePlay: () => void;
  playNext: () => void;
  playPrev: () => void;
}

const NowPlayingWidget = ({ t, onOpen }: { t: WidgetTransport; onOpen: () => void }) => {
  const pct = t.duration > 0 ? Math.min(100, (t.progress / t.duration) * 100) : 0;
  return (
    <div className={`${CARD} w-72`} onDoubleClick={onOpen} title="Double-click to open the player">
      <Label right={t.source === 'youtube' ? <span className="bg-[#C1272D] text-white font-mono text-[9px] px-1">YT</span> : null}>
        NOW PLAYING
      </Label>
      {t.track ? (
        <div className="flex gap-2.5">
          <div className="w-14 h-14 shrink-0 border border-brutal-white/40 bg-brutal-white/5 overflow-hidden flex items-center justify-center">
            {t.track.coverUrl ? (
              <img src={t.track.coverUrl} alt="" className="w-full h-full object-cover" referrerPolicy="no-referrer" draggable={false} />
            ) : (
              <Music size={18} className="opacity-30" />
            )}
          </div>
          <div className="flex-1 min-w-0">
            <p className="text-[13px] font-medium leading-tight truncate">{t.track.name}</p>
            <p className="text-[11px] text-brutal-white/55 truncate">{t.track.artist}</p>
            <div className="flex items-center gap-1 mt-1.5" onPointerDown={stop}>
              <button type="button" onClick={t.playPrev} aria-label="Previous" className="p-0.5 hover:text-brutal-neon"><SkipBack size={13} /></button>
              <button type="button" onClick={t.togglePlay} aria-label={t.isPlaying ? 'Pause' : 'Play'} className="p-1 bg-brutal-white text-brutal-black">
                {t.isPlaying ? <Pause size={12} fill="currentColor" /> : <Play size={12} fill="currentColor" />}
              </button>
              <button type="button" onClick={t.playNext} aria-label="Next" className="p-0.5 hover:text-brutal-neon"><SkipForward size={13} /></button>
              <div className="flex-1 h-[3px] bg-brutal-white/15 ml-1.5">
                <div className="h-full bg-[#C1272D]" style={{ width: `${pct}%` }} />
              </div>
            </div>
          </div>
        </div>
      ) : (
        <p className="text-[11px] text-brutal-white/40">Nothing playing.</p>
      )}
    </div>
  );
};

// ── UP NEXT ─────────────────────────────────────────────────────────────────

const UP_NEXT = 4;

const UpNextWidget = () => {
  const { queue, playlist, currentTrack, playTrack } = usePlayer();
  const byId = React.useMemo(() => new Map(playlist.map((t) => [t.id, t])), [playlist]);
  const order = React.useMemo(() => resolveQueue(playlist.map((t) => t.id), queue), [playlist, queue]);
  const pos = currentTrack ? order.indexOf(currentTrack.id) : -1;
  const next = order.slice(pos + 1, pos + 1 + UP_NEXT).map((id) => byId.get(id)).filter((t): t is Track => !!t);
  const jump = (id: string) => {
    const i = playlist.findIndex((t) => t.id === id);
    if (i >= 0) playTrack(i, order);
  };
  return (
    <div className={`${CARD} w-64`}>
      <Label>UP NEXT</Label>
      {next.length === 0 ? (
        <p className="text-[11px] text-brutal-white/40">End of the queue.</p>
      ) : (
        <div className="space-y-0.5" onPointerDown={stop}>
          {next.map((t, i) => (
            <button
              key={t.id}
              type="button"
              onClick={() => jump(t.id)}
              title="Play now"
              className="w-full text-left flex items-baseline gap-2 py-0.5 hover:text-brutal-neon"
            >
              <span className="font-mono text-[10px] text-brutal-white/40 w-3 shrink-0">{i + 1}</span>
              <span className="text-[12px] truncate">{t.name}</span>
              <span className="text-[10px] text-brutal-white/40 truncate ml-auto max-w-[40%]">{t.artist}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
};

// ── LYRIC LINE ──────────────────────────────────────────────────────────────

const LyricLineWidget = ({ source }: { source: 'music' | 'youtube' }) => {
  const { currentTrack, progress } = usePlayer();
  const lines = React.useMemo(() => resolveSyncedLyrics(currentTrack), [currentTrack?.syncedLyrics, currentTrack?.lyrics]);
  const i = lines ? activeLineIndex(lines, progress) : -1;
  const line = lines && i >= 0 ? lines[i].text : '';
  const nextLine = lines && i + 1 < lines.length ? lines[i + 1].text : '';
  let body: React.ReactNode;
  if (source === 'youtube') body = <p className="text-[11px] text-brutal-white/40">Lyrics follow your songs, not YouTube.</p>;
  else if (!currentTrack) body = <p className="text-[11px] text-brutal-white/40">Nothing playing.</p>;
  else if (!lines) body = <p className="text-[11px] text-brutal-white/40">No synced lyrics for this song.</p>;
  else
    body = (
      <>
        <p className="text-[15px] font-medium leading-snug min-h-[1.4em]">{line || '…'}</p>
        {nextLine && <p className="text-[11px] text-brutal-white/40 truncate mt-0.5">{nextLine}</p>}
      </>
    );
  return (
    <div className={`${CARD} w-80`}>
      <Label>LYRIC LINE</Label>
      {body}
    </div>
  );
};

// ── STATS ───────────────────────────────────────────────────────────────────

const StatsWidget = () => {
  const s = useListenStats();
  return (
    <div className={`${CARD} w-40`} title="Listening today, on this computer only">
      <Label>TODAY</Label>
      <p className="font-display text-2xl leading-none">{formatListen(s.seconds)}</p>
      <p className="text-[11px] text-brutal-white/50 mt-1">
        {s.songs} {s.songs === 1 ? 'song' : 'songs'}
      </p>
    </div>
  );
};

// ── PINNED YOUTUBE PLAYER ───────────────────────────────────────────────────

const YouTubeCard = ({
  player,
  title,
  playing,
  onUnpin,
  onClose,
}: {
  player: React.ReactNode;
  title: string | null;
  playing: boolean;
  onUnpin: () => void;
  onClose: () => void;
}) => {
  // The iframe swallows pointer events, so a drag that crosses it would stall:
  // switch it off while a press is down.
  const [pressing, setPressing] = React.useState(false);
  React.useEffect(() => {
    if (!pressing) return;
    const up = () => setPressing(false);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    return () => {
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
    };
  }, [pressing]);
  return (
    <div className={`${CARD} w-[360px] p-2`} onPointerDown={() => setPressing(true)}>
      <div className="flex items-center gap-2 mb-1.5">
        <span className="bg-[#C1272D] text-white font-mono text-[9px] px-1 shrink-0">YT</span>
        <p className="flex-1 min-w-0 text-[11px] truncate">{title ?? 'YOUTUBE PLAYER'}</p>
        <button
          type="button"
          onPointerDown={stop}
          onClick={onUnpin}
          title="Back to a window"
          className="p-0.5 text-brutal-white/60 hover:text-brutal-neon"
        >
          <Maximize2 size={13} />
        </button>
        {playing && (
          <button type="button" onPointerDown={stop} onClick={onClose} title="Stop and close" className="p-0.5 text-brutal-white/60 hover:text-brutal-neon">
            <X size={14} />
          </button>
        )}
      </div>
      <div className="h-[202px] border border-brutal-white/30 bg-black" style={{ pointerEvents: pressing ? 'none' : undefined }}>
        {player}
      </div>
    </div>
  );
};

// ── Layer ───────────────────────────────────────────────────────────────────

/** Ids of the widgets that use the icon grid for their first spot (only Radar,
 *  which predates the rest; new ones start in a column on the right). */
export function widgetIds(radarEnabled: boolean, widgets?: Set<WidgetId>): string[] {
  return radarEnabled && (!widgets || widgets.has('radar')) ? [RADAR_WIDGET_ID] : [];
}

// First spot for the newer widgets: a column down the right edge. x is clamped
// into the desktop by DesktopIcon, so "very far right" lands flush right.
const RIGHT = 100000;
const DEFAULT_POS: Record<Exclude<WidgetId, 'radar'>, IconPos> = {
  youtube: { x: RIGHT, y: 16 },
  nowPlaying: { x: RIGHT, y: 280 },
  upNext: { x: RIGHT, y: 396 },
  lyricLine: { x: RIGHT, y: 548 },
  stats: { x: RIGHT, y: 622 },
};
const wid = (w: WidgetId) => `widget:${w}`;

interface DesktopWidgetsProps {
  radarEnabled: boolean;
  radar: UseRadar;
  positions: Record<string, IconPos>;
  onMove: (id: string, pos: IconPos) => void;
  onOpenRadar: () => void;
  transport: WidgetTransport;
  onOpenDeck: () => void;
  youtubeEnabled: boolean;
  youtubePlayer: React.ReactNode;
  youtubeTitle: string | null;
  youtubePlaying: boolean;
  onUnpinYouTube: () => void;
  onCloseYouTube: () => void;
  /** Right-click on a card: its menu (PIN IN PLACE, REMOVE WIDGET). */
  onContextMenu?: (e: React.MouseEvent, w: WidgetId) => void;
}

export const DesktopWidgets: React.FC<DesktopWidgetsProps> = (p: DesktopWidgetsProps) => {
  const on = useWidgets();
  const place = (w: Exclude<WidgetId, 'radar'>) => p.positions[wid(w)] ?? DEFAULT_POS[w];
  const showRadar = p.radarEnabled && on.has('radar');
  return (
    <div className="absolute inset-0 z-[1] pointer-events-none">
      {showRadar && (
        <DesktopIcon id={RADAR_WIDGET_ID} pos={p.positions[RADAR_WIDGET_ID] ?? { x: 16, y: 16 }} onMove={p.onMove}>
          <div onContextMenu={(e) => p.onContextMenu?.(e, 'radar')}><RadarWidget radar={p.radar} onOpen={p.onOpenRadar} /></div>
        </DesktopIcon>
      )}
      {on.has('nowPlaying') && (
        <DesktopIcon id={wid('nowPlaying')} pos={place('nowPlaying')} onMove={p.onMove}>
          <div onContextMenu={(e) => p.onContextMenu?.(e, 'nowPlaying')}><NowPlayingWidget t={p.transport} onOpen={p.onOpenDeck} /></div>
        </DesktopIcon>
      )}
      {on.has('upNext') && (
        <DesktopIcon id={wid('upNext')} pos={place('upNext')} onMove={p.onMove}>
          <div onContextMenu={(e) => p.onContextMenu?.(e, 'upNext')}><UpNextWidget /></div>
        </DesktopIcon>
      )}
      {on.has('lyricLine') && (
        <DesktopIcon id={wid('lyricLine')} pos={place('lyricLine')} onMove={p.onMove}>
          <div onContextMenu={(e) => p.onContextMenu?.(e, 'lyricLine')}><LyricLineWidget source={p.transport.source} /></div>
        </DesktopIcon>
      )}
      {on.has('stats') && (
        <DesktopIcon id={wid('stats')} pos={place('stats')} onMove={p.onMove}>
          <div onContextMenu={(e) => p.onContextMenu?.(e, 'stats')}><StatsWidget /></div>
        </DesktopIcon>
      )}
      {p.youtubeEnabled && on.has('youtube') && (
        <DesktopIcon id={wid('youtube')} pos={place('youtube')} onMove={p.onMove}>
          <div onContextMenu={(e) => p.onContextMenu?.(e, 'youtube')}>
            <YouTubeCard
              player={p.youtubePlayer}
              title={p.youtubeTitle}
              playing={p.youtubePlaying}
              onUnpin={p.onUnpinYouTube}
              onClose={p.onCloseYouTube}
            />
          </div>
        </DesktopIcon>
      )}
    </div>
  );
};
