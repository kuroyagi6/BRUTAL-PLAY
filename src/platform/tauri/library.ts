// [library] slice of electronAPI — owned by the library agent.
// Rust side: src-tauri/src/library.rs (+ src-tauri/src/library/*).
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { call } from './core';

/** One scan_metadata result, shaped exactly like electron/scanMetadata.cjs `extract()`. */
type ScanEntry = Record<string, unknown> & {
  path: unknown;
  cover?: { data: Uint8Array; format: string; hash: string };
};

/**
 * scan_metadata answers with one binary frame so cover art travels as raw bytes:
 * [u32 LE json length][JSON array][cover bytes], each `cover` in the JSON being
 * { format, hash, offset, length } into the trailing bytes. Rebuild the object
 * Electron's structured clone produced: cover.data is a Uint8Array (the renderer
 * does `new Blob([cover.data])`, so a number[] would be stringified).
 */
function decodeScan(raw: unknown): ScanEntry[] {
  let bytes: Uint8Array;
  if (raw instanceof ArrayBuffer) bytes = new Uint8Array(raw);
  else if (ArrayBuffer.isView(raw)) bytes = new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
  else if (Array.isArray(raw)) bytes = Uint8Array.from(raw as number[]);
  else return [];
  if (bytes.byteLength < 4) return [];
  const jsonLen = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint32(0, true);
  const list = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + jsonLen))) as ScanEntry[];
  const base = 4 + jsonLen;
  for (const entry of list) {
    const c = entry.cover as unknown as { format: string; hash: string; offset: number; length: number } | undefined;
    if (c && typeof c.offset === 'number') {
      // slice() copies, so a kept cover doesn't pin the whole response buffer.
      const data = bytes.slice(base + c.offset, base + c.offset + c.length);
      entry.cover = { data, format: c.format, hash: c.hash };
    }
  }
  return list;
}

/**
 * Like core.ts `on`, but only for events addressed to THIS window. Electron sent
 * import-progress / folders-changed to the calling webContents alone; a Tauri
 * listener with the default `Any` target would also hear emit_to(other window),
 * so a popped-out window's import would drive this window's progress bar.
 */
function onSelf<T>(event: string, cb: (payload: T) => void): () => void {
  let unlisten: (() => void) | null = null;
  let disposed = false;
  listen<T>(event, (e) => cb(e.payload), { target: getCurrentWebview().label }).then(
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

export const library = {
  selectMusicFolder: (defaultPath?: string) =>
    call<string[]>('select_music_folder', { defaultPath: typeof defaultPath === 'string' && defaultPath ? defaultPath : null }),
  selectMusicFiles: () => call<string[]>('select_music_files'),
  selectVideoFolder: () => call<string[]>('select_video_folder'),
  // `if (!Array.isArray(paths) || paths.length === 0) return []`
  scanMetadata: (paths: string[]): Promise<ScanEntry[]> =>
    !Array.isArray(paths) || paths.length === 0
      ? Promise.resolve([])
      : call<unknown>('scan_metadata', { paths }).then(decodeScan),
  onImportProgress: (cb: (progress: { done: number; total: number }) => void) => onSelf('import-progress', cb),
  watchFolders: (paths: string[]) => call<void>('watch_folders', { paths: Array.isArray(paths) ? paths : [] }),
  onFoldersChanged: (cb: (paths: string[]) => void) => onSelf('folders-changed', cb),
};
