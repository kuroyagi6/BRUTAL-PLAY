//! Port of electron/googleDrive.cjs: LIST the media files in the user's Drive
//! and DOWNLOAD the ones they pick. Read-only.
//!
//! Why download instead of stream: a Drive file needs an `Authorization:
//! Bearer` header and an `<audio src>` can't send one. Files are written to a
//! normal, visible folder and handed to the ordinary importer, so metadata, EQ,
//! visualizer, queue and offline play all work with zero engine changes.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use super::auth::fetch_failed;
use super::{js, Drive};

/// Drive's max is 1000; 200 keeps each round-trip responsive.
const PAGE_SIZE: &str = "200";

/// `{ done, total, name }` — `name` is the file's name as given (null at the end).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DriveDownloadProgress {
    pub done: usize,
    pub total: usize,
    pub name: Value,
}

/// `{ paths, failed: [{ name, error }] }`.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DownloadResult {
    pub paths: Vec<String>,
    pub failed: Vec<Value>,
}

/// Strip characters Windows forbids, so a Drive name can't break the write —
/// and can't escape the download folder.
///
/// Port of `safeFileName` with one deliberate difference: the JS trims AFTER
/// neutralising leading dots, so `" .."` came out as `".."` (the parent
/// folder). Here the leading-dot rule is applied again after the trim; that
/// only changes names that start with whitespace followed by dots.
pub(crate) fn safe_file_name(name: Option<&Value>) -> String {
    let raw = if js::truthy(name) { js::string(name) } else { "untitled".to_string() };
    // /[<>:"/\\|?*\x00-\x1f]/g -> '_'
    let replaced: String = raw
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c <= '\u{1f}' { '_' } else { c })
        .collect();
    let cleaned = neutralise_leading_dots(js::trim(&neutralise_leading_dots(&replaced))).to_string();
    // NTFS caps a component at 255; 180 leaves room for the folder.
    let cut = js::slice_utf16(&cleaned, 180);
    if cut.is_empty() {
        "untitled".into()
    } else {
        cut.to_string()
    }
}

/// `.replace(/^\.+/, '_')`
fn neutralise_leading_dots(s: &str) -> std::borrow::Cow<'_, str> {
    let rest = s.trim_start_matches('.');
    if rest.len() == s.len() {
        s.into()
    } else {
        format!("_{rest}").into()
    }
}

fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl Drive {
    /// Where downloaded Drive files land. Visible on purpose — these are the
    /// user's files, not an opaque cache.
    pub(crate) fn download_dir(&self) -> Result<PathBuf, String> {
        self.download_dir.clone().ok_or_else(|| "Failed to get 'music' path".to_string())
    }

    /// GET with the bearer token; turn a non-2xx into the JS error messages.
    async fn drive_fetch(&self, url: &str) -> Result<reqwest::Response, String> {
        let token = self.access_token().await?;
        let res = self.http.get(url).bearer_auth(&token).send().await.map_err(fetch_failed)?;
        if res.status().is_success() {
            return Ok(res);
        }
        let status = res.status().as_u16();
        let detail = match res.json::<Value>().await {
            Ok(body) => {
                let msg = body.get("error").and_then(|e| e.get("message"));
                if js::truthy(msg) {
                    format!(" — {}", js::string(msg))
                } else {
                    String::new()
                }
            }
            Err(_) => String::new(), // non-JSON error body
        };
        if status == 403 {
            // 403 covers two different setup mistakes; key the hint off
            // Google's own message rather than the status code.
            let lower = detail.to_lowercase();
            if lower.contains("insufficient authentication scopes") || lower.contains("insufficientpermissions") {
                return Err(format!(
                    "Drive refused the request{detail} — add the drive.readonly scope under Google Auth Platform > Data Access, then SIGN_OUT and sign in again to mint a new token"
                ));
            }
            return Err(format!(
                "Drive refused the request{detail} (is the Drive API enabled in your Google Cloud project?)"
            ));
        }
        Err(format!("Drive HTTP {status}{detail}"))
    }

    /// One page of the user's audio/video files: `(files, nextPageToken)`.
    pub(crate) async fn list_media_files(&self, page_token: Option<&str>) -> Result<(Vec<Value>, Option<String>), String> {
        let mut params = vec![
            // `contains` on mimeType matches the family: audio/mpeg, audio/flac,
            // video/mp4… without listing every subtype.
            ("q", "(mimeType contains 'audio/' or mimeType contains 'video/') and trashed = false"),
            ("fields", "nextPageToken, files(id, name, mimeType, size, modifiedTime)"),
            ("pageSize", PAGE_SIZE),
            ("orderBy", "name"),
            // Shared drives the user can read, not just My Drive.
            ("supportsAllDrives", "true"),
            ("includeItemsFromAllDrives", "true"),
            ("corpora", "allDrives"),
        ];
        if let Some(t) = page_token.filter(|t| !t.is_empty()) {
            params.push(("pageToken", t));
        }
        let url = format!("{}?{}", self.ep.files, js::search_params(&params));

        let page = async {
            let res = self.drive_fetch(&url).await?;
            let text = res.text().await.map_err(|_| "terminated".to_string())?;
            serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())
        };
        let json = tokio::time::timeout(self.list_timeout, page)
            .await
            .map_err(|_| "This operation was aborted".to_string())??;

        let files = match json.get("files") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a.clone(),
            Some(_) => return Err("Drive returned a malformed file list".into()),
        };
        let next = json.get("nextPageToken").filter(|v| js::truthy(Some(v))).map(|v| js::string(Some(v)));
        Ok((files, next))
    }

    /// Walk every page; `on_page(total_so_far)` after each one.
    pub(crate) async fn list_all_media_files(&self, mut on_page: impl FnMut(usize)) -> Result<Vec<Value>, String> {
        let mut all = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let (files, next) = self.list_media_files(page_token.as_deref()).await?;
            all.extend(files);
            on_page(all.len());
            page_token = next;
            if page_token.is_none() {
                return Ok(all);
            }
        }
    }

    /// Download one file into the Drive folder; returns its local path.
    ///
    /// Skips the transfer when a file of the same name AND byte size is already
    /// there (re-importing is cheap and never duplicates). Streams to
    /// `<name>.part` and renames, removing the partial file on any failure so
    /// it can't look like a real track.
    pub(crate) async fn download_file(&self, file: &Value) -> Result<String, String> {
        let dir = self.download_dir()?;
        tokio::fs::create_dir_all(&dir).await.map_err(|e| e.to_string())?;

        let dest = dir.join(safe_file_name(file.get("name")));
        // `file.size ? Number(file.size) : null` — Drive sends size as a STRING.
        let size = file.get("size");
        let expected = js::truthy(size).then(|| js::number(size));

        if let Ok(meta) = tokio::fs::metadata(&dest).await {
            match expected {
                None => return Ok(path_string(&dest)),
                Some(n) if meta.len() as f64 == n => return Ok(path_string(&dest)),
                _ => {} // size mismatch: an earlier download was cut short; redo it
            }
        }

        let url = format!(
            "{}/{}?{}",
            self.ep.files,
            js::encode_uri_component(&js::string(file.get("id"))),
            js::search_params(&[("alt", "media"), ("supportsAllDrives", "true")])
        );
        let res = self.drive_fetch(&url).await?;

        let mut tmp = dest.clone().into_os_string();
        tmp.push(".part");
        let tmp = PathBuf::from(tmp);
        let written = async {
            stream_to_file(res, &tmp).await?;
            tokio::fs::rename(&tmp, &dest).await.map_err(|e| e.to_string())
        };
        match written.await {
            Ok(()) => Ok(path_string(&dest)),
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp).await; // nothing to clean is fine
                Err(e)
            }
        }
    }

    /// Download several files in order, reporting progress per file.
    pub(crate) async fn download_files(
        &self,
        files: &[Value],
        mut on_progress: impl FnMut(DriveDownloadProgress),
    ) -> DownloadResult {
        let total = files.len();
        let mut paths = Vec::new();
        let mut failed = Vec::new();
        for (i, file) in files.iter().enumerate() {
            let name = file.get("name").cloned().unwrap_or(Value::Null);
            on_progress(DriveDownloadProgress { done: i, total, name: name.clone() });
            match self.download_file(file).await {
                Ok(p) => paths.push(p),
                Err(e) => {
                    log::warn!("[drive] Drive download failed: {} {e}", js::string(Some(&name)));
                    failed.push(serde_json::json!({ "name": name, "error": e }));
                }
            }
        }
        on_progress(DriveDownloadProgress { done: total, total, name: Value::Null });
        DownloadResult { paths, failed }
    }
}

