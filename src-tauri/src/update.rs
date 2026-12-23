//! [ship] Port of electron/autoUpdate.cjs (electron-updater → Tauri updater).
//! STUB — owned by the ship agent. Keep the command signatures in step with
//! src/platform/tauri/update.ts. Emits 'update:status' { state, version?,
//! percent?, message? } like the Electron version.
#![allow(unused)]

use serde_json::Value;
use tauri::{App, AppHandle};

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Value, String> {
    Ok(Value::Null)
}

#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<Value, String> {
    Ok(Value::Null)
}
