//! [net] Port of electron/httpGet.cjs and electron/icyMetadata.cjs.
//!
//! - `http_get_json` ([`http_get`]): the allowlisted, per-host-throttled JSON
//!   fetcher behind artist profiles/photos, synced lyrics, RADAR and Genius
//!   annotations. Same hosts, gaps, User-Agent, bearer gating, 8 s timeout and
//!   error strings as the JS.
//! - `station_metadata` ([`icy`]): ICY now-playing + station name/favicon for a
//!   live radio stream, or `null` when it can't be read.
//!
//! Neither command touches the filesystem or any other module's state. The
//! JS-semantics helpers they share live in [`jsc`]. The two JSON tables under
//! `net/testdata/` drive the Rust tests, and `parity.cjs` replays them against
//! the original Electron code (the JS is the oracle for this port).

pub mod http_get;
pub mod icy;
mod jsc;

#[cfg(test)]
mod fixture;

use serde_json::Value;
use tauri::App;

/// Nothing to start: the HTTP client and the per-host queues are created on
/// first use, as the JS module state was on first require.
pub fn setup(_app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

/// Electron: `http-get-json` (`httpGetJson(url, opts)`).
///
/// Resolves to the parsed JSON body. The body is handed to the webview as the
/// server's own JSON text (validated here first), so JS gets exactly what
/// `res.json()` gave it: same key order (Wikipedia's numeric `pages` keys,
/// Wikidata's `entities`) and same number precision. Rejects with the JS
/// messages: `Invalid URL`, `Host not allowed: <host>`,
/// `Missing token for <host>`, `HTTP <status>`, `fetch failed`,
/// `This operation was aborted`.
#[tauri::command]
pub async fn http_get_json(
    url: Option<Value>,
    opts: Option<Value>,
) -> Result<tauri::ipc::Response, String> {
    // `new URL(undefined)` / `new URL(42)` both throw "Invalid URL" in the JS.
    let Some(Value::String(raw)) = url else {
        return Err(http_get::INVALID_URL.into());
    };
    let text = http_get::shared()?.get_json(&raw, opts.as_ref()).await?;
    Ok(tauri::ipc::Response::new(text))
}

/// Electron: `station-metadata` (`fetchIcyNowPlaying(url)`).
///
/// `{ title, name, homepage, favicon }`, or `null` when the stream can't be
/// reached or read. Never rejects, like the JS promise.
#[tauri::command]
pub async fn station_metadata(url: Option<Value>) -> Result<Option<icy::StationMeta>, String> {
    let Some(Value::String(raw)) = url else {
        return Ok(None);
    };
    Ok(icy::fetch_icy_now_playing(&raw).await)
}
