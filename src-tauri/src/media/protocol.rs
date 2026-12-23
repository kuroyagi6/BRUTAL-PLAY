//! The `local-media` protocol: port of electron/localMediaProtocol.cjs.
//!
//! Serving media is not just "return the bytes". A media element seeks by
//! issuing repeated Range requests, and Chromium's loader refuses to seek
//! unless every response carries a correct 206, a Content-Range, and strong
//! validators (ETag / Last-Modified) proving the ranges refer to one unchanging
//! resource.
//!
//! Everything here is a plain function of (request, resolver) → response, so
//! it is unit-tested without a webview. The only Tauri-specific step (spawning
//! it per request and handing the result to the responder) is in `media.rs`.
//!
//! Tauri's custom-protocol responder takes a whole body, it cannot stream. So
//! instead of piping the file (Electron used `net.fetch` on a file:// URL), a
//! range response carries at most [`Limits::chunk`] bytes and says so in
//! Content-Range. That is valid HTTP, and Chromium's media loader simply asks
//! for the next range. RAM per request stays bounded however large the file.

use std::fs::{File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use percent_encoding::percent_decode_str;
use tauri::http::{header, Method, Request, Response, StatusCode};

/// Byte caps for one response.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Most bytes a 206 carries. Larger ranges are trimmed (Content-Range says so).
    pub chunk: u64,
    /// A request with no Range gets a plain 200 with the whole file up to this
    /// size. Media elements always send Range, so this only serves fetch().
    /// Above it the reply is the first chunk as a 206 rather than gigabytes in RAM.
    pub full_body: u64,
}

pub const DEFAULT_LIMITS: Limits = Limits {
    chunk: 2 * 1024 * 1024,
    full_body: 64 * 1024 * 1024,
};

/// MIME types for the extensions the app imports. Same table as the JS;
/// anything else falls back to `mime_guess`, then application/octet-stream.
const MIME_TYPES: &[(&str, &str)] = &[
    ("mp3", "audio/mpeg"),
    ("flac", "audio/x-flac"),
    ("wav", "audio/wav"),
    ("ogg", "audio/ogg"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("opus", "audio/opus"),
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("webm", "video/webm"),
    ("ogv", "video/ogg"),
];

pub fn mime_for(path: &Path) -> String {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext.is_empty() {
        return "application/octet-stream".into();
    }
    if let Some((_, mime)) = MIME_TYPES.iter().find(|(e, _)| *e == ext) {
        return (*mime).into();
    }
    mime_guess::from_ext(&ext)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .into()
}

/// Result of parsing a Range header against a known size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteRange {
    /// No Range header → full-body path.
    Absent,
    /// Inclusive byte range.
    Sat(u64, u64),
    /// → 416.
    Unsat,
}

/// Leading ASCII digits of `s`, parsed like JS `parseInt` would (saturating
/// instead of going to a float, which compares the same for any real size).
fn leading_digits(s: &str) -> (Option<i128>, usize) {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return (None, 0);
    }
    let v = s.as_bytes()[..n].iter().fold(0i128, |acc, d| {
        acc.checked_mul(10)
            .and_then(|a| a.checked_add(i128::from(d - b'0')))
            .unwrap_or(i128::MAX)
    });
    (Some(v), n)
}

/// The JS regex `/bytes=(\d*)-(\d*)/`: first occurrence of `bytes=` followed
/// by digits and a dash. Returns (start, end) as optional numbers, or None
/// when nothing matches.
fn match_bytes_spec(h: &str) -> Option<(Option<i128>, Option<i128>)> {
    let mut from = 0;
    while let Some(i) = h[from..].find("bytes=") {
        let rest = &h[from + i + "bytes=".len()..];
        let (start, n) = leading_digits(rest);
        if rest.as_bytes().get(n) == Some(&b'-') {
            let (end, _) = leading_digits(&rest[n + 1..]);
            return Some((start, end));
        }
        from += i + 1;
    }
    None
}

/// Port of `parseRange`, quirks included: only the first range of a
/// multi-range header counts, and a header that doesn't parse at all means
/// "the whole file" (a 206 for everything), exactly as the JS did.
pub fn parse_range(header: Option<&str>, size: u64) -> ByteRange {
    let h = match header {
        Some(h) if !h.is_empty() => h,
        _ => return ByteRange::Absent,
    };
    let size = i128::from(size);
    let (s, e) = match_bytes_spec(h).unwrap_or((None, None));
    let (start, mut end) = match (s, e) {
        (None, None) => (0, size - 1),
        (None, Some(n)) => ((size - n).max(0), size - 1), // suffix: last N bytes
        (Some(s), None) => (s, size - 1),
        (Some(s), Some(e)) => (s, e),
    };
    end = end.min(size - 1);
    if start > end || start >= size {
        return ByteRange::Unsat;
    }
    // 0 <= start <= end < size here, so both fit in u64.
    ByteRange::Sat(start as u64, end as u64)
}

