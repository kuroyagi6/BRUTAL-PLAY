import React from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { DesktopIcon, type IconPos } from '../components/DesktopIcon';
import { fxStore, useFxStore } from './fxPresetStore';
import type { FxPreset } from './fxPresets';

// FX presets on the desktop: one icon per saved preset (made with SAVE AS
// PRESET in the FX RACK). Its jack sits on the cable layer (FxCablesLayer);
// drag from it onto a playlist to give the playlist that sound.
//
// Double-click tries the preset on the current song and opens the FX RACK, so
// it can be adjusted and saved. Right-click renames or removes it, in a small
// popover local to the tile (same pattern as the radio stations).

export const fxIconId = (presetId: string) => `fx:${presetId}`;

interface Props {
  positions: Record<string, IconPos>;
  onMove: (id: string, pos: IconPos) => void;
  /** Open the FX RACK window. */
  onOpenRack: () => void;
  /** Playlists that still exist, so a deleted one isn't counted as wired. */
  playlistIds: string[];
}

const Tile: React.FC<{ preset: FxPreset; on: boolean; links: number; onOpenRack: () => void }> = ({ preset, on, links, onOpenRack }) => {
  const [mode, setMode] = React.useState<null | 'menu' | 'confirm'>(null);
  const [name, setName] = React.useState(preset.name);

  const saveName = () => {
    fxStore.rename(preset.id, name);
    setMode(null);
  };

  return (
    <div className="pointer-events-auto w-24 flex flex-col items-center gap-1 p-2 group relative">
      <button
        onDoubleClick={() => { fxStore.setAudition(preset.id); onOpenRack(); }}
        onContextMenu={(e) => { e.preventDefault(); setName(preset.name); setMode('menu'); }}
        title={`FX PRESET: ${preset.name}\nDrag from its jack onto a playlist to give it this sound.\nDouble-click to try it on this song · right-click to rename/remove`}
        className="flex flex-col items-center gap-1 focus:outline-none"
      >
        <div
          className={`relative w-14 h-14 flex items-center justify-center border-2 border-dashed transition-colors shadow-[3px_3px_0px_0px_var(--brutal-shadow-color)] ${
            on
              ? 'border-brutal-neon bg-brutal-neon text-brutal-black'
              : 'border-brutal-white bg-brutal-black/70 text-brutal-neon group-hover:bg-brutal-neon group-hover:text-brutal-black'
          }`}
        >
          <SlidersHorizontal size={26} />
          <span className="absolute -top-1.5 -left-1.5 h-4 px-1 flex items-center bg-brutal-black border border-brutal-neon text-brutal-neon font-mono text-[8px]">
            FX
          </span>
          {on && (
            <span className="absolute -bottom-1.5 -right-1.5 h-4 px-1 flex items-center bg-brutal-black border border-brutal-neon text-brutal-neon font-mono text-[8px] animate-pulse">
              ON
            </span>
          )}
        </div>
        <span className="font-mono text-[9px] uppercase text-brutal-white text-center leading-tight line-clamp-2 bg-brutal-black/70 px-1">
          {preset.name}
        </span>
        <span className="font-mono text-[8px] uppercase text-brutal-white/40 leading-none">
          {links === 0 ? 'NOT WIRED' : `${links} PLAYLIST${links > 1 ? 'S' : ''}`}
        </span>
      </button>

      {mode === 'menu' && (
        <div
          className="absolute z-10 top-1 left-1/2 -translate-x-1/2 w-44 bg-brutal-black border-2 border-brutal-neon shadow-[4px_4px_0px_0px_var(--brutal-shadow-color)] p-2 flex flex-col gap-2"
          onPointerDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            if (e.key === 'Enter') saveName();
            if (e.key === 'Escape') setMode(null);
          }}
        >
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            autoFocus
            maxLength={24}
            onFocus={(e) => e.target.select()}
            className="w-full px-2 py-1 bg-brutal-black border border-brutal-white/30 focus:border-brutal-neon outline-none font-mono text-[10px] text-brutal-white uppercase"
          />
          <div className="flex gap-1">
            <button onClick={() => setMode(null)} className="flex-1 py-1 border border-brutal-white/30 hover:border-brutal-neon font-mono text-[9px] uppercase">CANCEL</button>
            <button onClick={saveName} className="flex-1 py-1 bg-brutal-neon text-brutal-black font-mono text-[9px] uppercase font-bold">RENAME</button>
          </div>
          <button
            onClick={() => setMode('confirm')}
            className="w-full py-1 border border-red-500/60 text-red-400 hover:bg-red-500 hover:text-white font-mono text-[9px] uppercase transition-colors"
          >
            REMOVE PRESET
          </button>
        </div>
      )}

      {mode === 'confirm' && (
        <div
          className="absolute z-10 top-1 left-1/2 -translate-x-1/2 w-44 bg-brutal-black border-2 border-red-500 shadow-[4px_4px_0px_0px_var(--brutal-shadow-color)] p-2 flex flex-col gap-2"
          onPointerDown={(e) => e.stopPropagation()}
        >
          <p className="font-mono text-[9px] uppercase text-brutal-white/70 leading-tight break-words">
            REMOVE <span className="text-brutal-white">{preset.name}</span>?
            {links > 0 && <><br />ITS PLAYLISTS GO BACK TO YOUR SETTINGS.</>}
          </p>
          <div className="flex gap-1">
            <button onClick={() => setMode(null)} className="flex-1 py-1 border border-brutal-white/30 hover:border-brutal-neon font-mono text-[9px] uppercase">KEEP</button>
            <button onClick={() => fxStore.remove(preset.id)} className="flex-1 py-1 bg-red-500 text-white font-mono text-[9px] uppercase font-bold">REMOVE</button>
          </div>
        </div>
      )}
    </div>
  );
};

export const DesktopFxPresets: React.FC<Props> = ({ positions, onMove, onOpenRack, playlistIds }: Props) => {
  const { presets, links, active } = useFxStore();
  if (presets.length === 0) return null;
  const live = new Set(playlistIds);
  const counts: Record<string, number> = {};
  Object.entries(links).forEach(([pl, p]) => { if (live.has(pl)) counts[p] = (counts[p] ?? 0) + 1; });
  return (
    <div className="absolute inset-0 z-[1] pointer-events-none">
      {presets.map((p) => {
        const id = fxIconId(p.id);
        return (
          <DesktopIcon key={id} id={id} pos={positions[id] ?? { x: 16, y: 16 }} onMove={onMove}>
            <Tile preset={p} on={active?.presetId === p.id} links={counts[p.id] ?? 0} onOpenRack={onOpenRack} />
          </DesktopIcon>
        );
      })}
    </div>
  );
};
