// [bus] slice of electronAPI: the player bus, the visualizer stream, the
// cross-window drag session and popped-out windows (electron/preload.cjs).
// Rust side: src-tauri/src/bus.rs
//
// Everything is a plain command/event except visualizer FRAMES, which are
// binary at ~30fps: the engine posts each packed frame as a raw request body
// (`invoke(cmd, Uint8Array)`), and each listening window receives raw bytes
// over one Tauri Channel. Neither direction goes through JSON.
import { Channel, invoke } from '@tauri-apps/api/core';
import { call, fire, on } from './core';

// ─── Visualizer frames ───────────────────────────────────────────────────────

let frameWarned = false;

/** Engine side: one frame per call, sent as the raw request body. */
function publishVizFrame(buf: ArrayLike<number>): void {
  const bytes = buf instanceof Uint8Array ? buf : Uint8Array.from(buf);
  invoke('viz_frame', bytes).catch((e: unknown) => {
    // 30 calls a second: say it once, not 30 times a second.
    if (!frameWarned) {
      frameWarned = true;
      console.warn('[tauri] viz_frame failed:', e);
    }
  });
}

/**
 * This window's frame listeners share ONE channel, registered with Rust when
 * the first listener arrives and dropped when the last one leaves, like
 * ipcRenderer.on/removeListener on the `viz:frame` channel.
 */
const frameListeners = new Set<(buf: Uint8Array) => void>();
let frameChannel: Channel<ArrayBuffer | number[]> | null = null;

function toBytes(msg: ArrayBuffer | ArrayBufferView | number[]): Uint8Array {
  if (msg instanceof ArrayBuffer) return new Uint8Array(msg);
  if (ArrayBuffer.isView(msg)) return new Uint8Array(msg.buffer, msg.byteOffset, msg.byteLength);
  return Uint8Array.from(msg);
}

function onVizFrame(cb: (buf: Uint8Array) => void): () => void {
  frameListeners.add(cb);
  if (!frameChannel) {
    const channel = new Channel<ArrayBuffer | number[]>((msg) => {
      // Ignore stragglers for a channel this window already let go of.
      if (frameChannel !== channel) return;
      const buf = toBytes(msg);
      for (const l of frameListeners) l(buf);
    });
    frameChannel = channel;
    fire('viz_listen', { channel });
  }
  let active = true;
  return () => {
    if (!active) return;
    active = false;
    frameListeners.delete(cb);
    if (frameListeners.size === 0 && frameChannel) {
      // The id lets Rust ignore this if a newer channel already replaced it.
      fire('viz_unlisten', { id: frameChannel.id });
      frameChannel = null;
    }
  };
}

export const bus = {
  // Player bus
  playerPublish: (snapshot: unknown) => fire('player_publish', { snapshot }),
  onPlayerSnapshot: (cb: (snapshot: unknown) => void) => on('player:snapshot', cb),
  playerPublishProgress: (patch: unknown) => fire('player_progress', { patch }),
  onPlayerProgress: (cb: (patch: unknown) => void) => on('player:progress', cb),
  playerCommand: (cmd: unknown) => fire('player_command', { cmd }),
  onPlayerCommand: (cb: (cmd: unknown) => void) => on('player:command', cb),
  playerRequestSnapshot: () => call<unknown>('player_request_snapshot'),

  // Visualizer stream
  vizSubscribe: () => fire('viz_subscribe'),
  vizUnsubscribe: () => fire('viz_unsubscribe'),
  onVizDemand: (cb: (active: boolean) => void) => on('viz:demand', cb),
  publishVizFrame,
  onVizFrame,

  // Cross-window drag session
  dndBegin: (trackId: string) => fire('dnd_begin', { trackId: trackId || null }),
  dndEnd: () => fire('dnd_end'),
  onDndActive: (cb: (trackId: string | null) => void) => on('dnd:active', cb),
  dndRequest: () => call<string | null>('dnd_request'),

  // Popped-out windows
  windowOpen: (id: string) => call<void>('window_open', { id }),
  windowClose: (id: string) => fire('window_close', { id }),
  onWindowList: (cb: (ids: string[]) => void) => on('window:list', cb),
  windowRequestList: () => call<string[]>('window_request_list'),
  windowDock: (id: string) => fire('window_dock', { id }),
  onWindowDock: (cb: (id: string) => void) => on('window:dock', cb),
};
