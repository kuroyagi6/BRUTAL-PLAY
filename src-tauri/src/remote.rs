//! [remote] Port of electron/remoteServer.cjs + electron/remotePage.cjs and the
//! remote-* IPC handlers / PIN + device persistence in electron/main.cjs.
//! STUB — owned by the remote agent. Keep the command signatures in step with
//! src/platform/tauri/remote.ts.
#![allow(unused)]

use serde_json::{json, Value};
use tauri::{App, AppHandle};

fn stopped() -> Value {
    json!({ "running": false, "port": null, "ip": null, "url": null })
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Mirrors main.cjs 'before-quit': stop the server.
pub fn shutdown(app: &AppHandle) {}

#[tauri::command]
pub async fn remote_start(app: AppHandle) -> Result<Value, String> {
    Ok(json!({ "running": false, "port": null, "ip": null, "url": null, "error": "remote: not implemented" }))
}

#[tauri::command]
pub async fn remote_stop(app: AppHandle) -> Result<Value, String> {
    Ok(stopped())
}

#[tauri::command]
pub async fn remote_status(app: AppHandle) -> Result<Value, String> {
    Ok(stopped())
}

/// Fire-and-forget (Electron used ipcRenderer.send).
#[tauri::command]
pub async fn remote_set_library(app: AppHandle, entries: Value) {}

#[tauri::command]
pub async fn remote_set_videos(app: AppHandle, entries: Value) {}

#[tauri::command]
pub async fn remote_push_state(app: AppHandle, state: Value) {}

#[tauri::command]
pub async fn remote_devices(app: AppHandle) -> Result<Value, String> {
    Ok(json!([]))
}

#[tauri::command]
pub async fn remote_trust(app: AppHandle, id: String, trusted: bool) -> Result<Value, String> {
    Ok(json!(false))
}

#[tauri::command]
pub async fn remote_kick(app: AppHandle, id: String) -> Result<Value, String> {
    Ok(json!(false))
}
