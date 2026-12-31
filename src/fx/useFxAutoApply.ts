import React from 'react';
import { lerpValues, presetForSource, sameValues, type FxValues } from './fxPresets';
import { fxStore, useFxStore } from './fxPresetStore';

/**
 * Follows what's playing and puts the right sound on the FX rack:
 *
 *  - a playlist wired to a preset → that preset, faded in;
 *  - anything else → the user's own settings, faded back;
 *  - a preset tried from its desktop icon (audition) → that preset, for the
 *    current song only.
 *
 * It moves the rack's knobs through the same setters a hand on the slider
 * uses, so the audio engine never learns presets exist (see
 * memory/extending-safely: no edit to the playback path).
 *
 * Knob changes made while a preset plays are temporary: the next song puts
 * the preset back. The user's own settings are snapshotted into the store's
 * `base` before the first preset takes over and restored when it lets go.
 */

/** The slice of the player this needs. */
export interface FxPlayer {
  activeSource: { kind: string; key: string } | null;
  currentTrack?: { id: string } | null;
  eq: { bass: number; mid: number; treble: number };
  distortion: number;
  reverb: number;
  delay: number;
  delayTime: number;
  stereoWidth: number;
  updateEq: (band: 'bass' | 'mid' | 'treble', v: number) => void;
  updateDistortion: (v: number) => void;
  setReverb: (v: number) => void;
  setDelay: (v: number) => void;
  setDelayTime: (v: number) => void;
  setStereoWidth: (v: number) => void;
}

/** How long a sound change takes. A jump in reverb/drive sounds like a glitch. */
const GLIDE_MS = 500;
const STEP_MS = 30;

export function readFxValues(p: FxPlayer): FxValues {
  return {
    bass: p.eq.bass, mid: p.eq.mid, treble: p.eq.treble,
    drive: p.distortion, reverb: p.reverb, delay: p.delay,
    delayTime: p.delayTime, width: p.stereoWidth,
  };
}

export function useFxAutoApply(player: FxPlayer) {
  const store = useFxStore();
  const trackId = player.currentTrack?.id ?? null;
  const source = player.activeSource;

  // Live copies for the timer callbacks.
  const playerRef = React.useRef(player);
  playerRef.current = player;

  const timerRef = React.useRef<number | null>(null);
  const stopGlide = () => {
    if (timerRef.current !== null) { clearInterval(timerRef.current); timerRef.current = null; }
  };
  React.useEffect(() => stopGlide, []);

  // Push values onto the rack, touching only the knobs that change (the drive
  // setter rebuilds its curve every call).
  const lastRef = React.useRef<FxValues | null>(null);
  const apply = (v: FxValues) => {
    const p = playerRef.current;
    const prev = lastRef.current ?? readFxValues(p);
    if (v.bass !== prev.bass) p.updateEq('bass', v.bass);
    if (v.mid !== prev.mid) p.updateEq('mid', v.mid);
    if (v.treble !== prev.treble) p.updateEq('treble', v.treble);
    if (v.drive !== prev.drive) p.updateDistortion(v.drive);
    if (v.reverb !== prev.reverb) p.setReverb(v.reverb);
    if (v.delay !== prev.delay) p.setDelay(v.delay);
    if (v.delayTime !== prev.delayTime) p.setDelayTime(v.delayTime);
    if (v.width !== prev.width) p.setStereoWidth(v.width);
    lastRef.current = v;
  };

  const glideTo = (target: FxValues) => {
    stopGlide();
    const from = readFxValues(playerRef.current);
    lastRef.current = from;
    if (sameValues(from, target)) return;
    const started = Date.now();
    // setInterval, not rAF: rAF is frozen while the window is hidden, and the
    // sound has to change with the song even then.
    timerRef.current = window.setInterval(() => {
      const t = (Date.now() - started) / GLIDE_MS;
      if (t >= 1) {
        stopGlide();
        apply(target);
        lastRef.current = null;
        return;
      }
      apply(lerpValues(from, target, t));
    }, STEP_MS);
  };

  // An audition lasts one song: a new track ends it.
  const prevTrackRef = React.useRef(trackId);
  React.useEffect(() => {
    if (prevTrackRef.current !== trackId && fxStore.get().audition) fxStore.setAudition(null);
    prevTrackRef.current = trackId;
  }, [trackId]);

  const auditioned = store.audition ? store.presets.find((p) => p.id === store.audition) ?? null : null;
  const wired = presetForSource(store.presets, store.links, source);
  const target = auditioned ?? wired;
  const playlistId = !auditioned && wired && source ? source.key : undefined;

  // Act when the preset in charge or the song changes — not when a preset is
  // merely renamed or saved, which would wipe the temporary knob changes.
  const key = `${target ? target.id : 'own'}|${auditioned ? 'a' : 'p'}|${trackId ?? ''}`;
  React.useEffect(() => {
    if (target) {
      if (!fxStore.get().base) fxStore.setBase(readFxValues(playerRef.current));
      fxStore.setActive({ presetId: target.id, via: auditioned ? 'audition' : 'playlist', playlistId });
      glideTo(target.values);
    } else {
      fxStore.setActive(null);
      const base = fxStore.get().base;
      if (base) {
        fxStore.setBase(null);
        glideTo(base);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
}
