//! Port of electron/cloudMounts.cjs (EXPERIMENTAL cloud-sources layer).
//!
//! Google Drive for Desktop and iCloud for Windows both expose the user's
//! cloud as a NORMAL FILESYSTEM PATH (`G:\My Drive`, `%USERPROFILE%\iCloudDrive`),
//! so there is no API call, no OAuth and no token here: we look for directories.
//!
//! Two Google accounts get two drive letters. The account name lives in the
//! Windows volume label (`<email> - Google Drive`, capped at 32 chars, so
//! usually truncated). We report the raw label and the renderer recovers what
//! it can (src/cloud/cloudSources.ts).
//!
//! Returns `[{ provider, path, label? }]`: Google entries always carry `label`
//! (string or null), iCloud entries never do. Never fails: an undetectable
//! cloud is an empty list.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::time::Duration;

use serde_json::{json, Value};

/// Folder Google Drive creates inside each mounted account.
const GDRIVE_ROOT_DIR: &str = "My Drive";

/// PowerShell can hang on a wedged network drive; past this we fall back.
#[cfg(windows)]
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

fn is_dir(p: &Path) -> bool {
    // Missing, unreadable, or a disconnected drive letter — all "not here".
    std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

/// `os.homedir()`: USERPROFILE on Windows, HOME elsewhere.
fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let drive = std::env::var_os("HOMEDRIVE")?;
            let path = std::env::var_os("HOMEPATH")?;
            let mut p = PathBuf::from(drive);
            p.push(path);
            Some(p)
        })
}

/// Parse `<letter>:|<label>` lines from the PowerShell probe. Same rules as
/// the JS regex `/^([A-Za-z]):\|(.*)$/` with `label.trim() || null`.
pub fn parse_volumes(stdout: &str) -> Vec<(char, Option<String>)> {
    let mut vols = Vec::new();
    for line in stdout.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let b = line.as_bytes();
        if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'|' {
            continue;
        }
        let label = &line[3..];
        // JS `.` stops at line terminators; such a line simply doesn't match.
        if label.contains(['\r', '\u{2028}', '\u{2029}']) {
            continue;
        }
        let label = label.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        vols.push((
            (b[0] as char).to_ascii_uppercase(),
            (!label.is_empty()).then(|| label.to_string()),
        ));
    }
    vols
}

/// Local drive letters with their volume labels, via one PowerShell call.
/// Empty (never an error) if PowerShell is unavailable or too slow.
#[cfg(windows)]
async fn list_volumes() -> Vec<(char, Option<String>)> {
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = tokio::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        // DriveType 3 = local disk, which is how Drive's virtual volume presents.
        "Get-CimInstance Win32_LogicalDisk | Where-Object { $_.DriveType -eq 3 } | ForEach-Object { \"$($_.DeviceID)|$($_.VolumeName)\" }",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW)
    .kill_on_drop(true);
    let Ok(child) = cmd.spawn() else { return Vec::new() };
    match tokio::time::timeout(PROBE_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(out)) if out.status.success() && !out.stdout.is_empty() => {
            parse_volumes(&String::from_utf8_lossy(&out.stdout))
        }
        _ => Vec::new(),
    }
}

/// Every drive letter C–Z, for when PowerShell gave us nothing. Skips A/B
/// (historically floppies — probing them can spin up phantom devices).
#[cfg(windows)]
fn all_drive_letters() -> Vec<(char, Option<String>)> {
    ('C'..='Z').map(|l| (l, None)).collect()
}

fn gdrive(path: &Path, label: Option<String>) -> Value {
    json!({ "provider": "google-drive", "path": path.to_string_lossy(), "label": label })
}

