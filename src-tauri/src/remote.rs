//! [remote] Port of electron/remoteServer.cjs + electron/remotePage.cjs and the
//! remote-* IPC handlers / PIN + device persistence in electron/main.cjs.
//!
//! Opt-in: nothing listens until `remote_start`. The server (remote/server.rs)
//! is created lazily on the first start, exactly like main.cjs'
//! `getRemoteServer()`, and keeps its library/devices across stop/start.
//!
//! Persistence lives in `app_data_dir()`: `remote-pin` and
//! `remote-devices.json`, the same names and formats Electron used in its
//! userData. When ours is missing, the Electron copy is imported once
//! (`%APPDATA%\BRUTAL\`, then `%APPDATA%\react-example\`), read-only, so paired
//! phones stay paired and keep their trust.
//!
//! The phone page lives in remote/page.rs. It started as the JS `PAGE` string;
//! with the Electron source removed, page.rs is now the one to edit.

mod awake;
mod page;
mod server;
mod tailnet;
mod transcode;
mod video;
#[cfg(test)]
mod tests;

use std::fs;
use std::io::ErrorKind;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde_json::{json, Value};
use tauri::{App, AppHandle, Emitter, Manager};

use server::{js_truthy, valid_pin, Config, RemoteServer, PORT_CANDIDATES};

const PIN_FILE: &str = "remote-pin";
const DEVICES_FILE: &str = "remote-devices.json";
/// Electron userData folder names, newest first (productName, then the old
/// package.json name the dev builds used).
const LEGACY_DIRS: [&str; 2] = ["BRUTAL", "react-example"];

#[derive(Default)]
pub struct RemoteState {
    server: OnceLock<Arc<RemoteServer>>,
    init: tokio::sync::Mutex<()>,
}

fn stopped() -> Value {
    json!({ "running": false, "port": null, "ip": null, "url": null })
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(RemoteState::default()); // state only: no socket until remote_start
    Ok(())
}

/// Mirrors main.cjs 'before-quit': stop the server.
pub fn shutdown(app: &AppHandle) {
    if let Some(s) = existing(app) {
        s.stop_now();
    }
}

fn existing(app: &AppHandle) -> Option<Arc<RemoteServer>> {
    app.try_state::<RemoteState>()?.server.get().cloned()
}

/// getRemoteServer(): create on first use with the persisted PIN + devices.
async fn server_or_create(app: &AppHandle) -> Result<Arc<RemoteServer>, String> {
    let state = app.try_state::<RemoteState>().ok_or("remote: not initialised")?;
    if let Some(s) = state.server.get() {
        return Ok(s.clone());
    }
    let _guard = state.init.lock().await;
    if let Some(s) = state.server.get() {
        return Ok(s.clone());
    }
    let handle = app.clone();
    let cfg = tauri::async_runtime::spawn_blocking(move || build_config(handle))
        .await
        .map_err(|e| e.to_string())?;
    let server = RemoteServer::new(cfg)?;
    let _ = state.server.set(server.clone());
    Ok(server)
}