/// Port of `pathFromRequest`: the request URI's path, percent-decoded, minus
/// the leading slash before a drive letter, with Windows separators.
///
/// `playableUrl()` sends `http://local-media.localhost/<encodeURIComponent(path)>`,
/// which wry hands over as `local-media://localhost/<same>`. Decoding that
/// yields exactly what Electron decoded from `local-media:///<path>`, except
/// that `#`, `?` and `%` in file names now survive (Electron cut the URL at
/// them), and a UNC path keeps its `\\server` prefix (Electron produced
/// `\\\server`, which Windows can't open).
pub fn path_from_uri_path(uri_path: &str) -> Option<String> {
    let mut p = percent_decode_str(uri_path).decode_utf8().ok()?.into_owned();
    if cfg!(windows) {
        let b = p.as_bytes();
        if b.first() == Some(&b'/') && (b.get(2) == Some(&b':') || b.get(1) == Some(&b':')) {
            p.remove(0);
        } else if p.starts_with("///") && !p.starts_with("////") {
            p.remove(0); // UNC: ///server/share → //server/share
        }
        p = p.replace('/', "\\");
    }
    Some(p)
}

/// Origins allowed to read responses cross-origin: the app itself in prod
/// (WebView2 serves it at http(s)://tauri.localhost, macOS/Linux at
/// tauri://localhost) and the dev server on loopback. Electron sent `*`; a
/// third-party frame (the YouTube embed, say) must not be able to fetch
/// arbitrary local files, so the origin is checked instead.
fn origin_allowed(origin: &str) -> bool {
    const APP: &[&str] = &[
        "http://tauri.localhost",
        "https://tauri.localhost",
        "tauri://localhost",
        "http://local-media.localhost",
        "https://local-media.localhost",
        "local-media://localhost",
    ];
    if APP.contains(&origin) {
        return true;
    }
    ["http://localhost", "http://127.0.0.1", "http://[::1]"]
        .iter()
        .any(|base| {
            origin == *base
                || origin
                    .strip_prefix(base)
                    .and_then(|r| r.strip_prefix(':'))
                    .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
        })
}

fn header_str(req: &Request<Vec<u8>>, name: header::HeaderName) -> Option<&str> {
    req.headers().get(name).and_then(|v| v.to_str().ok())
}

/// CORS headers for a response to `req`. No Origin (a plain <audio>/<video>
/// load) → `*`, like Electron. An allowed origin is echoed. Anything else gets
/// nothing, so the browser withholds the body.
fn cors(req: &Request<Vec<u8>>, mut b: tauri::http::response::Builder) -> tauri::http::response::Builder {
    match header_str(req, header::ORIGIN) {
        None => b = b.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        Some(o) if origin_allowed(o) => {
            b = b
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, o)
                .header(header::VARY, "Origin");
        }
        Some(_) => b = b.header(header::VARY, "Origin"),
    }
    b.header(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        "Content-Range, Content-Length, Accept-Ranges, ETag, Last-Modified",
    )
}

fn plain(req: &Request<Vec<u8>>, status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    cors(req, Response::builder())
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(msg.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// Milliseconds since the epoch, floored like JS `Math.floor(stat.mtimeMs)`.
fn mtime_ms(meta: &Metadata) -> i128 {
    let Ok(t) = meta.modified() else { return 0 };
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_nanos() / 1_000_000) as i128,
        Err(e) => -(e.duration().as_nanos().div_ceil(1_000_000) as i128),
    }
}

/// IMF-fixdate, byte-identical to JS `new Date(ms).toUTCString()`.
pub fn http_date(ms: i128) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i128::from(month <= 2);
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        DAYS[(days + 4).rem_euclid(7) as usize],
        day,
        MONTHS[(month - 1) as usize],
        year,
        sod / 3600,
        sod % 3600 / 60,
        sod % 60
    )
}

/// Read `len` bytes at `start`. Returns fewer if the file shrank meanwhile.
fn read_slice(path: &Path, start: u64, len: u64) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    f.take(len).read_to_end(&mut buf)?;
    Ok(buf)
}

/// The protocol handler: one request in, one response out. Blocking (stat +
/// read), so the caller runs it on a blocking thread.
pub fn handle(req: &Request<Vec<u8>>, resolve: impl Fn(&str) -> Option<PathBuf>) -> Response<Vec<u8>> {
    handle_with(req, resolve, DEFAULT_LIMITS)
}

