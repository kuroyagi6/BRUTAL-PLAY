import React from 'react';
import { Plus, Save, Undo2, SlidersHorizontal } from 'lucide-react';
import { usePlayer } from '../player/PlayerContext';
import { sameValues, type FxValues } from './fxPresets';
import { fxStore, useFxStore } from './fxPresetStore';
import { readFxValues } from './useFxAutoApply';

/**
 * The FX RACK's preset strip: which sound is on and why, SAVE AS PRESET, and —
 * while a preset is playing and the knobs have been moved — SAVE TO <preset>
 * or UNDO. Knob changes during a preset are temporary (the next song puts the
 * preset back); this is where they're kept.
 */
export function FxPresetBar() {
  const player = usePlayer();
  const store = useFxStore();
  const [naming, setNaming] = React.useState(false);
  const [name, setName] = React.useState('');
  const [justSaved, setJustSaved] = React.useState<string | null>(null);

  const now = readFxValues(player);
  const active = store.active ? store.presets.find((p) => p.id === store.active!.presetId) ?? null : null;
  const changed = !!active && !sameValues(now, active.values);
  const playlistName = store.active?.playlistId
    ? player.userPlaylists?.find((p: { id: string; name: string }) => p.id === store.active!.playlistId)?.name
    : undefined;

  React.useEffect(() => {
    if (!justSaved) return;
    const t = setTimeout(() => setJustSaved(null), 1800);
    return () => clearTimeout(t);
  }, [justSaved]);

  const putBack = (v: FxValues) => {
    player.updateEq('bass', v.bass);
    player.updateEq('mid', v.mid);
    player.updateEq('treble', v.treble);
    player.updateDistortion(v.drive);
    player.setReverb(v.reverb);
    player.setDelay(v.delay);
    player.setDelayTime(v.delayTime);
    player.setStereoWidth(v.width);
  };

  const create = () => {
    const p = fxStore.create(name || (playlistName ?? 'PRESET'), now);
    setNaming(false);
    setName('');
    setJustSaved(`${p.name} IS ON THE DESKTOP — WIRE IT TO A PLAYLIST`);
  };

  const btn = 'flex items-center gap-1.5 px-2 py-1 border-2 font-mono text-[10px] uppercase transition-colors shrink-0';

  return (
    <div className="px-4 py-2 border-b-2 border-brutal-white/20 shrink-0 space-y-1.5">
      <div className="flex items-center gap-2 flex-wrap">
        <SlidersHorizontal size={12} className="text-brutal-neon shrink-0" />
        <span className="font-mono text-[10px] uppercase tracking-widest text-brutal-white/50 shrink-0">SOUND:</span>
        <span className="font-mono text-[11px] uppercase text-brutal-white truncate min-w-0 flex-1" title={active ? undefined : 'Your own settings. Wire an FX preset to a playlist to change the sound automatically.'}>
          {active ? (
            <>
              <span className="text-brutal-neon">{active.name}</span>
              <span className="text-brutal-white/50">
                {store.active?.via === 'audition' ? ' // TRYING IT FOR THIS SONG' : playlistName ? ` // FROM ${playlistName}` : ''}
              </span>
            </>
          ) : (
            'YOUR SETTINGS'
          )}
        </span>

        {changed && active && (
          <>
            <button
              onClick={() => { fxStore.save(active.id, now); setJustSaved(`SAVED TO ${active.name}`); }}
              className={`${btn} bg-brutal-neon text-brutal-black border-brutal-black`}
              title={`Keep these knobs in ${active.name}`}
            >
              <Save size={11} /> SAVE TO {active.name}
            </button>
            <button
              onClick={() => putBack(active.values)}
              className={`${btn} border-brutal-white/20 hover:border-brutal-neon`}
              title={`Put ${active.name} back as it was saved`}
            >
              <Undo2 size={11} /> UNDO
            </button>
          </>
        )}

        {!naming && (
          <button
            onClick={() => { setNaming(true); setName(''); }}
            className={`${btn} border-brutal-white/20 hover:border-brutal-neon`}
            title="Save these knobs as a preset. It appears on the desktop; wire it to a playlist."
          >
            <Plus size={11} /> SAVE AS PRESET
          </button>
        )}
      </div>

      {naming && (
        <div
          className="flex items-center gap-1.5"
          onKeyDown={(e) => {
            if (e.key === 'Enter') create();
            if (e.key === 'Escape') setNaming(false);
          }}
        >
          <input
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            onPointerDown={(e) => e.stopPropagation()}
            placeholder="NAME, E.G. GYM"
            maxLength={24}
            className="flex-1 min-w-0 px-2 py-1 bg-brutal-black border-2 border-brutal-white/30 focus:border-brutal-neon outline-none font-mono text-[11px] uppercase text-brutal-white"
          />
          <button onClick={create} className={`${btn} bg-brutal-neon text-brutal-black border-brutal-black`}>SAVE</button>
          <button onClick={() => setNaming(false)} className={`${btn} border-brutal-white/20 hover:border-brutal-neon`}>CANCEL</button>
        </div>
      )}

      {justSaved ? (
        <p className="font-mono text-[9px] uppercase text-brutal-neon">{justSaved}</p>
      ) : changed && active ? (
        <p className="font-mono text-[9px] uppercase text-brutal-white/40">CHANGES LAST FOR THIS SONG. SAVE TO {active.name} TO KEEP THEM.</p>
      ) : null}
    </div>
  );
}
