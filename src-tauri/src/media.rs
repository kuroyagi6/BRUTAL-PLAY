//! [media] Port of electron/localMediaProtocol.cjs, the read/warm/check IPC
//! handlers in electron/main.cjs, and electron/cloudMounts.cjs.
//! STUB — owned by the media agent. Keep the command signatures in step with
//! src/platform/tauri/media.ts.
#![allow(unused)]

use serde_json::Value;
use tauri::{App, AppHandle, Builder, Wry};

/// Register the `local-media` URI scheme on the builder (must happen before
/// `build`). On Windows WebView2 serves it as http://local-media.localhost/…;
/// src/platform/mediaUrl.ts maps stored `local-media:///C:/…` URLs onto that.
pub fn register_protocol(builder: Builder<Wry>) -> Builder<Wry> {
    builder
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Electron: 'read-audio-file' — the whole file as an ArrayBuffer.
#[tauri::command]
pub async fn read_audio_file(path: String) -> Result<tauri::ipc::Response, String> {
    Err("read_audio_file: not implemented".into())
}

/// Electron: 'warm-audio-file' — pull through the OS cache; never throws.
#[tauri::command]
pub async fn warm_audio_file(path: String) -> bool {
    false
}

/// Electron: 'check-paths-exist' — the paths that are currently unreachable.
#[tauri::command]
pub async fn check_paths_exist(paths: Vec<String>) -> Vec<String> {
    Vec::new()
}

/// Electron: 'detect-cloud-mounts' — [{ provider, path, label? }]; never throws.
#[tauri::command]
pub async fn detect_cloud_mounts() -> Vec<Value> {
    Vec::new()
}