pub fn handle_with(
    req: &Request<Vec<u8>>,
    resolve: impl Fn(&str) -> Option<PathBuf>,
    limits: Limits,
) -> Response<Vec<u8>> {
    let method = req.method();

    // CORS preflight: a suffix Range (bytes=-N) isn't a safelisted header, so a
    // crossorigin media element or a fetch() asks first.
    if method == Method::OPTIONS {
        let allow_headers = header_str(req, header::ACCESS_CONTROL_REQUEST_HEADERS).unwrap_or("Range");
        return cors(req, Response::builder())
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, allow_headers)
            .header(header::ACCESS_CONTROL_MAX_AGE, "86400")
            .body(Vec::new())
            .unwrap_or_else(|_| Response::new(Vec::new()));
    }
    if method != Method::GET && method != Method::HEAD {
        return cors(req, Response::builder())
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .header(header::ALLOW, "GET, HEAD, OPTIONS")
            .body(Vec::new())
            .unwrap_or_else(|_| Response::new(Vec::new()));
    }
    let head = method == Method::HEAD;

    let Some(raw) = path_from_uri_path(req.uri().path()) else {
        // JS: decodeURIComponent threw → caught → 500.
        log::error!("local-media: undecodable path: {}", req.uri().path());
        return plain(req, StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error");
    };
    let Some(resolved) = resolve(&raw) else {
        log::warn!("local-media: file not found: {raw}");
        return plain(req, StatusCode::NOT_FOUND, "File not found");
    };
    let meta = match std::fs::metadata(&resolved) {
        Ok(m) if m.is_file() => m,
        Ok(_) => {
            log::warn!("local-media: not a file: {}", resolved.display());
            return plain(req, StatusCode::NOT_FOUND, "File not found");
        }
        Err(e) => {
            log::error!("local-media: stat failed for {}: {e}", resolved.display());
            return plain(req, StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error");
        }
    };
    let size = meta.len();
    let ms = mtime_ms(&meta);

    let base = cors(req, Response::builder())
        .header(header::CONTENT_TYPE, mime_for(&resolved))
        .header(header::ACCEPT_RANGES, "bytes")
        // Strong validators: the media loader needs these to trust that
        // multiple range requests (i.e. seeking) refer to the same resource.
        .header(header::ETAG, format!("\"{size}-{ms}\""))
        .header(header::LAST_MODIFIED, http_date(ms));

    let range = match parse_range(header_str(req, header::RANGE), size) {
        ByteRange::Unsat => {
            return base
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Vec::new())
                .unwrap_or_else(|_| Response::new(Vec::new()));
        }
        ByteRange::Absent if size <= limits.full_body => None,
        // Too big to hand over whole: serve the first chunk as a range instead.
        ByteRange::Absent => Some((0, size - 1)),
        ByteRange::Sat(s, e) => Some((s, e)),
    };

    let (status, start, len) = match range {
        None => (StatusCode::OK, 0, size),
        Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, (e - s + 1).min(limits.chunk.max(1))),
    };

    let body = if head || len == 0 {
        Vec::new()
    } else {
        match read_slice(&resolved, start, len) {
            Ok(b) => b,
            Err(e) => {
                log::error!("local-media: read failed for {}: {e}", resolved.display());
                return plain(req, StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error");
            }
        }
    };
    // The file can shrink between stat and read; describe what was really sent.
    let sent = if head || len == 0 { len } else { body.len() as u64 };
    if status == StatusCode::PARTIAL_CONTENT && sent == 0 {
        return base
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{size}"))
            .body(Vec::new())
            .unwrap_or_else(|_| Response::new(Vec::new()));
    }

    let mut b = base.status(status).header(header::CONTENT_LENGTH, sent.to_string());
    if status == StatusCode::PARTIAL_CONTENT {
        b = b.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{size}", start + sent - 1),
        );
    }
    b.body(body).unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SIZE: u64 = 1000;

    // ── parseRange: the electron/localMediaProtocol.test.cjs cases ──
    #[test]
    fn js_suite_parse_range() {
        use ByteRange::*;
        let cases: &[(&str, Option<&str>, u64, ByteRange)] = &[
            ("absent range -> null", None, SIZE, Absent),
            ("empty range -> null", Some(""), SIZE, Absent),
            ("closed range", Some("bytes=100-199"), SIZE, Sat(100, 199)),
            ("open-ended range", Some("bytes=100-"), SIZE, Sat(100, 999)),
            ("from zero", Some("bytes=0-"), SIZE, Sat(0, 999)),
            ("single byte", Some("bytes=0-0"), SIZE, Sat(0, 0)),
            ("last byte", Some("bytes=999-999"), SIZE, Sat(999, 999)),
            ("suffix range", Some("bytes=-500"), SIZE, Sat(500, 999)),
            ("suffix larger than file clamps to 0", Some("bytes=-5000"), SIZE, Sat(0, 999)),
            ("end beyond eof clamps", Some("bytes=900-99999"), SIZE, Sat(900, 999)),
            ("start at eof is unsatisfiable", Some("bytes=1000-"), SIZE, Unsat),
            ("start past eof is unsatisfiable", Some("bytes=5000-6000"), SIZE, Unsat),
            ("inverted range is unsatisfiable", Some("bytes=500-100"), SIZE, Unsat),
            ("empty file is unsatisfiable", Some("bytes=0-"), 0, Unsat),
        ];
        for (name, h, size, want) in cases {
            assert_eq!(parse_range(*h, *size), *want, "{name}");
        }
        // A full-file request must cover exactly [0, size-1].
        let Sat(s, e) = parse_range(Some("bytes=0-"), SIZE) else { panic!("full range") };
        assert_eq!(e - s + 1, SIZE, "full range length equals size");
    }

    // ── parseRange parity: rows generated by running the real JS parseRange
    // (electron/localMediaProtocol.cjs) under node on the same inputs. ──
    #[test]
    fn parse_range_matches_js_output() {
        use ByteRange::*;
        let rows: &[(Option<&str>, u64, ByteRange)] = &[
            (None, 0, Absent), (None, 1, Absent), (None, 1000, Absent),
            (Some(""), 0, Absent), (Some(""), 1, Absent), (Some(""), 1000, Absent),
            (Some("bytes=0-"), 0, Unsat), (Some("bytes=0-"), 1, Sat(0, 0)), (Some("bytes=0-"), 1000, Sat(0, 999)),
            (Some("bytes=0-0"), 0, Unsat), (Some("bytes=0-0"), 1, Sat(0, 0)), (Some("bytes=0-0"), 1000, Sat(0, 0)),
            (Some("bytes=100-199"), 0, Unsat), (Some("bytes=100-199"), 1, Unsat), (Some("bytes=100-199"), 1000, Sat(100, 199)),
            (Some("bytes=100-"), 0, Unsat), (Some("bytes=100-"), 1, Unsat), (Some("bytes=100-"), 1000, Sat(100, 999)),
            (Some("bytes=-500"), 0, Unsat), (Some("bytes=-500"), 1, Sat(0, 0)), (Some("bytes=-500"), 1000, Sat(500, 999)),
            (Some("bytes=-5000"), 0, Unsat), (Some("bytes=-5000"), 1, Sat(0, 0)), (Some("bytes=-5000"), 1000, Sat(0, 999)),
            (Some("bytes=-0"), 0, Unsat), (Some("bytes=-0"), 1, Unsat), (Some("bytes=-0"), 1000, Unsat),
            (Some("bytes=-"), 0, Unsat), (Some("bytes=-"), 1, Sat(0, 0)), (Some("bytes=-"), 1000, Sat(0, 999)),
            (Some("bytes=999-999"), 0, Unsat), (Some("bytes=999-999"), 1, Unsat), (Some("bytes=999-999"), 1000, Sat(999, 999)),
            (Some("bytes=1000-"), 0, Unsat), (Some("bytes=1000-"), 1, Unsat), (Some("bytes=1000-"), 1000, Unsat),
            (Some("bytes=5000-6000"), 0, Unsat), (Some("bytes=5000-6000"), 1, Unsat), (Some("bytes=5000-6000"), 1000, Unsat),
            (Some("bytes=500-100"), 0, Unsat), (Some("bytes=500-100"), 1, Unsat), (Some("bytes=500-100"), 1000, Unsat),
            (Some("bytes=900-99999"), 0, Unsat), (Some("bytes=900-99999"), 1, Unsat), (Some("bytes=900-99999"), 1000, Sat(900, 999)),
            (Some("bytes=0-1,5-9"), 0, Unsat), (Some("bytes=0-1,5-9"), 1, Sat(0, 0)), (Some("bytes=0-1,5-9"), 1000, Sat(0, 1)),
            (Some("items=0-5"), 0, Unsat), (Some("items=0-5"), 1, Sat(0, 0)), (Some("items=0-5"), 1000, Sat(0, 999)),
            (Some("garbage"), 0, Unsat), (Some("garbage"), 1, Sat(0, 0)), (Some("garbage"), 1000, Sat(0, 999)),
            (Some("bytes = 1-2"), 0, Unsat), (Some("bytes = 1-2"), 1, Sat(0, 0)), (Some("bytes = 1-2"), 1000, Sat(0, 999)),
            (Some("BYTES=1-2"), 0, Unsat), (Some("BYTES=1-2"), 1, Sat(0, 0)), (Some("BYTES=1-2"), 1000, Sat(0, 999)),
            (Some("xbytes=10-20y"), 0, Unsat), (Some("xbytes=10-20y"), 1, Unsat), (Some("xbytes=10-20y"), 1000, Sat(10, 20)),
            (Some("bytes=99999999999999999999999-"), 0, Unsat), (Some("bytes=99999999999999999999999-"), 1, Unsat), (Some("bytes=99999999999999999999999-"), 1000, Unsat),
            (Some("bytes=-99999999999999999999999"), 0, Unsat), (Some("bytes=-99999999999999999999999"), 1, Sat(0, 0)), (Some("bytes=-99999999999999999999999"), 1000, Sat(0, 999)),
            (Some("bytes=1-99999999999999999999999"), 0, Unsat), (Some("bytes=1-99999999999999999999999"), 1, Unsat), (Some("bytes=1-99999999999999999999999"), 1000, Sat(1, 999)),
            (Some("bytes=0001-0002"), 0, Unsat), (Some("bytes=0001-0002"), 1, Unsat), (Some("bytes=0001-0002"), 1000, Sat(1, 2)),
            (Some("bytes=1-2-3"), 0, Unsat), (Some("bytes=1-2-3"), 1, Unsat), (Some("bytes=1-2-3"), 1000, Sat(1, 2)),
            (Some("bytes=abc-def"), 0, Unsat), (Some("bytes=abc-def"), 1, Sat(0, 0)), (Some("bytes=abc-def"), 1000, Sat(0, 999)),
            (Some("bytes=7"), 0, Unsat), (Some("bytes=7"), 1, Sat(0, 0)), (Some("bytes=7"), 1000, Sat(0, 999)),
            (Some("bytes=,3-4"), 0, Unsat), (Some("bytes=,3-4"), 1, Sat(0, 0)), (Some("bytes=,3-4"), 1000, Sat(0, 999)),
        ];
        for (h, size, want) in rows {
            assert_eq!(parse_range(*h, *size), *want, "header {h:?} size {size}");
        }
        // Digits past i128 saturate instead of overflowing.
        let huge = format!("bytes={}-", "9".repeat(400));
        assert_eq!(parse_range(Some(&huge), 1000), Unsat);
    }

    // ── path derivation parity: (URI path Rust receives from playableUrl,
    // the real native path, what Electron's pathFromRequest derived from the
    // stored local-media:///… URL). Generated with node from the verbatim JS. ──
    #[cfg(windows)]
    #[test]
    fn path_from_uri_matches_electron() {
        let rows: &[(&str, &str, &str)] = &[
            ("/C%3A%2FMusic%2Fx.flac", "C:\\Music\\x.flac", "C:\\Music\\x.flac"),
            ("/C%3A%2FMusic%2FArtist%20Name%2F01%20-%20Song%20(Live).mp3", "C:\\Music\\Artist Name\\01 - Song (Live).mp3", "C:\\Music\\Artist Name\\01 - Song (Live).mp3"),
            ("/D%3A%2F%C3%9Cn%C3%AFc%C3%B6d%C3%A9%2F%E6%97%A5%E6%9C%AC%E8%AA%9E%E3%81%AE%E6%9B%B2.flac", "D:\\Ünïcödé\\日本語の曲.flac", "D:\\Ünïcödé\\日本語の曲.flac"),
            ("/E%3A%2FVideos%2FClip%20%5B1080p%5D%20%7Bfinal%7D.mkv", "E:\\Videos\\Clip [1080p] {final}.mkv", "E:\\Videos\\Clip [1080p] {final}.mkv"),
            ("/C%3A%2FMusic%2FAC~DC%2FIt's%20A%20Long%20Way!.m4a", "C:\\Music\\AC~DC\\It's A Long Way!.m4a", "C:\\Music\\AC~DC\\It's A Long Way!.m4a"),
            ("/C%3A%2FMusic%2Fa%2Bb%3Dc%3Bd%2Ce%40f%24g%26h.ogg", "C:\\Music\\a+b=c;d,e@f$g&h.ogg", "C:\\Music\\a+b=c;d,e@f$g&h.ogg"),
            ("/C%3A%2FMusic%2Ftab%60caret%5Epipe.wav", "C:\\Music\\tab`caret^pipe.wav", "C:\\Music\\tab`caret^pipe.wav"),
            ("/c%3A%2Flower%2Fcase.MP3", "c:\\lower\\case.MP3", "c:\\lower\\case.MP3"),
            // Electron got these wrong (URL cut at #/?, % threw, %20 decoded,
            // UNC got a third backslash); Rust gets the real path.
            ("/C%3A%2FMusic%2F%231%20Hit.mp3", "C:\\Music\\#1 Hit.mp3", "C:\\Music\\"),
            ("/C%3A%2FMusic%2F100%25%20Pure.mp3", "C:\\Music\\100% Pure.mp3", "THROW:URI malformed"),
            ("/C%3A%2FMusic%2FWhy%3F.mp3", "C:\\Music\\Why?.mp3", "C:\\Music\\Why"),
            ("/C%3A%2FMusic%2FMy%2520Song.mp3", "C:\\Music\\My%20Song.mp3", "C:\\Music\\My Song.mp3"),
            ("/%2F%2Fserver%2Fshare%2FMusic%2Fx.flac", "\\\\server\\share\\Music\\x.flac", "\\\\\\server\\share\\Music\\x.flac"),
        ];
        let mut same = 0;
        for (uri, native, electron) in rows {
            assert_eq!(path_from_uri_path(uri).as_deref(), Some(*native), "uri {uri}");
            if native == electron {
                same += 1;
            }
        }
        assert_eq!(same, 8, "every path Electron handled correctly derives identically");

        // Stored URLs written as plain slashes (no encoding) decode the same way.
        assert_eq!(path_from_uri_path("/C:/Music/x.flac").as_deref(), Some("C:\\Music\\x.flac"));
        // JS quirk kept: '/:' also loses its slash.
        assert_eq!(path_from_uri_path("/:x").as_deref(), Some(":x"));
        // Invalid UTF-8 after decoding → None (the JS threw → 500).
        assert_eq!(path_from_uri_path("/%FF%FE"), None);
    }

    #[test]
    fn http_date_matches_js_to_utc_string() {
        let rows: &[(i128, &str)] = &[
            (0, "Thu, 01 Jan 1970 00:00:00 GMT"),
            (999, "Thu, 01 Jan 1970 00:00:00 GMT"),
            (1000, "Thu, 01 Jan 1970 00:00:01 GMT"),
            (951782400000, "Tue, 29 Feb 2000 00:00:00 GMT"),
            (951868799999, "Tue, 29 Feb 2000 23:59:59 GMT"),
            (1798000000123, "Wed, 23 Dec 2026 04:26:40 GMT"),
            (4102444800000, "Fri, 01 Jan 2100 00:00:00 GMT"),
            (-1500, "Wed, 31 Dec 1969 23:59:58 GMT"),
            (-86400001, "Tue, 30 Dec 1969 23:59:59 GMT"),
            (253402300799000, "Fri, 31 Dec 9999 23:59:59 GMT"),
            (1735689599000, "Tue, 31 Dec 2024 23:59:59 GMT"),
        ];
        for (ms, want) in rows {
            assert_eq!(http_date(*ms), *want, "ms {ms}");
        }
    }

    #[test]
    fn mime_types_cover_audio_and_video() {
        let m = |p: &str| mime_for(Path::new(p));
        assert_eq!(m("a.mp3"), "audio/mpeg");
        assert_eq!(m("a.FLAC"), "audio/x-flac");
        assert_eq!(m("a.wav"), "audio/wav");
        assert_eq!(m("a.ogg"), "audio/ogg");
        assert_eq!(m("a.m4a"), "audio/mp4");
        assert_eq!(m("a.aac"), "audio/aac");
        assert_eq!(m("a.opus"), "audio/opus");
        assert_eq!(m("a.mp4"), "video/mp4");
        assert_eq!(m("a.M4V"), "video/mp4");
        assert_eq!(m("a.webm"), "video/webm");
        assert_eq!(m("a.ogv"), "video/ogg");
        // Imported types the JS table missed get a real type now.
        assert_eq!(m("a.mkv"), "video/x-matroska");
        assert_eq!(m("a.mov"), "video/quicktime");
        assert!(m("a.wma").starts_with("audio/"));
        assert_eq!(m("noext"), "application/octet-stream");
        assert_eq!(m("a.zzzunknown"), "application/octet-stream");
    }

    // ── the handler, against real files ──

    struct Fixture {
        _dir: tempfile::TempDir,
        path: PathBuf,
        data: Vec<u8>,
    }

    fn fixture(name: &str, len: usize) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let data: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
        std::fs::File::create(&path).unwrap().write_all(&data).unwrap();
        Fixture { _dir: dir, path, data }
    }

    /// The URI path WebView2 + wry deliver for playableUrl(nativePath):
    /// encodeURIComponent of the whole path after the leading slash.
    fn uri_for(native: &Path) -> String {
        use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
        // encodeURIComponent leaves A-Z a-z 0-9 - _ . ! ~ * ' ( ) alone.
        const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
            .remove(b'-').remove(b'_').remove(b'.').remove(b'!')
            .remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');
        let s = native.to_string_lossy().replace('\\', "/");
        format!(
            "local-media://localhost/{}",
            utf8_percent_encode(&s, COMPONENT)
        )
    }

    fn get(native: &Path, method: &str, headers: &[(&str, &str)]) -> Request<Vec<u8>> {
        let mut b = Request::builder().method(method).uri(uri_for(native));
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        b.body(Vec::new()).unwrap()
    }

    fn resolver(raw: &str) -> Option<PathBuf> {
        crate::paths::resolve_existing_path(raw)
    }

    fn h<'a>(r: &'a Response<Vec<u8>>, name: &str) -> Option<&'a str> {
        r.headers().get(name).and_then(|v| v.to_str().ok())
    }

    const SMALL: Limits = Limits { chunk: 64, full_body: 256 };

    #[test]
    fn closed_range_is_206_with_exact_bytes_and_validators() {
        let f = fixture("song.flac", 1000);
        let r = handle_with(&get(&f.path, "GET", &[("Range", "bytes=100-199")]), resolver, SMALL);
        assert_eq!(r.status(), 206);
        assert_eq!(r.body().as_slice(), &f.data[100..164], "trimmed to one chunk");
        assert_eq!(h(&r, "content-range"), Some("bytes 100-163/1000"));
        assert_eq!(h(&r, "content-length"), Some("64"));
        assert_eq!(h(&r, "accept-ranges"), Some("bytes"));
        assert_eq!(h(&r, "content-type"), Some("audio/x-flac"));
        assert_eq!(h(&r, "access-control-allow-origin"), Some("*"));
        let etag = h(&r, "etag").unwrap();
        assert!(etag.starts_with("\"1000-") && etag.ends_with('"'), "{etag}");
        assert!(h(&r, "last-modified").unwrap().ends_with(" GMT"));

        // Within the chunk cap, the exact requested range comes back.
        let r = handle(&get(&f.path, "GET", &[("Range", "bytes=100-199")]), resolver);
        assert_eq!(r.body().as_slice(), &f.data[100..200]);
        assert_eq!(h(&r, "content-range"), Some("bytes 100-199/1000"));
        assert_eq!(h(&r, "content-length"), Some("100"));
    }

    #[test]
    fn validators_match_the_js_formula() {
        let f = fixture("v.mp3", 10);
        let t = UNIX_EPOCH + std::time::Duration::from_millis(1_798_000_000_123);
        std::fs::File::options().write(true).open(&f.path).unwrap().set_modified(t).unwrap();
        let r = handle(&get(&f.path, "GET", &[("Range", "bytes=0-")]), resolver);
        assert_eq!(h(&r, "etag"), Some("\"10-1798000000123\""));
        assert_eq!(h(&r, "last-modified"), Some("Wed, 23 Dec 2026 04:26:40 GMT"));
    }

    #[test]
    fn suffix_and_open_ranges() {
        let f = fixture("clip.mp4", 1000);
        let r = handle(&get(&f.path, "GET", &[("Range", "bytes=-100")]), resolver);
        assert_eq!(r.status(), 206);
        assert_eq!(r.body().as_slice(), &f.data[900..]);
        assert_eq!(h(&r, "content-range"), Some("bytes 900-999/1000"));
        assert_eq!(h(&r, "content-type"), Some("video/mp4"));

        let r = handle(&get(&f.path, "GET", &[("Range", "bytes=0-")]), resolver);
        assert_eq!(r.body().as_slice(), f.data.as_slice());
        assert_eq!(h(&r, "content-range"), Some("bytes 0-999/1000"));
    }

    #[test]
    fn unsatisfiable_is_416_with_size() {
        let f = fixture("a.mp3", 1000);
        for range in ["bytes=1000-", "bytes=5000-6000", "bytes=500-100"] {
            let r = handle(&get(&f.path, "GET", &[("Range", range)]), resolver);
            assert_eq!(r.status(), 416, "{range}");
            assert_eq!(h(&r, "content-range"), Some("bytes */1000"));
            assert!(r.body().is_empty());
        }
        let empty = fixture("empty.mp3", 0);
        let r = handle(&get(&empty.path, "GET", &[("Range", "bytes=0-")]), resolver);
        assert_eq!(r.status(), 416);
        assert_eq!(h(&r, "content-range"), Some("bytes */0"));
    }

    #[test]
    fn no_range_is_200_full_body_until_the_cap() {
        let f = fixture("small.ogg", 200);
        let r = handle_with(&get(&f.path, "GET", &[]), resolver, SMALL);
        assert_eq!(r.status(), 200);
        assert_eq!(r.body().as_slice(), f.data.as_slice());
        assert_eq!(h(&r, "content-length"), Some("200"));
        assert_eq!(h(&r, "content-range"), None);

        // Over the cap: never the whole file into RAM — first chunk as a range.
        let big = fixture("big.webm", 1000);
        let r = handle_with(&get(&big.path, "GET", &[]), resolver, SMALL);
        assert_eq!(r.status(), 206);
        assert_eq!(r.body().as_slice(), &big.data[..64]);
        assert_eq!(h(&r, "content-range"), Some("bytes 0-63/1000"));

        let empty = fixture("empty.wav", 0);
        let r = handle(&get(&empty.path, "GET", &[]), resolver);
        assert_eq!(r.status(), 200);
        assert_eq!(h(&r, "content-length"), Some("0"));
    }

    #[test]
    fn head_has_get_headers_and_no_body() {
        let f = fixture("h.m4a", 1000);
        let r = handle(&get(&f.path, "HEAD", &[]), resolver);
        assert_eq!(r.status(), 200);
        assert!(r.body().is_empty());
        assert_eq!(h(&r, "content-length"), Some("1000"));
        assert_eq!(h(&r, "content-type"), Some("audio/mp4"));

        let r = handle_with(&get(&f.path, "HEAD", &[("Range", "bytes=10-")]), resolver, SMALL);
        assert_eq!(r.status(), 206);
        assert!(r.body().is_empty());
        assert_eq!(h(&r, "content-range"), Some("bytes 10-73/1000"));
        assert_eq!(h(&r, "content-length"), Some("64"));
    }

    #[test]
    fn video_seeking_reassembles_the_file() {
        // What Chromium's loader does: open at 0, then jump around, each time
        // continuing from wherever the last (trimmed) 206 ended.
        let f = fixture("movie.mkv", 5000);
        let mut got = vec![None::<u8>; f.data.len()];
        for seek in [0u64, 3000, 1200, 4990, 64] {
            let mut pos = seek;
            for _ in 0..4 {
                let range = format!("bytes={pos}-");
                let r = handle_with(&get(&f.path, "GET", &[("Range", &range)]), resolver, SMALL);
                if r.status() == 416 {
                    break;
                }
                assert_eq!(r.status(), 206);
                let cr = h(&r, "content-range").unwrap().to_string();
                let (span, total) = cr.trim_start_matches("bytes ").split_once('/').unwrap();
                assert_eq!(total, "5000");
                let (a, b) = span.split_once('-').unwrap();
                let (a, b): (u64, u64) = (a.parse().unwrap(), b.parse().unwrap());
                assert_eq!(a, pos);
                assert_eq!(r.body().len() as u64, b - a + 1);
                for (i, byte) in r.body().iter().enumerate() {
                    got[a as usize + i] = Some(*byte);
                }
                pos = b + 1;
            }
        }
        for (i, b) in got.iter().enumerate() {
            if let Some(b) = b {
                assert_eq!(*b, f.data[i], "byte {i}");
            }
        }
        assert_eq!(got[4999], Some(f.data[4999]), "reached EOF");
    }

    #[test]
    fn awkward_file_names_resolve() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["#1 Hit.mp3", "100% Pure.mp3", "My%20Song.mp3", "日本語 (Live) [x].flac", "a+b&c=d.ogg"] {
            let p = dir.path().join(name);
            std::fs::write(&p, name.as_bytes()).unwrap();
            let r = handle(&get(&p, "GET", &[("Range", "bytes=0-")]), resolver);
            assert_eq!(r.status(), 206, "{name}");
            assert_eq!(r.body().as_slice(), name.as_bytes(), "{name}");
        }
    }

    #[test]
    fn missing_file_and_directory_are_404() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("nowhere").join("missing-zz9.flac");
        let r = handle(&get(&gone, "GET", &[]), resolver);
        assert_eq!(r.status(), 404);
        assert_eq!(r.body().as_slice(), b"File not found");

        let r = handle(&get(dir.path(), "GET", &[]), resolver);
        assert_eq!(r.status(), 404);

        let bad = Request::builder().uri("local-media://localhost/%FF%FE").body(Vec::new()).unwrap();
        assert_eq!(handle(&bad, resolver).status(), 500);
    }

    #[test]
    fn resolver_receives_the_derived_path() {
        let seen = std::cell::RefCell::new(String::new());
        let req = Request::builder()
            .uri("local-media://localhost/C%3A%2FMusic%2Fx%20y.flac")
            .body(Vec::new())
            .unwrap();
        let r = handle(&req, |raw| {
            *seen.borrow_mut() = raw.to_string();
            None
        });
        assert_eq!(r.status(), 404);
        let want = if cfg!(windows) { "C:\\Music\\x y.flac" } else { "/C:/Music/x y.flac" };
        assert_eq!(*seen.borrow(), want);
    }

    #[test]
    fn cors_preflight_and_origin_checks() {
        let f = fixture("c.mp3", 100);
        let pre = handle(
            &get(&f.path, "OPTIONS", &[
                ("Origin", "http://tauri.localhost"),
                ("Access-Control-Request-Method", "GET"),
                ("Access-Control-Request-Headers", "range"),
            ]),
            resolver,
        );
        assert_eq!(pre.status(), 204);
        assert_eq!(h(&pre, "access-control-allow-origin"), Some("http://tauri.localhost"));
        assert_eq!(h(&pre, "access-control-allow-headers"), Some("range"));
        assert!(h(&pre, "access-control-allow-methods").unwrap().contains("GET"));

        for origin in ["http://tauri.localhost", "https://tauri.localhost", "http://localhost:3042", "http://127.0.0.1:5173"] {
            let r = handle(&get(&f.path, "GET", &[("Origin", origin), ("Range", "bytes=-10")]), resolver);
            assert_eq!(h(&r, "access-control-allow-origin"), Some(origin));
            assert_eq!(h(&r, "vary"), Some("Origin"));
            assert!(h(&r, "access-control-expose-headers").unwrap().contains("Content-Range"));
        }
        for origin in ["https://www.youtube.com", "null", "http://localhost.evil.com", "http://localhost:", "http://localhost:80x"] {
            let r = handle(&get(&f.path, "GET", &[("Origin", origin)]), resolver);
            assert_eq!(h(&r, "access-control-allow-origin"), None, "{origin}");
        }

        let r = handle(&get(&f.path, "POST", &[]), resolver);
        assert_eq!(r.status(), 405);
    }
}
