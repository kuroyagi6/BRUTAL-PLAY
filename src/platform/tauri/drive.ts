// [drive] slice of electronAPI — owned by the drive agent.
// Rust side: src-tauri/src/drive.rs (+ src-tauri/src/drive/*.rs)
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { call } from './core';

/**
 * Like core.ts `on`, but scoped to THIS webview window. Electron sent the Drive
 * progress events with `evt.sender.send` (only the window that asked); the Rust
 * side emits them to the calling window's label, and a plain `listen()` would
 * still hear them from every window, so listen on the current window instead.
 * Returns a synchronous unsubscribe, as every on* bridge in preload.cjs did.
 */
function onThisWindow<T>(event: string, cb: (payload: T) => void): () => void {
  let unlisten: UnlistenFn | null = null;
  let disposed = false;
  getCurrentWebviewWindow()
    .listen<T>(event, (e) => cb(e.payload))
    .then(
      (fn) => {
        if (disposed) fn();
        else unlisten = fn;
      },
      (e) => console.warn(`[tauri] listen ${event} failed:`, e),
    );
  return () => {
    disposed = true;
    if (unlisten) {
      unlisten();
      unlisten = null;
    }
  };
}

export const drive = {
  driveStatus: () => call<unknown>('drive_status'),
  driveSetCredentials: (clientId: string, clientSecret: string) =>
    call<unknown>('drive_set_credentials', { clientId, clientSecret }),
  driveConnect: () => call<unknown>('drive_connect'),
  driveDisconnect: () => call<unknown>('drive_disconnect'),
  driveForget: () => call<unknown>('drive_forget'),
  driveList: () => call<unknown>('drive_list'),
  driveDownload: (files: unknown[]) => call<unknown>('drive_download', { files: Array.isArray(files) ? files : [] }),
  driveDownloadDir: () => call<unknown>('drive_download_dir'),
  onDriveListProgress: (cb: (total: number) => void) => onThisWindow('drive-list-progress', cb),
  onDriveDownloadProgress: (cb: (progress: unknown) => void) => onThisWindow('drive-download-progress', cb),
};
