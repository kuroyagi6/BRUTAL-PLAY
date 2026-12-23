//! [drive] Port of electron/googleAuth.cjs and electron/googleDrive.cjs — the
//! EXPERIMENTAL Google Drive layer (Phase 2 of the cloud sources).
//!
//! Phase 1 (cloudMounts, in [media]) reads Drive's already-synced folder and
//! needs no login. This module exists only for what that cannot do: reach files
//! that live in the Google account but were never downloaded to disk.
//!
//! - `auth`:  loopback OAuth (RFC 8252 + PKCE) in the user's REAL browser, the
//!   encrypted store, access-token refresh. Google blocks OAuth inside embedded
//!   webviews (`disallowed_useragent`), so never "improve" this by opening the
//!   consent page in a Tauri window.
//! - `api`:   files.list paging and alt=media downloads into a visible folder,
//!   which the renderer then hands to the ORDINARY importer, so Drive tracks
//!   become plain local tracks and the audio engine never learns Drive exists.
//! - `vault`: Windows DPAPI (CurrentUser) in place of Electron's safeStorage.
//!   Electron's safeStorage file is not read, so existing users reconnect once.
//!
//! The client id/secret is the USER'S own (Desktop OAuth clients are not
//! confidential, RFC 8252 §8.5), stored encrypted next to the refresh token.
//! Nothing sensitive is written in plaintext, and nothing here logs a token or
//! a secret.

mod api;
mod auth;
mod js;
mod vault;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tauri::{App, AppHandle, Emitter, EventTarget, Manager, WebviewWindow};

pub use api::{DownloadResult, DriveDownloadProgress};
pub use auth::DriveStatus;

/// Encrypted store file inside `app_data_dir()`. A different name from
/// Electron's `google-drive-auth.bin` on purpose: that file is safeStorage
/// ciphertext, and if the two data folders ever coincided this module must not
/// overwrite it.
const STORE_FILE: &str = "google-drive-auth.dpapi";

/// How long to wait for the user to finish signing in before giving up.
const CONSENT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Per-page budget for files.list (token refresh + request + body), like the
/// JS AbortController timer.
const LIST_TIMEOUT: Duration = Duration::from_secs(20);

/// Google's endpoints. Injected so the tests can point every call at a mock.
#[derive(Clone, Debug)]
pub(crate) struct Endpoints {
    pub auth: String,
    pub token: String,
    pub revoke: String,
    pub userinfo: String,
    pub files: String,
}

impl Endpoints {
    pub(crate) fn google() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            userinfo: "https://www.googleapis.com/oauth2/v2/userinfo".into(),
            files: "https://www.googleapis.com/drive/v3/files".into(),
        }
    }
}

/// In-memory access token. Never persisted (same as the JS).
#[derive(Clone, Debug)]
pub(crate) struct AccessToken {
    pub token: String,
    /// Epoch milliseconds as f64, so a non-numeric `expires_in` yields NaN and
    /// always refreshes, exactly like the JS arithmetic.
    pub expires_at: f64,
}

/// Everything the commands share. One instance lives in Tauri state.
pub(crate) struct Drive {
    pub ep: Endpoints,
    /// None only if Tauri could not resolve app_data_dir.
    pub store_path: Option<PathBuf>,
    /// None only if neither the Music folder nor the home folder resolved.
    pub download_dir: Option<PathBuf>,
    pub vault: vault::Vault,
    pub http: reqwest::Client,
    pub access: Mutex<Option<AccessToken>>,
    pub consent_timeout: Duration,
    pub list_timeout: Duration,
}

impl Drive {
    pub(crate) fn new(
        ep: Endpoints,
        store_path: Option<PathBuf>,
        download_dir: Option<PathBuf>,
        vault: vault::Vault,
        http: reqwest::Client,
    ) -> Self {
        Self {
            ep,
            store_path,
            download_dir,
            vault,
            http,
            access: Mutex::new(None),
            consent_timeout: CONSENT_TIMEOUT,
            list_timeout: LIST_TIMEOUT,
        }
    }
}

