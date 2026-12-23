//! [library] Port of the three open-dialog handlers in electron/main.cjs,
//! electron/folderWatcher.cjs (collectAudioFiles / collectVideoFiles / the
//! watcher) and electron/scanMetadata.cjs.
//! STUB — owned by the library agent. Keep the command signatures in step with
//! src/platform/tauri/library.ts.
#![allow(unused)]

use serde_json::Value;
use tauri::{App, AppHandle, WebviewWindow};

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Mirrors main.cjs 'before-quit': close every watcher.
pub fn shutdown(app: &AppHandle) {}

/// Electron: 'select-music-folder' — recursive audio paths under the picked folders.
#[tauri::command]
pub async fn select_music_folder(app: AppHandle, default_path: Option<String>) -> Result<Vec<String>, String> {
    Err("select_music_folder: not implemented".into())
}

/// Electron: 'select-music-files'.
#[tauri::command]
pub async fn select_music_files(app: AppHandle) -> Result<Vec<String>, String> {
    Err("select_music_files: not implemented".into())
}

/// Electron: 'select-video-folder' — recursive video paths.
#[tauri::command]
pub async fn select_video_folder(app: AppHandle) -> Result<Vec<String>, String> {
    Err("select_video_folder: not implemented".into())
}

/// Electron: 'scan-metadata' — emits 'import-progress' to the calling window.
#[tauri::command]
pub async fn scan_metadata(window: WebviewWindow, paths: Vec<String>) -> Result<Value, String> {
    Err("scan_metadata: not implemented".into())
}

/// Electron: 'watch-folders' — replaces the watched set; emits 'folders-changed'.
#[tauri::command]
pub async fn watch_folders(window: WebviewWindow, paths: Vec<String>) -> Result<(), String> {
    Err("watch_folders: not implemented".into())
}