/// Stream the body to disk chunk by chunk (the JS buffered the whole file in
/// RAM first; the result on disk is identical).
async fn stream_to_file(mut res: reqwest::Response, path: &Path) -> Result<(), String> {
    let mut out = tokio::fs::File::create(path).await.map_err(|e| e.to_string())?;
    // Node's body-read failure message.
    while let Some(chunk) = res.chunk().await.map_err(|_| "terminated".to_string())? {
        out.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    // Flush before the handle drops, or Windows refuses the rename.
    out.flush().await.map_err(|e| e.to_string())?;
    drop(out);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sfn(s: &str) -> String {
        safe_file_name(Some(&json!(s)))
    }

    // Port of electron/googleDrive.test.cjs (19 checks).
    #[test]
    fn safe_file_name_js_suite() {
        assert_eq!(sfn("song.mp3"), "song.mp3", "plain name");
        assert_eq!(sfn("Antoine Waish - beats 78.m4a"), "Antoine Waish - beats 78.m4a", "spaces and dashes kept");
        assert_eq!(sfn("Antoiné Waish — beats.m4a"), "Antoiné Waish — beats.m4a", "unicode kept");

        assert_eq!(sfn("AC:DC.mp3"), "AC_DC.mp3", "colon replaced");
        assert_eq!(sfn("what?.mp3"), "what_.mp3", "question mark replaced");
        assert_eq!(sfn("a\"b|c*d.mp3"), "a_b_c_d.mp3", "quotes and pipes replaced");
        assert_eq!(sfn("bad\u{1}name.mp3"), "bad_name.mp3", "control chars replaced");

        assert_eq!(sfn("evil/../../boot.mp3"), "evil_.._.._boot.mp3", "forward slashes replaced");
        assert_eq!(sfn("evil\\..\\boot.mp3"), "evil_.._boot.mp3", "backslashes replaced");
        assert_eq!(sfn("C:\\Windows\\System32\\x.dll"), "C__Windows_System32_x.dll", "absolute path flattened");
        assert_eq!(sfn(".."), "_", "leading dots neutralized");
        assert_eq!(sfn("...\\..\\x.mp3"), "__.._x.mp3", "deep traversal neutralized");
        assert_eq!(sfn(".hidden.mp3"), "_hidden.mp3", "dotfile neutralized");

        assert_eq!(sfn(""), "untitled", "empty name");
        assert_eq!(safe_file_name(Some(&Value::Null)), "untitled", "null name");
        assert_eq!(safe_file_name(None), "untitled", "undefined name");
        assert_eq!(sfn("   "), "untitled", "whitespace only");

        let long = format!("{}.mp3", "a".repeat(500));
        assert_eq!(sfn(&long).chars().count(), 180, "long name truncated");
        assert!(sfn(&long).starts_with("aaa"), "truncated name is still non-empty");
    }

    /// Outputs of the JS safeFileName under node for the same inputs.
    #[test]
    fn safe_file_name_matches_node_golden() {
        let cases: Vec<(Value, &str)> = vec![
            (json!("a\u{0085}b"), "a\u{0085}b"),
            (json!("\u{feff}name\u{feff}"), "name"),
            (json!("\u{a0}x\u{3000}"), "x"),
            (json!("x\u{2028}"), "x"),
            (json!("...."), "_"),
            (json!("."), "_"),
            (json!(". ."), "_ ."),
            (json!("a/b\\c"), "a_b_c"),
            (json!("CON.mp3"), "CON.mp3"),
            (json!("\u{0}\u{1f}"), "__"),
            (json!("\u{7f}.mp3"), "\u{7f}.mp3"),
            (json!("ok."), "ok."),
            (json!("trail "), "trail"),
            (json!("<>:\"/\\|?*"), "_________"),
            (json!(123), "123"),
            (json!(0), "untitled"),
            (json!(true), "true"),
            (json!(false), "untitled"),
            (json!([]), "untitled"),
            (json!(["a", "b"]), "a,b"),
            (json!({}), "[object Object]"),
            (json!(1.5), "1.5"),
        ];
        for (input, want) in cases {
            assert_eq!(safe_file_name(Some(&input)), want, "input {input}");
        }
        // 200 UTF-16 units in, 180 out (90 emoji); 200 'é' in, 180 out.
        assert_eq!(sfn(&"😀".repeat(100)), "😀".repeat(90));
        assert_eq!(sfn(&"é".repeat(200)), "é".repeat(180));
    }

    /// The one intentional divergence: whitespace before leading dots.
    /// node gives ".." / "..x" / ".hidden" for these.
    #[test]
    fn safe_file_name_closes_the_whitespace_dot_hole() {
        assert_eq!(sfn(" .."), "_");
        assert_eq!(sfn(" ..x"), "_x");
        assert_eq!(sfn("  .hidden  "), "_hidden");
        assert_ne!(sfn("\t.."), "..");
    }

    #[test]
    fn safe_file_name_never_yields_a_traversal_component() {
        for s in ["..", " ..", "\u{a0}..", "\u{feff}..", ". .", "...", "/..", "\\..", " . ", "."] {
            let out = sfn(s);
            assert!(out != "." && out != ".." && !out.contains(['/', '\\']), "{s:?} -> {out:?}");
        }
    }
}
