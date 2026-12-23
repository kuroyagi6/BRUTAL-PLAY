//! [bus] Port of the cross-window hub in electron/main.cjs: the PLAYER BUS
//! relay (+ cached snapshot), the visualizer stream (demand + frames), the
//! cross-window drag session, and popped-out windows (open/close/list/dock).
//! STUB — owned by the bus agent. Keep the command signatures in step with
//! src/platform/tauri/bus.ts.
#![allow(unused)]

use serde_json::Value;
use tauri::{App, AppHandle, Webview};

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[tauri::command]
pub async fn player_publish(app: AppHandle, snapshot: Value) {}

#[tauri::command]
pub async fn player_progress(app: AppHandle, patch: Value) {}

#[tauri::command]
pub async fn player_command(app: AppHandle, cmd: Value) {}

#[tauri::command]
pub async fn player_request_snapshot(app: AppHandle) -> Value {
    Value::Null
}

#[tauri::command]
pub async fn viz_subscribe(app: AppHandle, webview: Webview) {}

#[tauri::command]
pub async fn viz_unsubscribe(app: AppHandle, webview: Webview) {}

#[tauri::command]
pub async fn viz_frame(app: AppHandle, frame: Value) {}

#[tauri::command]
pub async fn dnd_begin(app: AppHandle, track_id: Option<String>) {}

#[tauri::command]
pub async fn dnd_end(app: AppHandle) {}

#[tauri::command]
pub async fn dnd_request(app: AppHandle) -> Option<String> {
    None
}

#[tauri::command]
pub async fn window_open(app: AppHandle, id: String) -> Result<(), String> {
    Err("window_open: not implemented".into())
}

#[tauri::command]
pub async fn window_close(app: AppHandle, id: String) {}

#[tauri::command]
pub async fn window_request_list(app: AppHandle) -> Vec<String> {
    Vec::new()
}

#[tauri::command]
pub async fn window_dock(app: AppHandle, id: String) {}