/// Mirrors Node's fetch (undici) defaults closely enough: 10 s to connect, a
/// 300 s idle limit on headers/body, no overall cap (a big download may take
/// as long as it needs).
pub(crate) fn http_client(no_proxy: bool) -> reqwest::Client {
    let mut b = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(300));
    if no_proxy {
        b = b.no_proxy();
    }
    b.build().unwrap_or_else(|e| {
        log::warn!("[drive] http client fell back to defaults: {e}");
        reqwest::Client::new()
    })
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let paths = app.path();
    let store_path = match paths.app_data_dir() {
        Ok(d) => Some(d.join(STORE_FILE)),
        Err(e) => {
            log::warn!("[drive] no app data dir, Drive sign-in can't be saved: {e}");
            None
        }
    };
    // Electron: app.getPath('music') = the Music known folder.
    let download_dir = paths
        .audio_dir()
        .or_else(|_| paths.home_dir().map(|h| h.join("Music")))
        .ok()
        .map(|m| m.join("BrutalPlayer").join("Google Drive"));
    app.manage(Arc::new(Drive::new(
        Endpoints::google(),
        store_path,
        download_dir,
        vault::Vault::dpapi(),
        http_client(false),
    )));
    Ok(())
}

fn core(app: &AppHandle) -> Result<Arc<Drive>, String> {
    app.try_state::<Arc<Drive>>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| "Google Drive is not initialised".to_string())
}

/// `evt.sender.send` equivalent: only listeners registered on THIS webview
/// window (drive.ts listens via getCurrentWebviewWindow()) receive it.
fn emit_here<S: serde::Serialize + Clone>(window: &WebviewWindow, event: &str, payload: S) {
    let target = EventTarget::webview_window(window.label());
    if let Err(e) = window.emit_to(target, event, payload) {
        log::debug!("[drive] emit {event} failed: {e}");
    }
}

#[tauri::command]
pub async fn drive_status(app: AppHandle) -> Result<DriveStatus, String> {
    Ok(core(&app)?.status())
}

/// Args are loose JSON so a missing/null id gets the JS message
/// ('Client ID is required') instead of a Tauri deserialisation error.
#[tauri::command]
pub async fn drive_set_credentials(
    app: AppHandle,
    client_id: Option<Value>,
    client_secret: Option<Value>,
) -> Result<DriveStatus, String> {
    core(&app)?.set_credentials(client_id.as_ref(), client_secret.as_ref())
}

#[tauri::command]
pub async fn drive_connect(app: AppHandle) -> Result<DriveStatus, String> {
    core(&app)?.connect(auth::open_in_browser).await
}

#[tauri::command]
pub async fn drive_disconnect(app: AppHandle) -> Result<DriveStatus, String> {
    core(&app)?.disconnect().await
}

#[tauri::command]
pub async fn drive_forget(app: AppHandle) -> Result<DriveStatus, String> {
    core(&app)?.forget().await
}

/// Walks every page. Emits 'drive-list-progress' (running total) to the
/// calling window after each page.
#[tauri::command]
pub async fn drive_list(window: WebviewWindow) -> Result<Vec<Value>, String> {
    let drive = core(window.app_handle())?;
    drive
        .list_all_media_files(|total| emit_here(&window, "drive-list-progress", total))
        .await
}

/// Downloads into the Drive folder. Emits 'drive-download-progress'
/// `{ done, total, name }` to the calling window before each file and once at
/// the end (`name: null`). One bad file never abandons the rest.
#[tauri::command]
pub async fn drive_download(window: WebviewWindow, files: Vec<Value>) -> Result<DownloadResult, String> {
    let drive = core(window.app_handle())?;
    Ok(drive
        .download_files(&files, |p| emit_here(&window, "drive-download-progress", p))
        .await)
}

#[tauri::command]
pub async fn drive_download_dir(app: AppHandle) -> Result<String, String> {
    core(&app)?.download_dir().map(|d| d.to_string_lossy().into_owned())
}
