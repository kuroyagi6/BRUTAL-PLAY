import React from 'react';
import { Play, Pause, SkipBack, SkipForward, Shuffle, Repeat, Repeat1, Volume2, VolumeX, Zap, Disc } from 'lucide-react';
import type { Track } from '../types';
import { formatTime } from '../utils/format';
import { Visualizer, VisualizerMode } from './Visualizer';
import { resolveSyncedLyrics } from '../utils/lrc';
import { usePlayer } from '../player/PlayerContext';
import { useVisualizerFrames } from '../player/useVisualizerFrames';

// STAGE — the immersive "now playing" view. It has two layouts and picks one
// from the window's own shape (not the screen's):
//   • POSTER (taller than wide): the art fills the width, and the title, seek
//     bar and controls stack tight underneath.
//   • SPLIT (wider than tall): a square of art on the left (≤40% of the width,
//     centered); the right column is title / lyrics / seek / controls, and the
//     lyrics take all the height that's left (they collapse when there are none).
// Behind both: a blurred, darkened copy of the cover, so every track gets its
// own colors, with the visualizer drawn faintly along the bottom. The backdrop
// is decoration only: it shows no hints and ignores clicks. Pure presentation
// of player state; no engine logic lives here.
interface StageViewProps {
  visualizerMode: VisualizerMode;
  onCycleVisualizer: () => void;
}

type Layout = 'poster' | 'split';

// Wider than ~1.15:1 → split. The margin keeps a near-square window from
// flipping back and forth while it's being resized.
function useStageLayout(ref: React.RefObject<HTMLDivElement | null>): Layout {
  const [layout, setLayout] = React.useState<Layout>('poster');
  React.useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      if (!width || !height) return;
      setLayout((prev) => {
        const r = width / height;
        if (prev === 'poster') return r > 1.2 ? 'split' : 'poster';
        return r < 1.1 ? 'poster' : 'split';
      });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return layout;
}

// Height of an element that may mount later (pass the element, not a ref, so
// the observer re-attaches when it appears).
function useElementHeight(el: HTMLElement | null) {
  const [h, setH] = React.useState(0);
  React.useEffect(() => {
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => setH(entry.contentRect.height));
    ro.observe(el);
    return () => ro.disconnect();
  }, [el]);
  return h;
}

function useLyricState(track: Track | null, progress: number) {
  const lines = React.useMemo(() => resolveSyncedLyrics(track), [track?.syncedLyrics, track?.lyrics]);
  const activeIdx = React.useMemo(() => {
    if (!lines || lines.length === 0) return -1;
    let idx = -1;
    for (let i = 0; i < lines.length; i++) {
      if (progress >= lines[i].timestamp) idx = i;
      else break;
    }
    return idx;
  }, [lines, progress]);
  return { lines, activeIdx };
}

// Row pitch of one lyric line (14px text × 1.5 line-height + 12px gap). Used to
// work out how many lines fit, so a taller window shows more of the song.
const LYRIC_ROW_PX = 33;
const fadeEdges = { maskImage: 'linear-gradient(to bottom, transparent, black 10%, black 90%, transparent)' };

