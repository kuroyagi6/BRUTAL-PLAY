//! [library] Port of the three open-dialog handlers in electron/main.cjs,
//! electron/folderWatcher.cjs (collectAudioFiles / collectVideoFiles / the
//! watcher) and electron/scanMetadata.cjs (with a Rust port of the part of
//! music-metadata it used, under library/mm). JS side:
//! src/platform/tauri/library.ts.
//!
//! Events go to the calling window only, as `evt.sender.send` did:
//! `import-progress` to whoever called scan_metadata, `folders-changed` to the
//! window that last called watch_folders.

mod mm;
pub(crate) mod nodepath;
mod scan;
mod walk;
mod watch;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{App, AppHandle, Emitter, EventTarget, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

const AUDIO_FILTER: [&str; 8] = ["mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "wma"];

struct LibraryState {
    watcher: watch::FolderWatcher,
    /// Label of the window that last called watch_folders (Electron's watchSender).
    sender: Arc<Mutex<Option<String>>>,
    /// watch_folders calls are numbered so a slow older call can't undo a newer one.
    seq: AtomicU64,
    applied: Arc<Mutex<u64>>,
}

fn emit_to_window<S: serde::Serialize + Clone>(app: &AppHandle, label: &str, event: &str, payload: S) {
    // `!sender.isDestroyed()`
    if app.get_webview_window(label).is_none() {
        return;
    }
    if let Err(e) = app.emit_to(EventTarget::WebviewWindow { label: label.to_string() }, event, payload) {
        log::warn!("[library] emit {event} failed: {e}");
    }
}

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let sender: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let handle = app.handle().clone();
    let target = sender.clone();
    let on_files: watch::OnFiles = Arc::new(move |_root: &str, files: Vec<String>| {
        let label = target.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(label) = label {
            emit_to_window(&handle, &label, "folders-changed", files);
        }
    });
    app.manage(LibraryState {
        watcher: watch::FolderWatcher::new(on_files),
        sender,
        seq: AtomicU64::new(0),
        applied: Arc::new(Mutex::new(0)),
    });
    Ok(())
}

/// Mirrors main.cjs 'before-quit': close every watcher.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<LibraryState>() {
        state.watcher.close_all();
    }
}

enum Pick {
    Folders,
    AudioFiles,
}

/// dialog.showOpenDialog with multiSelections; None when cancelled. The
/// dialog's callback is bridged to a future, so the runtime never blocks.
async fn open_dialog(window: &WebviewWindow, title: &str, dir: Option<String>, pick: Pick) -> Option<Vec<String>> {
    let mut b = window.dialog().file().set_title(title).set_parent(window);
    if let Some(d) = dir {
        b = b.set_directory(d);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    match pick {
        Pick::Folders => b.pick_folders(move |r| {
            let _ = tx.send(r);
        }),
        Pick::AudioFiles => b.add_filter("Audio Files", &AUDIO_FILTER).add_filter("All Files", &["*"]).pick_files(
            move |r| {
                let _ = tx.send(r);
            },
        ),
    }
    let picked = rx.await.ok().flatten()?;
    Some(picked.into_iter().filter_map(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned()).collect())
}

async fn walk_blocking(dirs: Vec<String>, f: fn(&[String]) -> Vec<String>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || f(&dirs)).await.map_err(|e| e.to_string())
}

/// Electron: 'select-music-folder' — recursive audio paths under the picked folders.
#[tauri::command]
pub async fn select_music_folder(window: WebviewWindow, default_path: Option<String>) -> Result<Vec<String>, String> {
    let dir = default_path.filter(|p| !p.is_empty());
    let Some(dirs) = open_dialog(&window, "Select Music Folder", dir, Pick::Folders).await else {
        return Ok(Vec::new());
    };
    walk_blocking(dirs, walk::collect_audio_files).await
}

/// Electron: 'select-music-files'.
#[tauri::command]
pub async fn select_music_files(window: WebviewWindow) -> Result<Vec<String>, String> {
    Ok(open_dialog(&window, "Add Music Files", None, Pick::AudioFiles).await.unwrap_or_default())
}

/// Electron: 'select-video-folder' — recursive video paths.
#[tauri::command]
pub async fn select_video_folder(window: WebviewWindow) -> Result<Vec<String>, String> {
    let Some(dirs) = open_dialog(&window, "Select Video Folder", None, Pick::Folders).await else {
        return Ok(Vec::new());
    };
    walk_blocking(dirs, walk::collect_video_files).await
}

/// Electron: 'scan-metadata' — emits 'import-progress' to the calling window.
/// Returns the binary frame described in library/scan.rs.
#[tauri::command]
pub async fn scan_metadata(window: WebviewWindow, paths: Vec<Value>) -> Result<tauri::ipc::Response, String> {
    if paths.is_empty() {
        return Ok(tauri::ipc::Response::new(scan::frame(&json!([]), &[])));
    }
    let app = window.app_handle().clone();
    let label = window.label().to_string();
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        scan::scan(&paths, &crate::paths::resolve_existing_path, &|done, total| {
            emit_to_window(&app, &label, "import-progress", json!({ "done": done, "total": total }));
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Electron: 'watch-folders' — replaces the watched set; emits 'folders-changed'.
#[tauri::command]
pub async fn watch_folders(window: WebviewWindow, paths: Vec<Value>) -> Result<(), String> {
    let app = window.app_handle().clone();
    let state = app.state::<LibraryState>();
    *state.sender.lock().unwrap_or_else(|e| e.into_inner()) = Some(window.label().to_string());
    let seq = state.seq.fetch_add(1, Ordering::SeqCst) + 1;
    // `typeof r === 'string' && r`
    let roots: Vec<String> =
        paths.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(String::from).collect();
    let watcher = state.watcher.clone();
    let applied = state.applied.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = applied.lock().unwrap_or_else(|e| e.into_inner());
        if seq > *last {
            watcher.set_folders(&roots);
            *last = seq;
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod parity;
