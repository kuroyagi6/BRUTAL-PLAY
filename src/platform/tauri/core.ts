// Shared plumbing for the Tauri bridge. Every per-module file in this folder
// builds its slice of the old `window.electronAPI` (electron/preload.cjs) out of
// these three helpers, so the 20+ renderer files that call electronAPI run
// unchanged on Tauri.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/** True inside a Tauri webview (main window or a popped-out one). */
export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * ipcRenderer.invoke equivalent. Electron rejected with an Error; Tauri rejects
 * with whatever the Rust command returned (usually a string). Renderer code
 * reads `e.message`, so normalise every rejection to an Error.
 */
export function call<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return invoke<T>(cmd, args).catch((e: unknown) => {
    throw e instanceof Error ? e : new Error(typeof e === 'string' ? e : JSON.stringify(e));
  });
}

/** ipcRenderer.send equivalent: fire-and-forget, never rejects. */
export function fire(cmd: string, args?: Record<string, unknown>): void {
  invoke(cmd, args).catch((e: unknown) => console.warn(`[tauri] ${cmd} failed:`, e));
}

/**
 * ipcRenderer.on equivalent that returns a SYNCHRONOUS unsubscribe, like every
 * on* bridge in preload.cjs. Tauri's listen() is async, so an unsubscribe that
 * lands before the listener is registered must still tear it down.
 */
export function on<T>(event: string, cb: (payload: T) => void): () => void {
  let unlisten: UnlistenFn | null = null;
  let disposed = false;
  listen<T>(event, (e) => cb(e.payload)).then(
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
