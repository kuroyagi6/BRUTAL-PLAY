//! [ship] Port of electron/autoUpdate.cjs (electron-updater → tauri-plugin-updater).
//!
//! Same contract as the Electron layer:
//! - A hard no-op in debug builds (Electron: when unpackaged). No network, no
//!   filesystem, and the two commands resolve to `null`.
//! - In release builds: check GitHub Releases ~4 s after launch, download a
//!   newer version in the background, and install it when the app quits
//!   ([`shutdown`], called from the `RunEvent::Exit` arm in lib.rs), or right
//!   away when the renderer asks (`update_install`, which relaunches the app).
//! - Every step is broadcast to every window on `update:status`, with the exact
//!   Electron payloads: `{ state: 'checking' | 'available' | 'current' |
//!   'downloading' | 'ready' | 'error', version?, percent?, message? }`.
//!   Playback is never touched.
//!
//! Signing: the updater refuses any package that isn't signed by the key whose
//! public half is `plugins.updater.pubkey` in tauri.conf.json. Until the user
//! replaces the placeholder there with their own key (RELEASING-TAURI.md), the
//! app starts normally, never touches the network for updates, and each check
//! reports one `error` status saying the key isn't configured.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tauri::{App, AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Event name, byte-for-byte the Electron channel.
pub const STATUS_EVENT: &str = "update:status";

/// Electron waited 4 s so the check never competes with first paint and the
/// library load.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(4);

/// Marker in the shipped placeholder pubkey (tauri.conf.json).
const PUBKEY_PLACEHOLDER: &str = "PLACEHOLDER";

/// electron-updater's message when quitAndInstall runs with nothing downloaded.
const NOTHING_TO_INSTALL: &str = "No valid update available, can't quit and install";

const KEY_NOT_CONFIGURED: &str =
    "Updater public key is not configured (plugins.updater.pubkey in tauri.conf.json; see RELEASING-TAURI.md)";

/// One `update:status` payload. Serialises to exactly what autoUpdate.cjs sent:
/// `{ state: 'checking' }`, `{ state: 'available', version }`, …
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Checking,
    Available {
        version: String,
    },
    Current,
    Downloading {
        /// `Math.round(p.percent)`; left out when the server sent no length.
        #[serde(skip_serializing_if = "Option::is_none")]
        percent: Option<u8>,
    },
    Ready {
        version: String,
    },
    Error {
        message: String,
    },
}

/// A verified installer waiting for the next quit (or `update_install`).
/// Tauri NSIS installers are a few MB, so holding the bytes is cheap.
struct Downloaded {
    update: Update,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct UpdateState {
    /// A check or a download is running; another check is a no-op meanwhile.
    busy: AtomicBool,
    pending: Mutex<Option<Downloaded>>,
}

/// Clears `busy` however the check/download ends.
struct BusyGuard(AppHandle);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if let Some(state) = self.0.try_state::<UpdateState>() {
            state.busy.store(false, Ordering::SeqCst);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Electron: `!app.isPackaged || NODE_ENV === 'development'` → do nothing.
fn updates_enabled() -> bool {
    !cfg!(debug_assertions)
}

fn is_real_pubkey(key: &str) -> bool {
    let key = key.trim();
    !key.is_empty() && !key.contains(PUBKEY_PLACEHOLDER)
}

fn pubkey_configured(app: &AppHandle) -> bool {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(Value::as_str)
        .is_some_and(is_real_pubkey)
}

/// Broadcast to every window, like autoUpdate.cjs's broadcastStatus.
fn emit(app: &AppHandle, status: Status) {
    if let Err(e) = app.emit(STATUS_EVENT, &status) {
        log::warn!("update: emit {STATUS_EVENT} failed: {e}");
    }
}

/// Turns download chunks into `downloading` statuses, one per whole percent
/// (electron-updater reported `Math.round(percent)`; repeats are dropped).
#[derive(Default)]
struct Progress {
    received: u64,
    last: Option<Option<u8>>,
}

impl Progress {
    fn on_chunk(&mut self, len: usize, total: Option<u64>) -> Option<Status> {
        self.received = self.received.saturating_add(len as u64);
        let percent = total
            .filter(|&t| t > 0)
            .map(|t| round_percent(self.received, t));
        if self.last == Some(percent) {
            return None;
        }
        self.last = Some(percent);
        Some(Status::Downloading { percent })
    }
}

/// `Math.round(received / total * 100)`, kept within 0..=100.
fn round_percent(received: u64, total: u64) -> u8 {
    let p = (received as f64 / total as f64 * 100.0).round();
    p.clamp(0.0, 100.0) as u8
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(UpdateState::default());
    if !updates_enabled() {
        return Ok(());
    }
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK_DELAY).await;
        check(&handle).await;
    });
    Ok(())
}

