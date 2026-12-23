//! Port of electron/scanMetadata.cjs `scanMetadata`: a worker pool of
//! max(4, min(16, cpus)) over the paths, results in input order, a failure
//! becomes `{ path, error }`, and progress `{ done, total }` is reported when
//! `done === total || done - lastSent >= 5`.
//!
//! Wire format (cover art is raw bytes, which JSON can't carry cheaply):
//! `[u32 LE json length][JSON array][cover bytes...]`, where each `cover` in
//! the JSON is `{ format, hash, offset, length }` into the trailing bytes.
//! src/platform/tauri/library.ts turns it back into `{ data: Uint8Array,
//! format, hash }`, which is what the Electron IPC structured-clone produced.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use super::mm;

/// Node's ERR_INVALID_ARG_TYPE text for a non-string path.
fn invalid_path_message(v: &Value) -> String {
    let received = match v {
        Value::Null => "Received null".to_string(),
        Value::Bool(b) => format!("Received type boolean ({b})"),
        Value::Number(n) => format!("Received type number ({n})"),
        Value::Array(_) => "Received an instance of Array".to_string(),
        Value::Object(_) => "Received an instance of Object".to_string(),
        Value::String(_) => String::new(),
    };
    format!("The \"path\" argument must be of type string or an instance of Buffer or URL. {received}")
}

/// One entry: parse `resolvePath(p) || p`, then extract.
fn scan_one(p: &Value, resolve: &(dyn Fn(&str) -> Option<PathBuf> + Sync)) -> Result<mm::Extracted, String> {
    let Some(s) = p.as_str() else { return Err(invalid_path_message(p)) };
    let open = resolve(s).unwrap_or_else(|| PathBuf::from(s));
    let c = mm::scan_file(&open, &open.to_string_lossy())?;
    Ok(mm::extract(s, c))
}

pub fn concurrency(n: usize) -> usize {
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    cpus.clamp(4, 16).min(n)
}

/// The result list (covers as `{ format, hash, offset, length }`) and the
/// cover bytes those offsets point into.
pub struct ScanOutput {
    pub entries: Vec<Value>,
    pub blob: Vec<u8>,
}

/// scanMetadata(paths, resolvePath, onProgress) → framed bytes. Blocking:
/// call it from spawn_blocking.
pub fn scan(
    paths: &[Value],
    resolve: &(dyn Fn(&str) -> Option<PathBuf> + Sync),
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> Vec<u8> {
    let out = scan_entries(paths, resolve, on_progress);
    frame(&Value::Array(out.entries), &out.blob)
}

pub fn scan_entries(
    paths: &[Value],
    resolve: &(dyn Fn(&str) -> Option<PathBuf> + Sync),
    on_progress: &(dyn Fn(usize, usize) + Sync),
) -> ScanOutput {
    let total = paths.len();
    let results: Vec<Mutex<Option<Result<mm::Extracted, String>>>> = (0..total).map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    // (done, lastSent), under one lock so progress goes out in order.
    let progress = Mutex::new((0usize, 0usize));
    std::thread::scope(|s| {
        for _ in 0..concurrency(total) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= total {
                    return;
                }
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan_one(&paths[i], resolve)))
                    .unwrap_or_else(|_| Err("metadata parser panicked".to_string()));
                *results[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                let mut g = progress.lock().unwrap_or_else(|e| e.into_inner());
                g.0 += 1;
                let (done, last) = *g;
                if done == total || done - last >= 5 {
                    g.1 = done;
                    on_progress(done, total);
                }
            });
        }
    });
    let mut list: Vec<Value> = Vec::with_capacity(total);
    let mut blob: Vec<u8> = Vec::new();
    for (i, slot) in results.into_iter().enumerate() {
        let r = slot.into_inner().unwrap_or_else(|e| e.into_inner());
        match r {
            Some(Ok(mm::Extracted { mut meta, cover })) => {
                if let Some(c) = cover {
                    let off = blob.len();
                    blob.extend_from_slice(&c.data);
                    meta.insert(
                        "cover".into(),
                        json!({ "format": c.format, "hash": c.hash, "offset": off, "length": c.data.len() }),
                    );
                }
                list.push(Value::Object(meta));
            }
            Some(Err(e)) => {
                let mut m = Map::new();
                m.insert("path".into(), paths[i].clone());
                m.insert("error".into(), Value::String(e));
                list.push(Value::Object(m));
            }
            None => {
                let mut m = Map::new();
                m.insert("path".into(), paths[i].clone());
                m.insert("error".into(), Value::String("not scanned".into()));
                list.push(Value::Object(m));
            }
        }
    }
    ScanOutput { entries: list, blob }
}

