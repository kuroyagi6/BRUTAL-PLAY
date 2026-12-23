//! [media] Port of electron/localMediaProtocol.cjs, the read/warm/check IPC
//! handlers in electron/main.cjs, and electron/cloudMounts.cjs.
//! Keep the command signatures in step with src/platform/tauri/media.ts.
//!
//! - `protocol`: the `local-media` scheme (Range/HEAD/CORS/MIME), a pure
//!   request → response function, tested without a webview.
//! - `cloud`: Google Drive / iCloud mount detection.

mod cloud;
mod protocol;

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use tauri::{App, Builder, Wry};

use crate::paths::resolve_existing_path;

/// Register the `local-media` URI scheme on the builder (must happen before
/// `build`). On Windows WebView2 serves it as http://local-media.localhost/…;
/// src/platform/mediaUrl.ts maps stored `local-media:///C:/…` URLs onto that.
///
/// Each request runs on a blocking thread (path resolution can walk
/// directories, and the range is read from disk), never on the async runtime.
pub fn register_protocol(builder: Builder<Wry>) -> Builder<Wry> {
    builder.register_asynchronous_uri_scheme_protocol("local-media", |_ctx, request, responder| {
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(protocol::handle(&request, resolve_existing_path));
        });
    })
}

pub fn setup(_app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Electron: 'read-audio-file' — the whole file as an ArrayBuffer.
///
/// The renderer turns it into a blob: URL (natively seekable). Returned as a
/// raw IPC body so it crosses as an ArrayBuffer, not a JSON number array.
#[tauri::command]
pub async fn read_audio_file(path: String) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let resolved = resolve_existing_path(&path).ok_or_else(|| format!("File not found: {path}"))?;
        std::fs::read(&resolved).map_err(|e| format!("{e}: {}", resolved.display()))
    })
    .await
    .map_err(|e| e.to_string())?
    .map(tauri::ipc::Response::new)
}

/// Files with a warm read in flight, so a second request doesn't queue another.
fn warming() -> &'static Mutex<HashSet<PathBuf>> {
    static W: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Removes its path from `warming()` however the read ends.
struct WarmGuard(PathBuf);
impl Drop for WarmGuard {
    fn drop(&mut self) {
        if let Ok(mut w) = warming().lock() {
            w.remove(&self.0);
        }
    }
}

/// Pull a file through the OS page cache in 1 MB chunks and throw the bytes
/// away, so the real read on the next track change hits RAM. Blocking.
fn warm_blocking(raw: &str) -> bool {
    let Some(resolved) = resolve_existing_path(raw) else { return false };
    {
        let Ok(mut w) = warming().lock() else { return false };
        // Already in flight → don't queue a second read of the same file.
        if !w.insert(resolved.clone()) {
            return false;
        }
    }
    let _guard = WarmGuard(resolved.clone());
    let Ok(mut f) = std::fs::File::open(&resolved) else { return false };
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

/// Electron: 'warm-audio-file' — pull through the OS cache; never throws.
/// True when the whole file was read, false otherwise (missing, in flight,
/// or an I/O error).
#[tauri::command]
pub async fn warm_audio_file(path: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || warm_blocking(&path))
        .await
        .unwrap_or(false)
}

/// Electron: 'check-paths-exist' — the paths that are currently unreachable,
/// checked through resolve_existing_path so relinked files count as present.
#[tauri::command]
pub async fn check_paths_exist(paths: Vec<String>) -> Vec<String> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .into_iter()
            .filter(|p| resolve_existing_path(p).is_none())
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Electron: 'detect-cloud-mounts' — [{ provider, path, label? }]; never throws.
#[tauri::command]
pub async fn detect_cloud_mounts() -> Vec<Value> {
    cloud::detect_cloud_mounts().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
    }

    #[test]
    fn read_audio_file_reads_bytes_and_reports_missing() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("Track.flac");
        std::fs::write(&f, [1u8, 2, 3, 4]).unwrap();
        let rt = rt();
        assert!(rt.block_on(read_audio_file(f.to_string_lossy().into_owned())).is_ok());

        let gone = dir.path().join("gone").join("nope-xq7.flac").to_string_lossy().into_owned();
        let err = rt.block_on(read_audio_file(gone.clone())).err().unwrap();
        assert_eq!(err, format!("File not found: {gone}"));
        let err = rt.block_on(read_audio_file(String::new())).err().unwrap();
        assert_eq!(err, "File not found: ");
    }

    #[test]
    fn warm_reads_whole_file_and_never_throws() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("big.mp3");
        std::fs::write(&f, vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
        let p = f.to_string_lossy().into_owned();
        let rt = rt();
        assert!(rt.block_on(warm_audio_file(p.clone())));
        assert!(rt.block_on(warm_audio_file(p.clone())), "guard released after the first warm");
        assert!(!rt.block_on(warm_audio_file(dir.path().join("x").join("missing-q1.mp3").to_string_lossy().into_owned())));
        assert!(!rt.block_on(warm_audio_file(String::new())));
        // A directory can't be read as a file → false, not an error.
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        assert!(!rt.block_on(warm_audio_file(sub.to_string_lossy().into_owned())));
    }

    #[test]
    fn warm_skips_a_file_already_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("busy.flac");
        std::fs::write(&f, b"x").unwrap();
        let resolved = resolve_existing_path(&f.to_string_lossy()).unwrap();
        warming().lock().unwrap().insert(resolved.clone());
        assert!(!warm_blocking(&f.to_string_lossy()));
        warming().lock().unwrap().remove(&resolved);
        assert!(warm_blocking(&f.to_string_lossy()));
    }

    #[test]
    fn check_paths_returns_only_unreachable_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp3");
        std::fs::write(&a, b"x").unwrap();
        let a = a.to_string_lossy().into_owned();
        let m1 = dir.path().join("zz").join("missing-1-q.mp3").to_string_lossy().into_owned();
        let m2 = dir.path().join("zz").join("missing-2-q.mp3").to_string_lossy().into_owned();
        let out = rt().block_on(check_paths_exist(vec![m1.clone(), a, String::new(), m2.clone()]));
        assert_eq!(out, vec![m1, String::new(), m2]);
        assert!(rt().block_on(check_paths_exist(vec![])).is_empty());
    }
}
