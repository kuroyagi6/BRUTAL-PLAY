//! [net] Port of electron/httpGet.cjs and electron/icyMetadata.cjs.
//! STUB — owned by the net agent. Keep the command signatures in step with
//! src/platform/tauri/net.ts.
#![allow(unused)]

use serde_json::Value;
use tauri::App;

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Electron: 'http-get-json' — allowlisted host, UA, per-host throttle,
/// optional { bearer }. Rejects with "HTTP <status>" etc. like the JS.
#[tauri::command]
pub async fn http_get_json(url: String, opts: Option<Value>) -> Result<Value, String> {
    Err("http_get_json: not implemented".into())
}

/// Electron: 'station-metadata' — ICY now-playing; null when unreachable.
#[tauri::command]
pub async fn station_metadata(url: String) -> Result<Value, String> {
    Ok(Value::Null)
}
