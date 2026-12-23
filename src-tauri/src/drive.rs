//! [drive] Port of electron/googleAuth.cjs and electron/googleDrive.cjs.
//! STUB — owned by the drive agent. Keep the command signatures in step with
//! src/platform/tauri/drive.ts.
#![allow(unused)]

use serde_json::Value;
use tauri::{App, AppHandle, WebviewWindow};

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[tauri::command]
pub async fn drive_status(app: AppHandle) -> Result<Value, String> {
    Err("drive_status: not implemented".into())
}

#[tauri::command]
pub async fn drive_set_credentials(app: AppHandle, client_id: String, client_secret: String) -> Result<Value, String> {
    Err("drive_set_credentials: not implemented".into())
}

#[tauri::command]
pub async fn drive_connect(app: AppHandle) -> Result<Value, String> {
    Err("drive_connect: not implemented".into())
}

#[tauri::command]
pub async fn drive_disconnect(app: AppHandle) -> Result<Value, String> {
    Err("drive_disconnect: not implemented".into())
}

#[tauri::command]
pub async fn drive_forget(app: AppHandle) -> Result<Value, String> {
    Err("drive_forget: not implemented".into())
}

/// Emits 'drive-list-progress' (running total) to the calling window.
#[tauri::command]
pub async fn drive_list(window: WebviewWindow) -> Result<Value, String> {
    Err("drive_list: not implemented".into())
}

/// Emits 'drive-download-progress' to the calling window.
#[tauri::command]
pub async fn drive_download(window: WebviewWindow, files: Vec<Value>) -> Result<Value, String> {
    Err("drive_download: not implemented".into())
}

#[tauri::command]
pub async fn drive_download_dir(app: AppHandle) -> Result<Value, String> {
    Err("drive_download_dir: not implemented".into())
}
