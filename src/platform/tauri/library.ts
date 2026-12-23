// [library] slice of electronAPI — owned by the library agent.
// Rust side: src-tauri/src/library.rs
import { call, on } from './core';

export const library = {
  selectMusicFolder: (defaultPath?: string) =>
    call<string[]>('select_music_folder', { defaultPath: typeof defaultPath === 'string' && defaultPath ? defaultPath : null }),
  selectMusicFiles: () => call<string[]>('select_music_files'),
  selectVideoFolder: () => call<string[]>('select_video_folder'),
  scanMetadata: (paths: string[]) => call<unknown>('scan_metadata', { paths }),
  onImportProgress: (cb: (progress: unknown) => void) => on('import-progress', cb),
  watchFolders: (paths: string[]) => call<void>('watch_folders', { paths: Array.isArray(paths) ? paths : [] }),
  onFoldersChanged: (cb: (paths: string[]) => void) => on('folders-changed', cb),
};