// SPLIT's lyrics: fills the height it's given, spaced out evenly. The current
// line sits about a third of the way down — a couple of sung lines above it,
// the upcoming ones below — so the column is never empty early in a song.
function LyricPanel({ track, progress }: { track: Track | null; progress: number }) {
  const { lines, activeIdx } = useLyricState(track, progress);
  const [box, setBox] = React.useState<HTMLDivElement | null>(null);
  const height = useElementHeight(box);

  if (lines && lines.length > 0) {
    const count = Math.max(3, Math.floor(height / LYRIC_ROW_PX));
    const before = Math.max(1, Math.min(3, Math.floor((count - 1) / 3)));
    const after = count - before - 1;
    const rows: React.ReactNode[] = [];
    for (let i = activeIdx - before; i <= activeIdx + after; i++) {
      const text = i >= 0 && i < lines.length ? lines[i].text : '';
      if (i === activeIdx) {
        rows.push(
          <p key={i} className="font-display text-lg uppercase text-brutal-neon leading-snug line-clamp-2">
            {activeIdx < 0 ? '♪' : text || '♪'}
          </p>,
        );
      } else {
        const d = i < activeIdx ? activeIdx - i : i - activeIdx;
        // Sung lines are dimmer than upcoming ones; both fade with distance.
        const base = i < activeIdx ? 0.4 : 0.75;
        rows.push(
          <p
            key={i}
            className="font-mono text-sm uppercase text-brutal-white truncate leading-normal min-h-[1.5em]"
            style={{ opacity: Math.max(0.2, base - (d - 1) * 0.07) }}
          >
            {text}
          </p>,
        );
      }
    }
    return (
      <div ref={setBox} className="flex-1 min-h-0 overflow-hidden flex flex-col justify-start gap-3 pt-2" style={fadeEdges}>
        {rows}
      </div>
    );
  }

  // Plain (unsynced) lyrics: the opening lines, static, as much as fits.
  if (track?.lyrics) {
    return (
      <div ref={setBox} className="flex-1 min-h-0 overflow-hidden pt-2" style={{ maskImage: 'linear-gradient(to bottom, black 85%, transparent)' }}>
        <p className="font-mono text-sm uppercase text-brutal-white/60 whitespace-pre-line leading-loose">{track.lyrics}</p>
      </div>
    );
  }

  return null;
}

// The cover as a square that fits its box: `container-type: size` lets the
// art use `cqmin` (the smaller of the box's width and height).
function Art({ track, isPlaying }: { track: Track | null; isPlaying: boolean }) {
  return (
    <div className="w-full h-full flex items-center justify-center" style={{ containerType: 'size' }}>
      <div
        className="border-4 border-brutal-white bg-brutal-black shadow-[6px_6px_0px_0px_var(--brutal-shadow-color)] overflow-hidden flex items-center justify-center"
        style={{ width: 'calc(100cqmin - 6px)', height: 'calc(100cqmin - 6px)' }}
      >
        {track?.coverUrl ? (
          <img src={track.coverUrl} alt="" className="w-full h-full object-cover" referrerPolicy="no-referrer" />
        ) : (
          <Disc size={64} className={`text-brutal-white/20 ${isPlaying ? 'animate-spin-slow' : ''}`} />
        )}
      </div>
    </div>
  );
}

// Seek bar you can click OR drag. While dragging, the bar and the left-hand
// time follow the pointer; the actual seek happens once, on release, so the
// audio doesn't stutter through every intermediate position. The hit area is
// taller than the visible bar so it's easy to grab.
function SeekBar({ progress, duration, onSeek, enabled }: {
  progress: number; duration: number; onSeek: (t: number) => void; enabled: boolean;
}) {
  const [dragRatio, setDragRatio] = React.useState<number | null>(null);
  const ratioAt = (el: HTMLElement, clientX: number) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 ? Math.max(0, Math.min(1, (clientX - r.left) / r.width)) : 0;
  };
  const canSeek = enabled && duration > 0;
  const shown = dragRatio ?? (duration > 0 ? Math.min(1, Math.max(0, progress / duration)) : 0);

  return (
    <div className="flex items-center gap-3 shrink-0">
      <span className="font-mono text-[11px] text-brutal-white/80 tabular-nums w-9 text-right">
        {formatTime(dragRatio !== null ? dragRatio * duration : progress)}
      </span>
      <div
        className={`flex-1 py-2 touch-none ${canSeek ? 'cursor-pointer' : ''}`}
        onPointerDown={(e) => {
          if (!canSeek || e.button !== 0) return;
          e.preventDefault();
          e.stopPropagation();
          e.currentTarget.setPointerCapture(e.pointerId);
          setDragRatio(ratioAt(e.currentTarget, e.clientX));
        }}
        onPointerMove={(e) => {
          if (dragRatio === null) return;
          setDragRatio(ratioAt(e.currentTarget, e.clientX));
        }}
        onPointerUp={(e) => {
          if (dragRatio === null) return;
          const r = ratioAt(e.currentTarget, e.clientX);
          setDragRatio(null);
          onSeek(r * duration);
        }}
        onPointerCancel={() => setDragRatio(null)}
        title="SEEK"
      >
        <div className="h-2.5 bg-brutal-white/15 border border-brutal-white/30 relative">
          <div className="h-full bg-brutal-neon" style={{ width: `${shown * 100}%` }} />
          {canSeek && (
            <div
              className="absolute top-1/2 -translate-y-1/2 w-2.5 h-4 bg-brutal-white border-2 border-brutal-black"
              style={{ left: `calc(${shown * 100}% - 5px)` }}
            />
          )}
        </div>
      </div>
      <span className="font-mono text-[11px] text-brutal-white/80 tabular-nums w-9">
        {duration > 0 ? formatTime(duration) : '-:--'}
      </span>
    </div>
  );
}