/// One update check. When a newer version is found its download carries on in
/// the background and this returns once the check itself is done, like
/// electron-updater's `checkForUpdates()` with `autoDownload = true`.
async fn check(app: &AppHandle) {
    let Some(state) = app.try_state::<UpdateState>() else {
        return;
    };
    if state.busy.swap(true, Ordering::SeqCst) {
        return; // a check or download is already running
    }
    let guard = BusyGuard(app.clone());

    emit(app, Status::Checking);
    if !pubkey_configured(app) {
        emit(
            app,
            Status::Error {
                message: KEY_NOT_CONFIGURED.into(),
            },
        );
        return;
    }

    let found = match app.updater() {
        Ok(updater) => updater.check().await,
        Err(e) => Err(e),
    };
    match found {
        Err(e) => emit(
            app,
            Status::Error {
                message: e.to_string(),
            },
        ),
        Ok(None) => emit(app, Status::Current),
        Ok(Some(update)) => {
            let version = update.version.clone();
            emit(
                app,
                Status::Available {
                    version: version.clone(),
                },
            );
            // Already downloaded this one: electron-updater re-validated its
            // cached installer and reported it ready again without a re-download.
            let have = lock(&state.pending)
                .as_ref()
                .map(|d| d.update.version.clone());
            if have.as_deref() == Some(version.as_str()) {
                emit(app, Status::Ready { version });
                return;
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                download(&app, update).await;
                drop(guard);
            });
        }
    }
}

async fn download(app: &AppHandle, update: Update) {
    let mut progress = Progress::default();
    let result = update
        .download(
            |len, total| {
                if let Some(status) = progress.on_chunk(len, total) {
                    emit(app, status);
                }
            },
            || {},
        )
        .await;
    match result {
        // download() has already verified the signature.
        Ok(bytes) => {
            let version = update.version.clone();
            if let Some(state) = app.try_state::<UpdateState>() {
                *lock(&state.pending) = Some(Downloaded { update, bytes });
            }
            emit(app, Status::Ready { version });
        }
        Err(e) => emit(
            app,
            Status::Error {
                message: e.to_string(),
            },
        ),
    }
}

/// Launch the downloaded installer. On success this never returns: the plugin
/// starts the NSIS installer (`/S /UPDATE`, plus `/R` to relaunch) and exits
/// the process, after running `cleanup_before_exit`.
fn install(app: &AppHandle, ready: Downloaded, relaunch: bool) {
    let Downloaded { update, bytes } = ready;
    if let Err(e) = update.restart_after_install(relaunch).install(&bytes) {
        log::error!("update: install failed: {e}");
        emit(
            app,
            Status::Error {
                message: e.to_string(),
            },
        );
    }
}

/// Electron: `autoInstallOnAppQuit = true`. Call this LAST in the
/// `RunEvent::Exit` arm of lib.rs (after the other modules' shutdown, since a
/// successful install exits the process). Installs silently, no relaunch.
pub fn shutdown(app: &AppHandle) {
    if !updates_enabled() {
        return;
    }
    let Some(state) = app.try_state::<UpdateState>() else {
        return;
    };
    let ready = lock(&state.pending).take();
    if let Some(ready) = ready {
        install(app, ready, false);
    }
}

/// Electron: 'update:check' — a manual re-check. Resolves once the check is
/// done (the download continues in the background); never rejects, like the
/// JS `.catch(() => {})`. Results arrive on `update:status`.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Value, String> {
    if updates_enabled() {
        check(&app).await;
    }
    Ok(Value::Null)
}