fn build_config(app: AppHandle) -> Config {
    let data_dir = app.path().app_data_dir().ok();
    let legacy = legacy_dirs(&app, data_dir.as_deref());
    let pin = data_dir.as_deref().and_then(|d| load_or_create_pin(d, &legacy));
    let devices = data_dir
        .as_deref()
        .map(|d| load_devices(d, &legacy))
        .unwrap_or_default();
    let emitter = app.clone();
    Config {
        pin,
        devices,
        devices_file: data_dir.map(|d| d.join(DEVICES_FILE)),
        // Binds 0.0.0.0 so the hotspot peer can reach it.
        host: Ipv4Addr::UNSPECIFIED.into(),
        ports: PORT_CANDIDATES.to_vec(),
        resolve: crate::paths::resolve_existing_path,
        // Phone commands go to the main window only.
        on_command: Box::new(move |cmd| {
            // "Play on the PC screen" is for watching: bring BRUTAL forward.
            if cmd.get("type").and_then(Value::as_str) == Some("playVideo") {
                if let Some(w) = emitter.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            if let Err(e) = emitter.emit_to("main", "remote-command", cmd) {
                log::error!("remote command failed: {e}");
            }
        }),
    }
}

/// Electron's userData folders (`%APPDATA%\<name>` on Windows), never our own.
fn legacy_dirs(app: &AppHandle, ours: Option<&Path>) -> Vec<PathBuf> {
    let base = if cfg!(target_os = "linux") {
        app.path().config_dir()
    } else {
        app.path().data_dir()
    };
    let Ok(base) = base else {
        return Vec::new();
    };
    legacy_dirs_in(&base, ours)
}

fn legacy_dirs_in(base: &Path, ours: Option<&Path>) -> Vec<PathBuf> {
    LEGACY_DIRS
        .iter()
        .map(|n| base.join(n))
        .filter(|d| !ours.is_some_and(|o| same_dir(o, d)))
        .collect()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// loadOrCreateRemotePin(): read ours; if missing, import Electron's; else make
/// one. Returns None if it can't be persisted (the server then uses an
/// ephemeral PIN), as the JS did.
fn load_or_create_pin(dir: &Path, legacy: &[PathBuf]) -> Option<String> {
    let file = dir.join(PIN_FILE);
    let mut pin = None;
    match fs::read_to_string(&file) {
        Ok(s) if valid_pin(s.trim()) => return Some(s.trim().to_owned()),
        Ok(_) => {} // corrupt: replace it, like the JS
        Err(e) if e.kind() == ErrorKind::NotFound => {
            pin = legacy.iter().find_map(|d| {
                let s = fs::read_to_string(d.join(PIN_FILE)).ok()?;
                let s = s.trim();
                valid_pin(s).then(|| s.to_owned())
            });
        }
        Err(_) => {}
    }
    let pin = match pin {
        Some(p) => p,
        None => server::random_pin()?,
    };
    if let Err(e) = fs::create_dir_all(dir).and_then(|_| fs::write(&file, &pin)) {
        log::error!("Could not persist remote PIN: {e}");
        return None;
    }
    Some(pin)
}

/// loadRemoteDevices(): `{ devices: [...] }` from ours; if ours is missing,
/// from Electron's, copied into ours so the import happens once.
fn load_devices(dir: &Path, legacy: &[PathBuf]) -> Vec<Value> {
    let file = dir.join(DEVICES_FILE);
    if file.exists() {
        return read_devices_file(&file).unwrap_or_default();
    }
    for d in legacy {
        if let Some(list) = read_devices_file(&d.join(DEVICES_FILE)) {
            let body = json!({ "devices": list }).to_string();
            if let Err(e) = fs::create_dir_all(dir).and_then(|_| fs::write(&file, body)) {
                log::error!("Could not persist remote devices: {e}");
            }
            return list;
        }
    }
    Vec::new()
}

fn read_devices_file(path: &Path) -> Option<Vec<Value>> {
    let j: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    j.get("devices")?.as_array().cloned()
}

// ── commands (all no-ops until the user enables the remote) ─────────────────

#[tauri::command]
pub async fn remote_start(app: AppHandle) -> Result<Value, String> {
    let started = match server_or_create(&app).await {
        Ok(s) => s.start().await,
        Err(e) => Err(e),
    };
    Ok(started.unwrap_or_else(|e| {
        log::error!("Remote server failed to start: {e}");
        json!({ "running": false, "port": null, "ip": null, "url": null, "error": e })
    }))
}

#[tauri::command]
pub async fn remote_stop(app: AppHandle) -> Result<Value, String> {
    if let Some(s) = existing(&app) {
        s.stop().await;
    }
    Ok(stopped())
}

#[tauri::command]
pub async fn remote_status(app: AppHandle) -> Result<Value, String> {
    Ok(existing(&app).map(|s| s.status()).unwrap_or_else(stopped))
}

/// Fire-and-forget (Electron used ipcRenderer.send).
#[tauri::command]
pub async fn remote_set_library(app: AppHandle, entries: Option<Value>) {
    if let Some(s) = existing(&app) {
        s.set_library(entries.as_ref());
    }
}

#[tauri::command]
pub async fn remote_set_videos(app: AppHandle, entries: Option<Value>) {
    if let Some(s) = existing(&app) {
        s.set_video_library(entries.as_ref());
    }
}

#[tauri::command]
pub async fn remote_push_state(app: AppHandle, state: Option<Value>) {
    if let Some(s) = existing(&app) {
        s.push_state(state);
    }
}

#[tauri::command]
pub async fn remote_devices(app: AppHandle) -> Result<Value, String> {
    Ok(Value::Array(existing(&app).map(|s| s.list_devices()).unwrap_or_default()))
}

#[tauri::command]
pub async fn remote_trust(app: AppHandle, id: Option<Value>, trusted: Option<Value>) -> Result<Value, String> {
    let (Some(s), Some(id)) = (existing(&app), id.as_ref().and_then(Value::as_str)) else {
        return Ok(json!(false));
    };
    let trusted = trusted.as_ref().is_some_and(js_truthy);
    Ok(json!(s.set_trusted(id, trusted).await))
}

#[tauri::command]
pub async fn remote_kick(app: AppHandle, id: Option<Value>) -> Result<Value, String> {
    let (Some(s), Some(id)) = (existing(&app), id.as_ref().and_then(Value::as_str)) else {
        return Ok(json!(false));
    };
    Ok(json!(s.kick(id).await))
}
