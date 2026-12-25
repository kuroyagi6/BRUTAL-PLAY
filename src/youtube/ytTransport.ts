// The YouTube player's live state, and a way to send it commands, shared with
// the dock and the OS media keys.
//
// The player is YouTube's own iframe, so the audio engine can't see it. The
// iframe reports its state over postMessage (`infoDelivery`: time, duration,
// title, channel, playing/paused), YouTubePlayerWindow publishes that here, and
// App reads it to decide who the dock and media keys control: whichever of
// music and YouTube started playing most recently ("owner").
//
// A module store (not React state in App) so the 4×/second time updates only
// re-render what subscribes, and so the window can register its command sender
// without threading callbacks through App.
import { useSyncExternalStore } from 'react';

export interface YtTransportState {
  /** A YouTube item is loaded in the player window. */
  active: boolean;
  playing: boolean;
  /** Title / channel of the clip actually playing (a playlist's current video). */
  title: string;
  channel: string;
  videoId: string;
  currentTime: number;
  duration: number;
  /** Who the dock + media keys follow: whoever started playing last. */
  owner: 'music' | 'youtube';
}

const IDLE: YtTransportState = {
  active: false,
  playing: false,
  title: '',
  channel: '',
  videoId: '',
  currentTime: 0,
  duration: 0,
  owner: 'music',
};

let state: YtTransportState = IDLE;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((l) => l());
}

// After we pause the player, its next report or two can still say "playing".
// Ignore those for a moment so a stale report can't grab the dock back (and
// pause the song the user just started).
const PAUSE_HOLD_MS = 1500;
let pauseHoldUntil = 0;

export function publishYt(patch: Partial<YtTransportState>) {
  if (patch.playing === true && Date.now() < pauseHoldUntil) {
    const { playing: _p, owner: _o, ...rest } = patch;
    patch = rest;
  }
  let changed = false;
  for (const k of Object.keys(patch) as (keyof YtTransportState)[]) {
    if (state[k] !== patch[k]) {
      changed = true;
      break;
    }
  }
  if (!changed) return;
  state = { ...state, ...patch };
  emit();
}

/** The player window closed or unloaded its item. */
export function resetYt() {
  pauseHoldUntil = 0;
  if (state === IDLE) return;
  state = IDLE;
  emit();
}

export function getYt(): YtTransportState {
  return state;
}

export function useYtTransport(): YtTransportState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
    () => state
  );
}

// ── Commands ────────────────────────────────────────────────────────────────
// The IFrame player accepts `{event:'command', func, args}` over postMessage.
// The window registers the function that posts to its iframe.

export type YtFunc = 'playVideo' | 'pauseVideo' | 'nextVideo' | 'previousVideo' | 'seekTo';

let sender: ((func: YtFunc, args: unknown[]) => void) | null = null;

export function setYtSender(fn: ((func: YtFunc, args: unknown[]) => void) | null) {
  sender = fn;
}

export function ytCommand(func: YtFunc, ...args: unknown[]) {
  sender?.(func, args);
  if (func === 'pauseVideo') pauseHoldUntil = Date.now() + PAUSE_HOLD_MS;
  if (func === 'playVideo') pauseHoldUntil = 0;
  // Reflect play/pause at once; the iframe confirms a moment later.
  if (func === 'playVideo') publishYt({ playing: true, owner: 'youtube' });
  if (func === 'pauseVideo') publishYt({ playing: false });
  if (func === 'seekTo' && typeof args[0] === 'number') publishYt({ currentTime: args[0] });
}
