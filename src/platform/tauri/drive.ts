// [drive] slice of electronAPI — owned by the drive agent.
// Rust side: src-tauri/src/drive.rs
import { call, on } from './core';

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
  onDriveListProgress: (cb: (total: number) => void) => on('drive-list-progress', cb),
  onDriveDownloadProgress: (cb: (progress: unknown) => void) => on('drive-download-progress', cb),
};
