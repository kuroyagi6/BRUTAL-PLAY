// [media] slice of electronAPI — owned by the media agent.
// Rust side: src-tauri/src/media.rs
import { call } from './core';

export const media = {
  readAudioFile: (path: string) => call<ArrayBuffer>('read_audio_file', { path }),
  warmAudioFile: (path: string) => call<boolean>('warm_audio_file', { path }),
  checkPaths: (paths: string[]) => call<string[]>('check_paths_exist', { paths: Array.isArray(paths) ? paths : [] }),
  detectCloudMounts: () => call<unknown[]>('detect_cloud_mounts'),
};