pub fn frame(json: &Value, blob: &[u8]) -> Vec<u8> {
    let text = serde_json::to_vec(json).unwrap_or_else(|_| b"[]".to_vec());
    let mut out = Vec::with_capacity(4 + text.len() + blob.len());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    out.extend_from_slice(blob);
    out
}

/// extract()-shaped entries with the cover bytes inlined as base64, for the
/// parity harness. Works on the values directly: serde_json's default float
/// parser isn't correctly rounded, so a JSON round trip could move a number.
#[cfg(test)]
pub fn for_diff(out: ScanOutput) -> Vec<Value> {
    let mut list = out.entries;
    for e in &mut list {
        if let Some(c) = e.get_mut("cover") {
            let off = c["offset"].as_u64().unwrap_or(0) as usize;
            let len = c["length"].as_u64().unwrap_or(0) as usize;
            let data = base64(&out.blob[off..off + len]);
            *c = json!({ "format": c["format"], "hash": c["hash"], "data": data });
        }
    }
    list
}

/// Split a frame back into its JSON (re-parsed) and the cover bytes.
#[cfg(test)]
pub fn unframe(bytes: &[u8]) -> ScanOutput {
    let n = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let v: Value = serde_json::from_slice(&bytes[4..4 + n]).unwrap_or(Value::Null);
    ScanOutput { entries: v.as_array().cloned().unwrap_or_default(), blob: bytes[4 + n..].to_vec() }
}

#[cfg(test)]
fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for ch in b.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as M;

    fn no_resolve(_: &str) -> Option<PathBuf> {
        None
    }

    #[test]
    fn order_errors_and_progress_cadence() {
        let tmp = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        for i in 0..12 {
            let p = tmp.path().join(format!("f{i}.txt"));
            std::fs::write(&p, vec![b'x'; 200]).unwrap();
            paths.push(Value::String(p.to_string_lossy().into_owned()));
        }
        paths.push(json!(5));
        let seen = M::new(Vec::new());
        let out = scan(&paths, &no_resolve, &|d, t| seen.lock().unwrap().push((d, t)));
        let list = for_diff(unframe(&out));
        assert_eq!(list.len(), 13);
        for (i, e) in list.iter().enumerate() {
            assert_eq!(e["path"], paths[i]);
        }
        assert_eq!(list[0]["error"], "Failed to determine audio format");
        assert_eq!(
            list[12]["error"],
            "The \"path\" argument must be of type string or an instance of Buffer or URL. Received type number (5)"
        );
        // done === total, or 5 more than the last report: 5, 10, 13.
        assert_eq!(*seen.lock().unwrap(), vec![(5, 13), (10, 13), (13, 13)]);
    }

    #[test]
    fn missing_file_reports_enoent() {
        let out = scan(&[json!("C:\\nope\\gone.mp3")], &no_resolve, &|_, _| {});
        let v = for_diff(unframe(&out));
        assert_eq!(v[0]["error"], "ENOENT: no such file or directory, stat 'C:\\nope\\gone.mp3'");
    }

    #[test]
    fn frame_round_trip() {
        let b = frame(&json!([{ "path": "a", "cover": { "format": "image/png", "hash": "h", "offset": 0, "length": 3 } }]), b"abc");
        let v = for_diff(unframe(&b));
        assert_eq!(v[0]["cover"]["data"], "YWJj");
        assert_eq!(base64(b"hi"), "aGk=");
    }
}
