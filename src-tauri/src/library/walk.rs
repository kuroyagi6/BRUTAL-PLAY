//! Port of electron/folderWatcher.cjs `collectFiles`: a depth-first walk in
//! readdir order, extension match on the entry name, case-insensitive dedupe,
//! unreadable folders skipped. Like Node's dirents on Windows, symlinks,
//! junctions and other reparse points are neither files nor folders, so they
//! are skipped rather than followed.

use std::collections::HashSet;
use std::fs;

use super::nodepath;

pub const AUDIO_EXTS: [&str; 8] = [".mp3", ".wav", ".flac", ".ogg", ".m4a", ".aac", ".opus", ".wma"];
pub const VIDEO_EXTS: [&str; 6] = [".mp4", ".m4v", ".webm", ".ogv", ".mov", ".mkv"];

#[derive(PartialEq, Eq, Debug)]
enum Kind {
    Dir,
    File,
    Other,
}

#[cfg(windows)]
fn kind(e: &fs::DirEntry) -> Kind {
    use std::os::windows::fs::MetadataExt;
    // libuv's scandir: DEVICE → char device, REPARSE_POINT → link, then
    // DIRECTORY, else file. DirEntry::metadata comes from the find data.
    const DEVICE: u32 = 0x40;
    const REPARSE_POINT: u32 = 0x400;
    const DIRECTORY: u32 = 0x10;
    let Ok(md) = e.metadata() else { return Kind::Other };
    let a = md.file_attributes();
    if a & (DEVICE | REPARSE_POINT) != 0 {
        Kind::Other
    } else if a & DIRECTORY != 0 {
        Kind::Dir
    } else {
        Kind::File
    }
}

#[cfg(not(windows))]
fn kind(e: &fs::DirEntry) -> Kind {
    match e.file_type() {
        Ok(t) if t.is_dir() => Kind::Dir,
        Ok(t) if t.is_file() => Kind::File,
        _ => Kind::Other,
    }
}

/// readdirSync(dir, { withFileTypes: true }): all or nothing.
fn list(dir: &str) -> Option<Vec<(String, Kind)>> {
    let rd = fs::read_dir(dir).ok()?;
    let mut out = Vec::new();
    for e in rd {
        let e = e.ok()?;
        out.push((e.file_name().to_string_lossy().into_owned(), kind(&e)));
    }
    Some(out)
}

/// collectFiles(dirs, exts). Iterative so a deep tree can't overflow the stack.
pub fn collect_files(dirs: &[String], exts: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for dir in dirs {
        let mut stack: Vec<(String, std::vec::IntoIter<(String, Kind)>)> = Vec::new();
        if let Some(entries) = list(dir) {
            stack.push((dir.clone(), entries.into_iter()));
        }
        while let Some((parent, iter)) = stack.last_mut() {
            let Some((name, k)) = iter.next() else {
                stack.pop();
                continue;
            };
            let full = nodepath::join(parent, &name);
            match k {
                Kind::Dir => {
                    if let Some(entries) = list(&full) {
                        stack.push((full, entries.into_iter()));
                    }
                }
                Kind::File => {
                    let ext = nodepath::extname(&name).to_lowercase();
                    if exts.contains(&ext.as_str()) && seen.insert(full.to_lowercase()) {
                        files.push(full);
                    }
                }
                Kind::Other => {}
            }
        }
    }
    files
}

pub fn collect_audio_files(dirs: &[String]) -> Vec<String> {
    collect_files(dirs, &AUDIO_EXTS)
}

pub fn collect_video_files(dirs: &[String]) -> Vec<String> {
    collect_files(dirs, &VIDEO_EXTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &std::path::Path) {
        fs::write(p, b"x").unwrap();
    }

    #[test]
    fn walks_depth_first_with_ext_filter_and_dedupe() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("b_sub/deeper")).unwrap();
        touch(&root.join("a.MP3"));
        touch(&root.join("b_sub/one.flac"));
        touch(&root.join("b_sub/deeper/two.opus"));
        touch(&root.join("c.txt"));
        touch(&root.join(".mp3")); // extname('.mp3') is ''
        touch(&root.join("d.wma"));
        let r = root.to_string_lossy().into_owned();
        let files = collect_audio_files(&[r.clone(), r.clone()]);
        let rel: Vec<String> =
            files.iter().map(|f| f[r.len()..].trim_start_matches(['\\', '/']).replace('\\', "/")).collect();
        // Directory order (NTFS: case-insensitive name order), recursing in
        // place, so b_sub/deeper/ comes before b_sub/one.flac. Checked
        // against electron/folderWatcher.cjs on the same tree.
        assert_eq!(rel, vec!["a.MP3", "b_sub/deeper/two.opus", "b_sub/one.flac", "d.wma"]);
        let videos = collect_video_files(&[r]);
        assert!(videos.is_empty());
    }

    #[test]
    fn case_insensitive_dedupe_across_roots() {
        let tmp = tempfile::tempdir().unwrap();
        touch(&tmp.path().join("song.mp3"));
        let r = tmp.path().to_string_lossy().into_owned();
        let files = collect_audio_files(&[r.clone(), r.to_uppercase(), format!("{r}/")]);
        assert_eq!(files.len(), 1);
    }

    #[test]
    fn missing_root_is_skipped() {
        assert!(collect_audio_files(&["Z:\\definitely\\not\\here".to_string()]).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn junctions_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir(&real).unwrap();
        touch(&real.join("x.mp3"));
        let link = tmp.path().join("link");
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            return; // mklink unavailable: nothing to check
        }
        let files = collect_audio_files(&[tmp.path().to_string_lossy().into_owned()]);
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].ends_with("real\\x.mp3"));
    }
}
