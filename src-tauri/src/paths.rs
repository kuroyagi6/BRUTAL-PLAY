//! Port of `resolveExistingPath` from electron/main.cjs.
//!
//! Resolve a stored path to a file that actually exists on disk. Handles files
//! that were moved/renamed with different casing by searching from the nearest
//! existing ancestor, and (Windows) an external drive that came back under a
//! different letter. Returns the real path, or None if nothing matches.
//! Shared by the local-media protocol, the playback read, the metadata scan and
//! the LAN remote's streaming — one definition of "where is this file now".

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

fn cache() -> &'static Mutex<HashMap<String, PathBuf>> {
    static C: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Currently-mounted Windows drive letters, cached for 3 s so a cross-drive
/// relink doesn't re-probe all 26 letters for every file.
fn existing_drives() -> Vec<char> {
    static D: OnceLock<Mutex<(Option<Instant>, Vec<char>)>> = OnceLock::new();
    let lock = D.get_or_init(|| Mutex::new((None, Vec::new())));
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = g.0 {
        if at.elapsed() < Duration::from_secs(3) {
            return g.1.clone();
        }
    }
    let drives: Vec<char> = ('A'..='Z')
        .filter(|l| Path::new(&format!("{l}:\\")).exists())
        .collect();
    *g = (Some(Instant::now()), drives.clone());
    drives
}

/// Depth-limited (5) search for a file by lower-cased name: this directory's
/// files first, then each subdirectory — same order as the JS.
fn find_file_by_name(dir: &Path, name_lower: &str, depth: u32) -> Option<PathBuf> {
    if depth > 5 {
        return None;
    }
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).collect();
    for e in &entries {
        if e.file_type().map(|t| t.is_file()).unwrap_or(false)
            && e.file_name().to_string_lossy().to_lowercase() == name_lower
        {
            return Some(e.path());
        }
    }
    for e in &entries {
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if let Some(found) = find_file_by_name(&e.path(), name_lower, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

pub fn resolve_existing_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let raw_path = Path::new(raw);
    if raw_path.exists() {
        return Some(raw_path.to_path_buf());
    }

    if let Some(hit) = cache().lock().ok().and_then(|c| c.get(raw).cloned()) {
        if hit.exists() {
            return Some(hit);
        }
    }

    // Nearest existing ancestor, then search downward for the file name.
    let mut root = raw_path.parent().map(Path::to_path_buf);
    while let Some(r) = root.clone() {
        if r.as_os_str().is_empty() || r.exists() {
            break;
        }
        root = r.parent().map(Path::to_path_buf);
    }
    if let (Some(root), Some(name)) = (root, raw_path.file_name()) {
        if !root.as_os_str().is_empty() && root.exists() {
            let name_lower = name.to_string_lossy().to_lowercase();
            if let Some(found) = find_file_by_name(&root, &name_lower, 0) {
                if let Ok(mut c) = cache().lock() {
                    c.insert(raw.to_string(), found.clone());
                }
                return Some(found);
            }
        }
    }

    // Cross-drive relink (Windows): E:\Music\x.flac → F:\Music\x.flac.
    if cfg!(windows) {
        let b = raw.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
            let suffix = &raw[2..]; // keeps the leading separator
            let orig = (b[0] as char).to_ascii_uppercase();
            for letter in existing_drives() {
                if letter == orig {
                    continue;
                }
                let candidate = PathBuf::from(format!("{letter}:{suffix}"));
                if candidate.exists() {
                    if let Ok(mut c) = cache().lock() {
                        c.insert(raw.to_string(), candidate.clone());
                    }
                    return Some(candidate);
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_path_is_returned_as_is() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("Song.flac");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(resolve_existing_path(f.to_str().unwrap()), Some(f));
    }

    #[test]
    fn moved_file_is_found_from_nearest_ancestor_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let moved = dir.path().join("Artist").join("Album");
        std::fs::create_dir_all(&moved).unwrap();
        let real = moved.join("Track.MP3");
        std::fs::write(&real, b"x").unwrap();
        let stale = dir.path().join("OldFolder").join("track.mp3");
        assert_eq!(resolve_existing_path(stale.to_str().unwrap()), Some(real));
    }

    #[test]
    fn missing_everywhere_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("nope").join("missing-file-xyz.flac");
        assert_eq!(resolve_existing_path(gone.to_str().unwrap()), None);
        assert_eq!(resolve_existing_path(""), None);
    }
}
