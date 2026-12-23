// [remote] slice of electronAPI — owned by the remote agent.
// Rust side: src-tauri/src/remote.rs
import { call, fire, on } from './core';

export const remote = {
  remoteStart: () => call<unknown>('remote_start'),
  remoteStop: () => call<unknown>('remote_stop'),
  remoteStatus: () => call<unknown>('remote_status'),
  remoteSetLibrary: (entries: unknown) => fire('remote_set_library', { entries }),
  remoteSetVideos: (entries: unknown) => fire('remote_set_videos', { entries }),
  remotePushState: (state: unknown) => fire('remote_push_state', { state }),
  onRemoteCommand: (cb: (cmd: unknown) => void) => on('remote-command', cb),
  remoteDevices: () => call<unknown>('remote_devices'),
  remoteTrust: (id: string, trusted: boolean) => call<unknown>('remote_trust', { id, trusted }),
  remoteKick: (id: string) => call<unknown>('remote_kick', { id }),
};