export function StageView({ visualizerMode, onCycleVisualizer }: StageViewProps) {
  const {
    currentTrack, isPlaying, progress, duration, seek, togglePlay, playNext, playPrev,
    shuffle: isShuffle, toggleShuffle, repeatMode, toggleRepeat, volume, setVolume, isMuted, toggleMute,
    analyser,
  } = usePlayer();
  // A popped-out STAGE has no local AnalyserNode (the engine runs in another
  // process), so it draws the spectrum from the IPC frame stream instead.
  const frames = useVisualizerFrames(!analyser);
  const rootRef = React.useRef<HTMLDivElement>(null);
  const layout = useStageLayout(rootRef);
  const { lines } = useLyricState(currentTrack, progress);
  const hasLyrics = (lines && lines.length > 0) || !!currentTrack?.lyrics;

  const hasTrack = !!currentTrack;
  const vol = isMuted ? 0 : volume;

  const iconBtn = 'p-1.5 text-brutal-white enabled:hover:text-brutal-neon transition-colors disabled:opacity-30';
  const sideBtn = (on: boolean) => `p-1.5 transition-colors ${on ? 'text-brutal-neon' : 'text-brutal-white/60 hover:text-brutal-white'}`;

  const title = (big: boolean) => (
    <div className="min-w-0 shrink-0">
      <p
        className={`font-display uppercase leading-none truncate ${big ? 'text-3xl md:text-4xl' : 'text-2xl md:text-3xl'}`}
        title={currentTrack?.name}
      >
        {currentTrack?.name || 'NO_SIGNAL'}
      </p>
      <p className="font-mono text-sm uppercase text-brutal-white/80 mt-2 truncate">{currentTrack?.artist || '—'}</p>
    </div>
  );

  // Controls: seek row on top, then three zones lined up to the seek bar's
  // edges — modes (left), transport (center), volume + visualizer (right).
  const controls = (
    <div className="pointer-events-auto flex flex-col gap-2 shrink-0">
      <SeekBar progress={progress} duration={duration} onSeek={seek} enabled={hasTrack} />
      <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-3">
        <div className="flex items-center gap-2 min-w-0">
          <button onClick={toggleShuffle} className={sideBtn(isShuffle)} title="SHUFFLE">
            <Shuffle size={18} />
          </button>
          <button onClick={toggleRepeat} className={sideBtn(repeatMode !== 'none')} title={`REPEAT_${repeatMode.toUpperCase()}`}>
            {repeatMode === 'one' ? <Repeat1 size={18} /> : <Repeat size={18} />}
          </button>
        </div>
        <div className="flex items-center gap-4">
          <button onClick={playPrev} disabled={!hasTrack} className={iconBtn} title="PREVIOUS">
            <SkipBack size={22} fill="currentColor" />
          </button>
          <button
            onClick={togglePlay}
            disabled={!hasTrack}
            className="p-3 bg-brutal-neon text-brutal-black border-2 border-brutal-white hover:bg-brutal-white transition-colors disabled:opacity-30"
            title="PLAY / PAUSE"
          >
            {isPlaying ? <Pause size={24} fill="currentColor" /> : <Play size={24} fill="currentColor" />}
          </button>
          <button onClick={playNext} disabled={!hasTrack} className={iconBtn} title="NEXT">
            <SkipForward size={22} fill="currentColor" />
          </button>
        </div>
        <div className="flex items-center justify-end gap-2 min-w-0">
          <button onClick={toggleMute} className="p-1 text-brutal-white/70 hover:text-brutal-neon transition-colors shrink-0" title="MUTE">
            {vol === 0 ? <VolumeX size={16} /> : <Volume2 size={16} />}
          </button>
          <input
            type="range" min={0} max={1} step={0.01} value={vol}
            onChange={(e) => setVolume(parseFloat(e.target.value))}
            className="brutal-slider brutal-slider-sm w-[110px] min-w-[48px] shrink h-2 border-2 border-brutal-white appearance-none cursor-pointer"
            style={{
              ['--track-h' as any]: '4px',
              background: `linear-gradient(to right, var(--brutal-accent) ${vol * 100}%, var(--brutal-black) ${vol * 100}%)`,
            }}
            title="VOLUME"
          />
          <button onClick={onCycleVisualizer} className={`${sideBtn(false)} ml-1 shrink-0`} title="CYCLE_VISUALIZER">
            <Zap size={18} />
          </button>
        </div>
      </div>
    </div>
  );

  return (
    <div ref={rootRef} className="relative h-full overflow-hidden bg-brutal-black">
      {/* Backdrop: the cover, blurred and darkened, so each track tints STAGE. */}
      {currentTrack?.coverUrl && (
        <img
          src={currentTrack.coverUrl}
          alt=""
          aria-hidden
          referrerPolicy="no-referrer"
          className="absolute inset-0 w-full h-full object-cover scale-125 blur-3xl opacity-60 pointer-events-none"
        />
      )}
      {/* Visualizer: decoration only (no hints, no clicks). In SPLIT it fades
          out above the bottom third so the bars never run through the lyrics. */}
      <div
        className="absolute inset-0 z-0 opacity-40 pointer-events-none"
        style={layout === 'split' ? { maskImage: 'linear-gradient(to top, black 0%, black 18%, transparent 42%)' } : undefined}
      >
        <Visualizer isPlaying={isPlaying} mode={visualizerMode} analyser={analyser} frames={frames} quiet />
      </div>
      <div className="absolute inset-0 z-[1] pointer-events-none bg-gradient-to-b from-brutal-black/40 via-transparent to-brutal-black/70" />

      {layout === 'poster' ? (
        <div className="relative z-10 h-full flex flex-col gap-3 p-4 pointer-events-none">
          <div className="flex-1 min-h-0">
            <Art track={currentTrack} isPlaying={isPlaying} />
          </div>
          {title(false)}
          {controls}
        </div>
      ) : (
        <div className="relative z-10 h-full flex gap-6 p-4 pointer-events-none" style={{ containerType: 'size' }}>
          {/* Art: a square, at most 40% of the width and the full height,
              centered vertically (cq units = this row's content box). */}
          <div className="h-full shrink-0" style={{ width: 'min(40cqw, 100cqh)' }}>
            <Art track={currentTrack} isPlaying={isPlaying} />
          </div>
          <div className={`flex-1 min-w-0 flex flex-col gap-3 py-1 ${hasLyrics ? '' : 'justify-center'}`}>
            {title(!hasLyrics)}
            <LyricPanel track={currentTrack} progress={progress} />
            {controls}
          </div>
        </div>
      )}
    </div>
  );
}