/// Electron: 'update:install' — restart and install now instead of at quit.
/// With nothing downloaded yet it reports electron-updater's error status and
/// resolves, as quitAndInstall did.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<Value, String> {
    if !updates_enabled() {
        return Ok(Value::Null);
    }
    let ready = app
        .try_state::<UpdateState>()
        .and_then(|state| lock(&state.pending).take());
    let Some(ready) = ready else {
        emit(
            &app,
            Status::Error {
                message: NOTHING_TO_INSTALL.into(),
            },
        );
        return Ok(Value::Null);
    };
    // The installer launch and exit run on the main thread, where app cleanup
    // (cleanup_before_exit) belongs.
    let handle = app.clone();
    if let Err(e) = app.run_on_main_thread(move || install(&handle, ready, true)) {
        log::error!("update: could not reach the main thread: {e}");
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn payload(s: Status) -> Value {
        serde_json::to_value(s).expect("serialise")
    }

    /// The payloads autoUpdate.cjs broadcast, built the same way the JS did.
    #[test]
    fn status_payloads_match_electron() {
        assert_eq!(payload(Status::Checking), json!({ "state": "checking" }));
        assert_eq!(
            payload(Status::Available {
                version: "0.2.0".into()
            }),
            json!({ "state": "available", "version": "0.2.0" })
        );
        assert_eq!(payload(Status::Current), json!({ "state": "current" }));
        assert_eq!(
            payload(Status::Downloading { percent: Some(42) }),
            json!({ "state": "downloading", "percent": 42 })
        );
        assert_eq!(
            payload(Status::Ready {
                version: "0.2.0".into()
            }),
            json!({ "state": "ready", "version": "0.2.0" })
        );
        assert_eq!(
            payload(Status::Error {
                message: "boom".into()
            }),
            json!({ "state": "error", "message": "boom" })
        );
    }

    #[test]
    fn downloading_without_length_omits_percent() {
        assert_eq!(
            payload(Status::Downloading { percent: None }),
            json!({ "state": "downloading" })
        );
    }

    /// Expected values from node: `Math.round(r / t * 100)`.
    #[test]
    fn percent_rounds_like_math_round() {
        let cases = [
            (0, 1000, 0),
            (4, 1000, 0),
            (5, 1000, 1),
            (994, 1000, 99),
            (995, 1000, 100),
            (1000, 1000, 100),
            (1, 3, 33),
            (2, 3, 67),
            (1, 200, 1),
        ];
        for (r, t, want) in cases {
            assert_eq!(round_percent(r, t), want, "{r}/{t}");
        }
        // More bytes than announced must not go past 100.
        assert_eq!(round_percent(2_000, 1_000), 100);
    }

    #[test]
    fn progress_emits_once_per_whole_percent() {
        let mut p = Progress::default();
        let total = Some(1_000u64);
        let mut seen = Vec::new();
        for _ in 0..200 {
            if let Some(Status::Downloading { percent }) = p.on_chunk(5, total) {
                seen.push(percent.expect("known length"));
            }
        }
        // 5-byte chunks of a 1000-byte file: 1 %, 2 %, …, 100 %, each once.
        assert_eq!(seen.len(), 100);
        assert_eq!(seen.first(), Some(&1));
        assert_eq!(seen.last(), Some(&100));
        assert!(seen.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn progress_without_length_emits_once() {
        let mut p = Progress::default();
        assert_eq!(
            p.on_chunk(10, None),
            Some(Status::Downloading { percent: None })
        );
        assert_eq!(p.on_chunk(10, None), None);
        assert_eq!(p.on_chunk(10, Some(0)), None);
    }

    #[test]
    fn placeholder_pubkey_is_not_a_key() {
        assert!(!is_real_pubkey(""));
        assert!(!is_real_pubkey("   "));
        assert!(!is_real_pubkey(
            "PLACEHOLDER-NOT-A-KEY: replace with the contents of your brutal-updater.key.pub"
        ));
        // The shape `tauri signer generate` writes to the .pub file (base64).
        assert!(is_real_pubkey(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEFCQ0RFRgpSV1RFU1Q="
        ));
    }

    fn conf() -> Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json parses")
    }

    /// The plugin parses `plugins.updater` at startup and the app aborts if it
    /// can't, so the shipped block (placeholder key included) must deserialise.
    #[test]
    fn shipped_updater_config_loads() {
        let c = conf();
        let cfg: tauri_plugin_updater::Config =
            serde_json::from_value(c["plugins"]["updater"].clone()).expect("plugin config");
        assert_eq!(
            cfg.endpoints.iter().map(|u| u.as_str()).collect::<Vec<_>>(),
            ["https://github.com/kuroyagi6/BRUTAL-PLAY/releases/latest/download/latest.json"]
        );
        assert!(!cfg.pubkey.trim().is_empty());
    }

    #[test]
    fn shipped_bundle_is_per_user_nsis() {
        let c = conf();
        let b = &c["bundle"];
        assert_eq!(b["targets"], json!(["nsis"]));
        assert_eq!(b["windows"]["nsis"]["installMode"], json!("currentUser"));
        assert!(b["icon"]
            .as_array()
            .is_some_and(|i| i.iter().any(|p| p == "icons/icon.ico")));
    }

    /// `tauri build` fails without the private key when updater artifacts are
    /// on, so the base config leaves them off (plain local builds work) and
    /// the release overlay used by `npm run tauri:release` turns them on.
    #[test]
    fn updater_artifacts_only_in_release_overlay() {
        assert_eq!(conf()["bundle"]["createUpdaterArtifacts"], json!(false));
        let release: Value = serde_json::from_str(include_str!("../tauri.release.conf.json"))
            .expect("tauri.release.conf.json parses");
        assert_eq!(release["bundle"]["createUpdaterArtifacts"], json!(true));
    }
}
