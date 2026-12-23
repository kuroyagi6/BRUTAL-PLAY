// [ship] slice of electronAPI — owned by the ship agent.
// Rust side: src-tauri/src/update.rs
import { call, on } from './core';

export const update = {
  onUpdateStatus: (cb: (status: unknown) => void) => on('update:status', cb),
  updateInstall: () => call<unknown>('update_install'),
  updateCheck: () => call<unknown>('update_check'),
};
