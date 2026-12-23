// [bus] slice of electronAPI — owned by the bus agent.
// Rust side: src-tauri/src/bus.rs
import { call, fire, on } from './core';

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
  // TODO(bus agent): frames are binary at ~30fps; JSON number arrays are a stopgap.
  publishVizFrame: (buf: ArrayLike<number>) => fire('viz_frame', { frame: Array.from(buf) }),
  onVizFrame: (cb: (buf: Uint8Array) => void) => on<number[]>('viz:frame', (a) => cb(Uint8Array.from(a))),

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