/// Google Drive for Desktop mounts, with their volume labels when known.
/// Blocking filesystem probes; the PowerShell call is the only async part.
async fn find_google_drive(home: Option<&Path>) -> Vec<Value> {
    #[cfg(windows)]
    let mut found: Vec<Value> = {
        let vols = list_volumes().await;
        // Preferred: we know which letters exist AND their labels.
        // Fallback: probe every letter, with no account label at all.
        let candidates = if vols.is_empty() { all_drive_letters() } else { vols };
        tauri::async_runtime::spawn_blocking(move || {
            candidates
                .into_iter()
                .filter_map(|(letter, label)| {
                    let root = PathBuf::from(format!("{letter}:\\")).join(GDRIVE_ROOT_DIR);
                    is_dir(&root).then(|| gdrive(&root, label))
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default()
    };
    #[cfg(not(windows))]
    let mut found: Vec<Value> = Vec::new();

    #[cfg(target_os = "macos")]
    {
        // macOS mounts under /Volumes; older clients used a home folder.
        if let Ok(entries) = std::fs::read_dir("/Volumes") {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !is_google_drive_volume(&name) {
                    continue;
                }
                let vol = Path::new("/Volumes").join(&name);
                let with_root = vol.join(GDRIVE_ROOT_DIR);
                let root = if is_dir(&with_root) { with_root } else { vol };
                if is_dir(&root) {
                    found.push(gdrive(&root, Some(name)));
                }
            }
        }
    }

    // Legacy "Backup and Sync" put a real folder in the home directory.
    if let Some(home) = home {
        let legacy = home.join("Google Drive");
        let legacy_str = legacy.to_string_lossy().into_owned();
        if is_dir(&legacy) && !found.iter().any(|f| f["path"] == legacy_str.as_str()) {
            found.push(gdrive(&legacy, None));
        }
    }
    found
}

/// The JS `/google\s*drive/i`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_google_drive_volume(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.match_indices("google").any(|(i, g)| {
        lower[i + g.len()..].trim_start().starts_with("drive")
    })
}

/// iCloud Drive's synced folder: the ONLY supported way to reach a user's
/// iCloud files (Apple publishes no iCloud Drive API), so there is
/// deliberately no "log in to iCloud" path anywhere.
fn find_icloud(home: Option<&Path>) -> Vec<Value> {
    let Some(home) = home else { return Vec::new() };
    let candidates = if cfg!(target_os = "macos") {
        vec![home.join("Library").join("Mobile Documents").join("com~apple~CloudDocs")]
    } else {
        vec![home.join("iCloudDrive"), home.join("iCloud Drive")]
    };
    candidates
        .into_iter()
        .filter(|p| is_dir(p))
        .map(|p| json!({ "provider": "icloud", "path": p.to_string_lossy() }))
        .collect()
}

/// All detected cloud roots: Google Drive first, then iCloud.
pub async fn detect_cloud_mounts() -> Vec<Value> {
    let home = home_dir();
    let mut all = find_google_drive(home.as_deref()).await;
    let icloud = tauri::async_runtime::spawn_blocking(move || find_icloud(home.as_deref()))
        .await
        .unwrap_or_default();
    all.extend(icloud);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_powershell_volume_lines() {
        let out = "C:|Windows\r\nG:|americanhoody2002@gmail.com -...\r\nh:|  \r\nD:|\r\nnot a line\r\nZZ:|x\r\n\r\n";
        assert_eq!(
            parse_volumes(out),
            vec![
                ('C', Some("Windows".into())),
                ('G', Some("americanhoody2002@gmail.com -...".into())),
                ('H', None),
                ('D', None),
            ]
        );
        assert_eq!(parse_volumes(""), vec![]);
        // A label containing '|' keeps everything after the first one.
        assert_eq!(parse_volumes("E:|a|b\n"), vec![('E', Some("a|b".into()))]);
    }

    #[test]
    fn google_volume_name_match() {
        assert!(is_google_drive_volume("GoogleDrive"));
        assert!(is_google_drive_volume("Google Drive"));
        assert!(is_google_drive_volume("my GOOGLE   drive stuff"));
        assert!(!is_google_drive_volume("Google Photos"));
        assert!(!is_google_drive_volume("Drive"));
    }

    #[test]
    fn icloud_and_legacy_drive_found_under_home() {
        let home = tempfile::tempdir().unwrap();
        assert!(find_icloud(Some(home.path())).is_empty());
        std::fs::create_dir(home.path().join("iCloudDrive")).unwrap();
        let found = find_icloud(Some(home.path()));
        if !cfg!(target_os = "macos") {
            assert_eq!(found.len(), 1);
            assert_eq!(found[0]["provider"], "icloud");
            assert!(found[0].get("label").is_none(), "iCloud entries carry no label key");
            assert_eq!(
                found[0]["path"],
                home.path().join("iCloudDrive").to_string_lossy().as_ref()
            );
        }

        std::fs::create_dir(home.path().join("Google Drive")).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let g = rt.block_on(find_google_drive(Some(home.path())));
        let legacy = g
            .iter()
            .find(|v| v["path"] == home.path().join("Google Drive").to_string_lossy().as_ref())
            .expect("legacy Backup-and-Sync folder");
        assert_eq!(legacy["provider"], "google-drive");
        assert!(legacy["label"].is_null(), "label key present and null");
    }

    #[test]
    fn detect_never_fails() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let all = rt.block_on(detect_cloud_mounts());
        for v in &all {
            let p = v["provider"].as_str().unwrap();
            assert!(p == "google-drive" || p == "icloud");
            assert!(v["path"].is_string());
        }
    }
}
