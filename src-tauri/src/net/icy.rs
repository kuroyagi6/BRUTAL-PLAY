//! Port of electron/icyMetadata.cjs: read Shoutcast/Icecast "ICY" metadata from
//! a live radio stream so the player can show the current track title, the
//! station name and a favicon.
//!
//! Protocol: with `Icy-MetaData: 1` set, the server replies with an
//! `icy-metaint` header = N. The body is then N bytes of audio, followed by 1
//! length byte L, followed by L*16 bytes of metadata (a `StreamTitle='...';`
//! string, possibly zero-padded), repeating forever. We read exactly one
//! metadata block, extract the title, and drop the connection.
//!
//! The JS ran on Node's `http` module, and its quirks decide what the renderer
//! saw, so this is a small HTTP/1.1 client that reproduces them rather than a
//! reqwest call. Every behaviour below is pinned by testdata/icy_scenarios.json,
//! which parity.cjs replays against the original JS:
//! - Node's parser (llhttp) is strict: bare-LF lines, obs-fold, control
//!   characters in values, `Content-Length` + `Transfer-Encoding`, duplicate
//!   `Content-Length`, >= 16 KiB of header bytes, and versions other than
//!   0.9/1.0/1.1/2.0 are all parse errors, so null. That includes Shoutcast v1's
//!   `ICY 200 OK` status line, which Node has rejected since v12.
//! - Header values are latin1-decoded; duplicate `icy-*` headers are joined
//!   with ", "; for `location` the first one wins.
//! - Timeouts: 8 s idle on the socket (Node's `req.setTimeout`), and once the
//!   headers are in, an 8 s guard. Whichever fires first decides: the idle
//!   timer means null, the guard means the headers-only result.
//! - After the headers: a clean close means the headers-only result; a socket
//!   error, a framing error, or junk after a complete body means null.

use std::io;
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use percent_encoding::percent_decode_str;
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;
use url::{Host, Url};

use super::jsc::{js_parse_int10, js_trim, latin1, subarray_from};

pub const USER_AGENT: &str = "BrutalPlayer/1.0";
pub const CONNECT_TIMEOUT: Duration = Duration::from_millis(8000);
/// Hard ceiling so a pathological icy-metaint can't make us buffer forever.
const MAX_READ_BYTES: usize = 1_000_000;
/// Node's default --max-http-header-size, counted the way Node counts it.
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_REDIRECTS: u32 = 3;
const REDIRECT_STATUSES: [u16; 5] = [301, 302, 303, 307, 308];
const READ_CHUNK: usize = 64 * 1024;

/// What `station-metadata` resolves to. `title` is the current-track string
/// (null when the stream sends no in-band metadata); `name`/`homepage` come
/// from the icy-* headers; `favicon` is a best-effort /favicon.ico on the
/// station's homepage (or the stream host) for the desktop tile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StationMeta {
    pub title: Option<String>,
    pub name: Option<String>,
    pub homepage: Option<String>,
    pub favicon: Option<String>,
}

/// The JS used one 8 s constant for all three; tests shrink them.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// DNS + TCP connect. Node armed no timer until the socket connected (the
    /// OS gave up after ~21 s on Windows); the port caps it at the JS's 8 s.
    pub connect: Duration,
    /// Socket inactivity, from connect on (TLS handshake included).
    pub idle: Duration,
    /// Total time allowed for the metadata block once the headers arrived.
    pub guard: Duration,
}

impl Timeouts {
    pub const ELECTRON: Timeouts = Timeouts {
        connect: CONNECT_TIMEOUT,
        idle: CONNECT_TIMEOUT,
        guard: CONNECT_TIMEOUT,
    };
}

/// Why a stream couldn't be opened. Only ever turns into `null` for the
/// renderer; the messages mirror the JS ones for debugging.
#[derive(Debug, PartialEq, Eq)]
pub enum IcyError {
    InvalidUrl,
    UnsupportedProtocol,
    BadRedirect,
    Http(u16),
    Timeout,
    Socket,
    Parse(&'static str),
}

impl std::fmt::Display for IcyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IcyError::InvalidUrl => f.write_str("Invalid URL"),
            IcyError::UnsupportedProtocol => f.write_str("Unsupported protocol"),
            IcyError::BadRedirect => f.write_str("Bad redirect"),
            IcyError::Http(status) => write!(f, "HTTP {status}"),
            IcyError::Timeout => f.write_str("Timeout"),
            IcyError::Socket => f.write_str("socket hang up"),
            IcyError::Parse(why) => write!(f, "Parse Error: {why}"),
        }
    }
}

/// `fetchIcyNowPlaying(url)`: the station's metadata, or `None` if the stream
/// can't be reached.
pub async fn fetch_icy_now_playing(raw: &str) -> Option<StationMeta> {
    fetch_with(raw, Timeouts::ELECTRON).await
}

pub async fn fetch_with(raw: &str, t: Timeouts) -> Option<StationMeta> {
    let (mut stream, final_url) = match open_stream(raw, t).await {
        Ok(opened) => opened,
        Err(e) => {
            log::debug!("[net] station metadata unavailable: {e}");
            return None;
        }
    };

    let name = stream.head.joined("icy-name").filter(|s| !s.is_empty());
    let homepage = stream.head.joined("icy-url").filter(|s| !s.is_empty());
    let favicon = favicon_for(homepage.as_deref(), &final_url);
    let base = StationMeta {
        title: None,
        name,
        homepage,
        favicon,
    };

    let metaint = stream
        .head
        .joined("icy-metaint")
        .as_deref()
        .and_then(js_parse_int10);
    let metaint = match metaint {
        // No in-band metadata channel; headers are all we get.
        None | Some(0) => return Some(base),
        Some(m) => m,
    };
    match stream.read_title(metaint, t).await {
        Body::Title(title) => Some(StationMeta { title, ..base }),
        Body::HeadersOnly => Some(base),
        Body::Failed => None,
    }
}

/// `new URL('/favicon.ico', base)` where base is the icy-url when it looks
/// like http(s), else the (post-redirect) stream origin.
fn favicon_for(homepage: Option<&str>, final_url: &Url) -> Option<String> {
    let is_http = |h: &str| {
        let lower = h.get(..6).unwrap_or(h).to_ascii_lowercase();
        lower.starts_with("http:") || lower.starts_with("https:")
    };
    let base = match homepage {
        Some(h) if is_http(h) => h.to_string(),
        _ => final_url.origin().ascii_serialization(),
    };
    Url::parse(&base)
        .ok()?
        .join("/favicon.ico")
        .ok()
        .map(String::from)
}

/// `/StreamTitle='([^']*)'/.exec(block)`, then `m[1].trim() || null`.
fn stream_title(block: &str) -> Option<String> {
    const KEY: &str = "StreamTitle='";
    let rest = &block[block.find(KEY)? + KEY.len()..];
    let title = js_trim(&rest[..rest.find('\'')?]);
    (!title.is_empty()).then(|| title.to_string())
}

// ── opening the stream ───────────────────────────────────────────────────────

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

enum ReadResult {
    Data(usize),
    Eof,
    Failed,
    TimedOut,
}

struct Conn {
    io: Box<dyn Io>,
    /// Last socket activity, for the idle timeout.
    last_activity: Instant,
}

impl Conn {
    async fn read(&mut self, buf: &mut [u8], deadline: Instant) -> ReadResult {
        match tokio::time::timeout_at(deadline.into(), self.io.read(buf)).await {
            Err(_) => ReadResult::TimedOut,
            Ok(Ok(0)) => ReadResult::Eof,
            Ok(Ok(n)) => {
                self.last_activity = Instant::now();
                ReadResult::Data(n)
            }
            // A TLS peer that closes without close_notify: Node treats that as
            // a plain end of stream.
            Ok(Err(e)) if e.kind() == io::ErrorKind::UnexpectedEof => ReadResult::Eof,
            Ok(Err(_)) => ReadResult::Failed,
        }
    }
}

struct Opened {
    conn: Conn,
    head: Head,
    /// Body bytes that arrived with the headers.
    leftover: Vec<u8>,
}

/// GET with a couple of manual redirect hops (stream URLs commonly 302 to a
/// node). Returns the 200 response and the URL that served it.
async fn open_stream(raw: &str, t: Timeouts) -> Result<(Opened, Url), IcyError> {
    let mut current = raw.to_string();
    let mut redirects_left = MAX_REDIRECTS;
    loop {
        let url = Url::parse(&current).map_err(|_| IcyError::InvalidUrl)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(IcyError::UnsupportedProtocol);
        }
        let opened = request(&url, t).await?;
        let status = opened.head.status;
        if REDIRECT_STATUSES.contains(&status) && redirects_left > 0 {
            if let Some(location) = opened.head.first("location").filter(|l| !l.is_empty()) {
                let next = url.join(location).map_err(|_| IcyError::BadRedirect)?;
                current = next.into();
                redirects_left -= 1;
                continue;
            }
        }
        if status != 200 {
            return Err(IcyError::Http(status));
        }
        return Ok((opened, url));
    }
}

async fn request(url: &Url, t: Timeouts) -> Result<Opened, IcyError> {
    let io = connect(url, t).await?;
    let mut conn = Conn {
        io,
        last_activity: Instant::now(),
    };
    let deadline = conn.last_activity + t.idle;
    let req = request_bytes(url);
    let sent = tokio::time::timeout_at(deadline.into(), async {
        conn.io.write_all(&req).await?;
        conn.io.flush().await
    })
    .await;
    match sent {
        Err(_) => return Err(IcyError::Timeout),
        Ok(Err(_)) => return Err(IcyError::Socket),
        Ok(Ok(())) => conn.last_activity = Instant::now(),
    }

    let mut parser = HeadParser::new(Vec::new());
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        if let Some((head, leftover)) = parser.parse()? {
            // 1xx (except 101) are informational; the real response follows.
            if (100..200).contains(&head.status) && head.status != 101 {
                parser = HeadParser::new(leftover);
                continue;
            }
            return Ok(Opened {
                conn,
                head,
                leftover,
            });
        }
        let deadline = conn.last_activity + t.idle;
        match conn.read(&mut buf, deadline).await {
            ReadResult::Data(n) => parser.push(&buf[..n]),
            ReadResult::Eof | ReadResult::Failed => return Err(IcyError::Socket),
            ReadResult::TimedOut => return Err(IcyError::Timeout),
        }
    }
}

async fn connect(url: &Url, t: Timeouts) -> Result<Box<dyn Io>, IcyError> {
    let port = url.port_or_known_default().ok_or(IcyError::InvalidUrl)?;
    let (addr, server_name) = match url.host() {
        Some(Host::Domain(d)) => (
            d.to_string(),
            ServerName::try_from(d.to_string()).map_err(|_| IcyError::InvalidUrl),
        ),
        Some(Host::Ipv4(ip)) => (ip.to_string(), Ok(ServerName::from(IpAddr::V4(ip)))),
        Some(Host::Ipv6(ip)) => (ip.to_string(), Ok(ServerName::from(IpAddr::V6(ip)))),
        None => return Err(IcyError::InvalidUrl),
    };
    let tcp = tokio::time::timeout(t.connect, TcpStream::connect((addr.as_str(), port)))
        .await
        .map_err(|_| IcyError::Timeout)?
        .map_err(|_| IcyError::Socket)?;
    let _ = tcp.set_nodelay(true);
    if url.scheme() != "https" {
        return Ok(Box::new(tcp));
    }
    let connector = tls_connector().ok_or(IcyError::Socket)?;
    let tls = tokio::time::timeout(t.idle, connector.connect(server_name?, tcp))
        .await
        .map_err(|_| IcyError::Timeout)?
        .map_err(|_| IcyError::Socket)?;
    Ok(Box::new(tls))
}

/// Node's https verifies against its bundled Mozilla root store; webpki-roots
/// is the same list. No ALPN, so servers answer HTTP/1.1 as they did to Node.
fn tls_connector() -> Option<TlsConnector> {
    static CONFIG: OnceLock<Option<Arc<ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            // The ring provider reqwest also uses (deprecated upstream only for
            // lacking post-quantum key exchange; aws-lc-rs would add a native
            // build for no parity gain).
            #[allow(deprecated)]
            let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Some(Arc::new(config))
        })
        .clone()
        .map(TlsConnector::from)
}

/// The request exactly as Node's `http.request(url, { headers })` wrote it,
/// header order included. Credentials in the URL become Basic auth, as Node's
/// `urlToHttpOptions` did.
fn request_bytes(url: &Url) -> Vec<u8> {
    let mut path = url.path().to_string();
    // `url.search` is "" for a bare "?".
    if let Some(query) = url.query().filter(|q| !q.is_empty()) {
        path.push('?');
        path.push_str(query);
    }
    let host = url.host_str().unwrap_or("");
    let host = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nIcy-MetaData: 1\r\nUser-Agent: {USER_AGENT}\r\nAccept: */*\r\n\
         Connection: close\r\nHost: {host}\r\n"
    );
    let password = url.password().unwrap_or("");
    if !url.username().is_empty() || !password.is_empty() {
        let user = percent_decode_str(url.username()).decode_utf8_lossy();
        let password = percent_decode_str(password).decode_utf8_lossy();
        let auth = base64(format!("{user}:{password}").as_bytes());
        req.push_str(&format!("Authorization: Basic {auth}\r\n"));
    }
    req.push_str("\r\n");
    req.into_bytes()
}

fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        let sextet = |shift: u32| char::from(TABLE[((n >> shift) & 63) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}

// ── response head (llhttp-strict) ────────────────────────────────────────────

struct Head {
    status: u16,
    /// Lowercased names, latin1 values, in arrival order.
    headers: Vec<(String, String)>,
    content_length: Option<u64>,
    chunked: bool,
}

impl Head {
    fn values(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// `res.headers[name]` for headers Node joins: all values, ", "-separated.
    fn joined(&self, name: &str) -> Option<String> {
        let values = self.values(name);
        (!values.is_empty()).then(|| values.join(", "))
    }

    /// `res.headers[name]` for headers Node de-duplicates (location).
    fn first(&self, name: &str) -> Option<&str> {
        self.values(name).first().copied()
    }

    fn new(status: u16, headers: Vec<(String, String)>) -> Result<Head, IcyError> {
        let mut head = Head {
            status,
            headers,
            content_length: None,
            chunked: false,
        };
        let lengths = head.values("content-length");
        let content_length = match lengths.as_slice() {
            [] => None,
            [v] if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => Some(
                v.parse::<u64>()
                    .map_err(|_| IcyError::Parse("Content-Length overflow"))?,
            ),
            [_] => return Err(IcyError::Parse("Invalid character in Content-Length")),
            _ => return Err(IcyError::Parse("Duplicate Content-Length")),
        };
        // Only the final coding of the last Transfer-Encoding header counts.
        let codings = head.values("transfer-encoding");
        if !codings.is_empty() && content_length.is_some() {
            return Err(IcyError::Parse(
                "Content-Length can't be present with Transfer-Encoding",
            ));
        }
        head.chunked = codings.last().is_some_and(|v| {
            let last = v.rsplit(',').next().unwrap_or("");
            last.trim_matches([' ', '\t'])
                .eq_ignore_ascii_case("chunked")
        });
        head.content_length = content_length;
        Ok(head)
    }
}

struct HeadParser {
    buf: Vec<u8>,
    /// Start of the first unparsed line.
    pos: usize,
    status: Option<u16>,
    headers: Vec<(String, String)>,
    /// Reason + header name + value bytes, as Node's parser counts them.
    counted: usize,
}

impl HeadParser {
    fn new(initial: Vec<u8>) -> Self {
        HeadParser {
            buf: initial,
            pos: 0,
            status: None,
            headers: Vec::new(),
            counted: 0,
        }
    }

    fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// The finished head plus the bytes after it, `None` if more bytes are
    /// needed, or the parse error llhttp would raise.
    fn parse(&mut self) -> Result<Option<(Head, Vec<u8>)>, IcyError> {
        loop {
            let rest = &self.buf[self.pos..];
            let Some(nl) = rest.iter().position(|&b| b == b'\n') else {
                // Fail as early as llhttp would, without buffering a stream.
                if rest
                    .iter()
                    .position(|&b| b == b'\r')
                    .is_some_and(|cr| cr + 1 < rest.len())
                {
                    return Err(IcyError::Parse("Missing expected LF after CR"));
                }
                if rest.len() > 4 * MAX_HEADER_BYTES {
                    return Err(IcyError::Parse("Header overflow"));
                }
                return Ok(None);
            };
            if nl == 0 || rest[nl - 1] != b'\r' {
                return Err(IcyError::Parse("Missing expected CR before LF"));
            }
            let line = &rest[..nl - 1];
            if line.contains(&b'\r') {
                return Err(IcyError::Parse("Missing expected LF after CR"));
            }
            let line = line.to_vec();
            self.pos += nl + 1;

            if self.status.is_none() {
                let (status, reason_len) = parse_status_line(&line)?;
                self.status = Some(status);
                self.counted += reason_len;
            } else if line.is_empty() {
                let leftover = self.buf[self.pos..].to_vec();
                let headers = std::mem::take(&mut self.headers);
                let head = Head::new(self.status.unwrap_or(0), headers)?;
                return Ok(Some((head, leftover)));
            } else {
                let (name, value, counted) = parse_header_line(&line)?;
                self.headers.push((name, value));
                self.counted += counted;
            }
            if self.counted >= MAX_HEADER_BYTES {
                return Err(IcyError::Parse("Header overflow"));
            }
        }
    }
}

/// `HTTP/<d>.<d> <3 digits>[ <reason>]`. Returns the status and the reason's
/// length.
fn parse_status_line(line: &[u8]) -> Result<(u16, usize), IcyError> {
    let rest = line
        .strip_prefix(b"HTTP/")
        .ok_or(IcyError::Parse("Expected HTTP/"))?;
    let [major, b'.', minor, b' ', a, b, c, tail @ ..] = rest else {
        return Err(IcyError::Parse("Invalid status line"));
    };
    if !matches!(
        (major, minor),
        (b'0', b'9') | (b'1', b'0') | (b'1', b'1') | (b'2', b'0')
    ) {
        return Err(IcyError::Parse("Invalid HTTP version"));
    }
    if !(b'1'..=b'9').contains(a)
        || !a.is_ascii_digit()
        || !b.is_ascii_digit()
        || !c.is_ascii_digit()
    {
        return Err(IcyError::Parse("Invalid status code"));
    }
    let reason_len = match tail {
        [] => 0,
        [b' ', reason @ ..] => reason.len(),
        _ => return Err(IcyError::Parse("Invalid status code")),
    };
    let status = u16::from(a - b'0') * 100 + u16::from(b - b'0') * 10 + u16::from(c - b'0');
    Ok((status, reason_len))
}

fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// `name: value` with a token name, no space before the colon, optional
/// whitespace around the value, and no control characters in it.
fn parse_header_line(line: &[u8]) -> Result<(String, String, usize), IcyError> {
    let colon = line
        .iter()
        .position(|&b| b == b':')
        .ok_or(IcyError::Parse("Invalid header token"))?;
    let name = &line[..colon];
    if name.is_empty() || !name.iter().all(|&b| is_tchar(b)) {
        return Err(IcyError::Parse("Invalid header token"));
    }
    let is_ows = |b: &u8| matches!(b, b' ' | b'\t');
    let value = &line[colon + 1..];
    let start = value.iter().position(|b| !is_ows(b)).unwrap_or(value.len());
    let end = value
        .iter()
        .rposition(|b| !is_ows(b))
        .map_or(start, |i| i + 1);
    let value = &value[start..end];
    if value.iter().any(|&b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(IcyError::Parse("Invalid header value char"));
    }
    let counted = name.len() + value.len();
    Ok((
        String::from_utf8_lossy(name).to_ascii_lowercase(),
        latin1(value),
        counted,
    ))
}

// ── body ─────────────────────────────────────────────────────────────────────

enum Body {
    Title(Option<String>),
    HeadersOnly,
    Failed,
}

impl Opened {
    async fn read_title(&mut self, metaint: i64, t: Timeouts) -> Body {
        // The guard starts when the headers are in; the idle timer keeps
        // counting from the last read (the one that carried the headers).
        let guard = Instant::now() + t.guard;
        let mut framing = Framing::new(&self.head);
        let mut meta = MetaReader::new(metaint);
        let mut decoded = Vec::new();

        let leftover = std::mem::take(&mut self.leftover);
        if let Some(done) = step(&mut framing, &mut meta, &leftover, &mut decoded) {
            return done;
        }
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            let idle = self.conn.last_activity + t.idle;
            match self.conn.read(&mut buf, guard.min(idle)).await {
                ReadResult::Data(n) => {
                    if let Some(done) = step(&mut framing, &mut meta, &buf[..n], &mut decoded) {
                        return done;
                    }
                }
                // 'end', or 'aborted' -> res 'error': both resolve the headers.
                ReadResult::Eof => return Body::HeadersOnly,
                // A socket error reaches req 'error' first: null.
                ReadResult::Failed => return Body::Failed,
                ReadResult::TimedOut if idle <= guard => return Body::Failed,
                ReadResult::TimedOut => return Body::HeadersOnly,
            }
        }
    }
}

/// Feed one socket read through the framing and the metadata state machine.
/// Data is delivered before a framing error or trailing junk is noticed, as
/// llhttp emits body spans before failing.
fn step(
    framing: &mut Framing,
    meta: &mut MetaReader,
    input: &[u8],
    out: &mut Vec<u8>,
) -> Option<Body> {
    out.clear();
    let progress = framing.push(input, out);
    if !out.is_empty() {
        match meta.feed(out) {
            Feed::Title(title) => return Some(Body::Title(title)),
            Feed::Overflow => return Some(Body::HeadersOnly),
            Feed::NeedMore => {}
        }
    }
    match progress {
        Progress::More => None,
        Progress::End { trailing: false } => Some(Body::HeadersOnly),
        Progress::End { trailing: true } | Progress::Invalid => Some(Body::Failed),
    }
}

enum Progress {
    More,
    /// The body is complete; `trailing` = bytes after it in the same read,
    /// which Node parses as a new (invalid) response.
    End {
        trailing: bool,
    },
    Invalid,
}

enum Framing {
    Close,
    Length(u64),
    Chunked(Chunked),
}

impl Framing {
    fn new(head: &Head) -> Framing {
        if head.chunked {
            Framing::Chunked(Chunked::default())
        } else if let Some(n) = head.content_length {
            Framing::Length(n)
        } else {
            Framing::Close
        }
    }

    fn push(&mut self, input: &[u8], out: &mut Vec<u8>) -> Progress {
        match self {
            Framing::Close => {
                out.extend_from_slice(input);
                Progress::More
            }
            Framing::Length(remaining) => {
                let n = usize::try_from(*remaining).map_or(input.len(), |r| r.min(input.len()));
                out.extend_from_slice(&input[..n]);
                *remaining -= n as u64;
                if *remaining == 0 {
                    Progress::End {
                        trailing: input.len() > n,
                    }
                } else {
                    Progress::More
                }
            }
            Framing::Chunked(chunked) => match chunked.push(input, out) {
                Ok(None) => Progress::More,
                Ok(Some(used)) => Progress::End {
                    trailing: used < input.len(),
                },
                Err(()) => Progress::Invalid,
            },
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum ChunkState {
    #[default]
    Size,
    Ext,
    SizeLf,
    Data,
    DataCr,
    DataLf,
    TrailerStart,
    TrailerLine,
    TrailerLf,
    EndLf,
}

/// Streaming chunked-transfer decoder, as strict as llhttp.
#[derive(Default)]
struct Chunked {
    state: ChunkState,
    size: u64,
    digits: u32,
}

impl Chunked {
    /// Appends decoded bytes to `out`. `Ok(Some(n))` once the terminating
    /// chunk and trailers ended after `n` input bytes.
    fn push(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<Option<usize>, ()> {
        use ChunkState::*;
        let mut i = 0;
        while i < input.len() {
            if self.state == Data {
                let n =
                    usize::try_from(self.size).map_or(input.len() - i, |s| s.min(input.len() - i));
                out.extend_from_slice(&input[i..i + n]);
                i += n;
                self.size -= n as u64;
                if self.size == 0 {
                    self.state = DataCr;
                }
                continue;
            }
            let b = input[i];
            i += 1;
            self.state = match (self.state, b) {
                (Size, b) if b.is_ascii_hexdigit() => {
                    let digit = u64::from(char::from(b).to_digit(16).unwrap_or(0));
                    self.size = self
                        .size
                        .checked_mul(16)
                        .and_then(|s| s.checked_add(digit))
                        .ok_or(())?;
                    self.digits += 1;
                    Size
                }
                (Size, b';') if self.digits > 0 => Ext,
                (Size, b'\r') if self.digits > 0 => SizeLf,
                (Ext, b'\r') => SizeLf,
                (Ext, b'\n') => return Err(()),
                (Ext, _) => Ext,
                (SizeLf, b'\n') => {
                    self.digits = 0;
                    if self.size == 0 {
                        TrailerStart
                    } else {
                        Data
                    }
                }
                (DataCr, b'\r') => DataLf,
                (DataLf, b'\n') => Size,
                (TrailerStart, b'\r') => EndLf,
                (TrailerStart | TrailerLine, b'\n') => return Err(()),
                (TrailerLine, b'\r') => TrailerLf,
                (TrailerStart | TrailerLine, _) => TrailerLine,
                (TrailerLf, b'\n') => TrailerStart,
                (EndLf, b'\n') => return Ok(Some(i)),
                _ => return Err(()),
            };
        }
        Ok(None)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Audio,
    Len,
    Meta,
}

enum Feed {
    NeedMore,
    Title(Option<String>),
    Overflow,
}

/// The JS `res.on('data')` state machine, line for line: audio -> len -> meta,
/// skipping empty metadata blocks, with the 1 MB ceiling checked before each
/// chunk is parsed.
struct MetaReader {
    metaint: i64,
    phase: Phase,
    needed: i64,
    meta_len: usize,
    buffer: Vec<u8>,
    read: usize,
}

impl MetaReader {
    fn new(metaint: i64) -> Self {
        MetaReader {
            metaint,
            phase: Phase::Audio,
            needed: metaint,
            meta_len: 0,
            buffer: Vec::new(),
            read: 0,
        }
    }

    fn feed(&mut self, chunk: &[u8]) -> Feed {
        self.read += chunk.len();
        self.buffer.extend_from_slice(chunk);
        if self.read > MAX_READ_BYTES {
            return Feed::Overflow;
        }
        loop {
            if self.phase == Phase::Audio {
                // Lengths stay under ~1 MB, far inside i64.
                if (self.buffer.len() as i64) < self.needed {
                    return Feed::NeedMore;
                }
                let start = subarray_from(self.buffer.len(), self.needed);
                self.buffer.drain(..start);
                self.phase = Phase::Len;
            }
            if self.phase == Phase::Len {
                let Some(&len) = self.buffer.first() else {
                    return Feed::NeedMore;
                };
                self.meta_len = usize::from(len) * 16;
                self.buffer.drain(..1);
                if self.meta_len == 0 {
                    // Empty metadata this cycle: skip another audio block.
                    self.phase = Phase::Audio;
                    self.needed = self.metaint;
                    continue;
                }
                self.phase = Phase::Meta;
            }
            if self.buffer.len() < self.meta_len {
                return Feed::NeedMore;
            }
            let block = String::from_utf8_lossy(&self.buffer[..self.meta_len]);
            return Feed::Title(stream_title(&block));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fixture::{step_from_json, subst, subst_value, Fixture, Routes, Step};
    use serde_json::Value;

    fn quick(t_ms: u64) -> Timeouts {
        let t = Duration::from_millis(t_ms);
        Timeouts {
            connect: t,
            idle: t,
            guard: t,
        }
    }

    async fn run_scenario(sc: &Value, t: Timeouts) -> Option<String> {
        let name = sc["name"].as_str().unwrap_or("?");
        let routes = sc["routes"].as_object().cloned().unwrap_or_default();
        let fx = Fixture::start(|ctx| {
            routes
                .iter()
                .map(|(path, steps)| {
                    let steps = steps.as_array().map(Vec::as_slice).unwrap_or_default();
                    (
                        path.clone(),
                        steps
                            .iter()
                            .map(|s| step_from_json(s, ctx, t.guard))
                            .collect(),
                    )
                })
                .collect()
        })
        .await;
        let raw = sc.get("url").and_then(Value::as_str).unwrap_or("/stream");
        let url = if raw.starts_with('/') {
            format!("{}{raw}", fx.ctx.origin)
        } else {
            subst(raw, &fx.ctx)
        };

        let got = serde_json::to_value(fetch_with(&url, t).await).unwrap();
        let want = subst_value(&sc["expect"], &fx.ctx);
        let mut problems = Vec::new();
        if got != want {
            problems.push(format!("got {got}, want {want}"));
        }
        if let Some(req) = sc.get("expectRequest").and_then(Value::as_str) {
            let want = subst(req, &fx.ctx);
            let got = fx.requests().first().map(|r| r.head.clone());
            if got.as_deref() != Some(want.as_str()) {
                problems.push(format!("request {got:?}, want {want:?}"));
            }
        }
        (!problems.is_empty()).then(|| format!("{name}: {}", problems.join("; ")))
    }

    /// Every scenario parity.cjs checks against the original icyMetadata.cjs,
    /// with 1 s standing in for its 8 s timeouts.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn scenario_table_matches_js() {
        let scenarios: Vec<Value> =
            serde_json::from_str(include_str!("testdata/icy_scenarios.json")).unwrap();
        assert!(scenarios.len() > 100);
        let t = quick(1000);
        let results =
            futures_util::future::join_all(scenarios.iter().map(|sc| run_scenario(sc, t))).await;
        let failures: Vec<String> = results.into_iter().flatten().collect();
        assert!(
            failures.is_empty(),
            "{} mismatch(es):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[tokio::test]
    async fn favicon_follows_the_redirect_target() {
        let target = Fixture::start(|_| {
            Routes::from([(
                "/live".to_string(),
                vec![Step::Bytes(
                    b"HTTP/1.0 200 OK\r\nicy-name: Node B\r\n\r\n".to_vec(),
                )],
            )])
        })
        .await;
        let location = format!("{}/live", target.ctx.origin);
        let entry = Fixture::start(move |_| {
            Routes::from([(
                "/stream".to_string(),
                vec![Step::Bytes(
                    format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\n\r\n").into_bytes(),
                )],
            )])
        })
        .await;
        let got = fetch_with(&format!("{}/stream", entry.ctx.origin), quick(2000)).await;
        assert_eq!(
            got,
            Some(StationMeta {
                title: None,
                name: Some("Node B".into()),
                homepage: None,
                favicon: Some(format!("{}/favicon.ico", target.ctx.origin)),
            })
        );
    }

    #[tokio::test]
    async fn https_to_a_plain_server_fails_the_handshake_quietly() {
        let fx = Fixture::start(|_| {
            Routes::from([(
                "/".to_string(),
                vec![Step::Bytes(b"HTTP/1.0 200 OK\r\n\r\n".to_vec())],
            )])
        })
        .await;
        assert!(tls_connector().is_some());
        let url = format!("https://127.0.0.1:{}/stream", fx.ctx.port);
        assert_eq!(fetch_with(&url, quick(2000)).await, None);
    }

    #[test]
    fn favicon_rules() {
        let stream = Url::parse("http://stream.example:8000/live?x=1").unwrap();
        let f = |h: Option<&str>| favicon_for(h, &stream);
        assert_eq!(
            f(None).as_deref(),
            Some("http://stream.example:8000/favicon.ico")
        );
        assert_eq!(
            f(Some("https://radio.example/a/b")).as_deref(),
            Some("https://radio.example/favicon.ico")
        );
        assert_eq!(
            f(Some("HtTp://Radio.Example")).as_deref(),
            Some("http://radio.example/favicon.ico")
        );
        assert_eq!(
            f(Some("www.radio.example")).as_deref(),
            Some("http://stream.example:8000/favicon.ico")
        );
        assert_eq!(
            f(Some("ftp://radio.example")).as_deref(),
            Some("http://stream.example:8000/favicon.ico")
        );
        assert_eq!(f(Some("http://")), None);
        assert_eq!(
            f(Some("https:radio.example")).as_deref(),
            Some("https://radio.example/favicon.ico")
        );
        let v6 = Url::parse("http://[::1]:9000/").unwrap();
        assert_eq!(
            favicon_for(None, &v6).as_deref(),
            Some("http://[::1]:9000/favicon.ico")
        );
    }

    #[test]
    fn stream_title_is_the_js_regex() {
        assert_eq!(
            stream_title("StreamTitle='A - B';StreamUrl='';").as_deref(),
            Some("A - B")
        );
        assert_eq!(stream_title("StreamTitle='';"), None);
        assert_eq!(stream_title("StreamTitle='  ';"), None);
        assert_eq!(stream_title("StreamTitle='open"), None);
        assert_eq!(stream_title("streamtitle='x';"), None);
        assert_eq!(
            stream_title("StreamTitle='\u{a0}x\u{feff}'").as_deref(),
            Some("x")
        );
        assert_eq!(
            stream_title("StreamTitle='multi\nline'\0\0").as_deref(),
            Some("multi\nline")
        );
    }

    #[test]
    fn meta_reader_ignores_chunk_boundaries() {
        let mut body = vec![b'A'; 16];
        body.push(0);
        body.extend_from_slice(&[b'A'; 16]);
        body.push(2);
        let mut block = b"StreamTitle='Split';".to_vec();
        block.resize(32, 0);
        body.extend_from_slice(&block);
        for size in [1, 2, 3, 7, 16, 17, 100] {
            let mut reader = MetaReader::new(16);
            let title = body.chunks(size).find_map(|c| match reader.feed(c) {
                Feed::Title(t) => Some(t),
                Feed::Overflow => panic!("overflow"),
                Feed::NeedMore => None,
            });
            assert_eq!(title, Some(Some("Split".to_string())), "chunk size {size}");
        }
    }

    #[test]
    fn chunked_decoder_edges() {
        let decode = |input: &[u8]| {
            let mut c = Chunked::default();
            let mut out = Vec::new();
            let r = c.push(input, &mut out);
            (r, out)
        };
        assert_eq!(
            decode(b"3\r\nabc\r\n0\r\n\r\n"),
            (Ok(Some(13)), b"abc".to_vec())
        );
        assert_eq!(
            decode(b"3;x=y\r\nabc\r\n0\r\nT: 1\r\n\r\nrest"),
            (Ok(Some(23)), b"abc".to_vec())
        );
        assert_eq!(decode(b"3\r\nab"), (Ok(None), b"ab".to_vec()));
        assert_eq!(decode(b"\r\n").0, Err(()));
        assert_eq!(decode(b"3\nabc").0, Err(()));
        assert_eq!(decode(b"2\r\nabc").0, Err(()));
        assert_eq!(decode(b"fffffffffffffffff\r\n").0, Err(()));
    }

    #[test]
    fn request_bytes_match_node() {
        let req = |u: &str| String::from_utf8(request_bytes(&Url::parse(u).unwrap())).unwrap();
        assert_eq!(
            req("http://radio.example/live"),
            "GET /live HTTP/1.1\r\nIcy-MetaData: 1\r\nUser-Agent: BrutalPlayer/1.0\r\nAccept: */*\r\n\
             Connection: close\r\nHost: radio.example\r\n\r\n"
        );
        assert!(req("http://radio.example:80/").contains("\r\nHost: radio.example\r\n"));
        assert!(req("https://radio.example:443/").contains("\r\nHost: radio.example\r\n"));
        assert!(req("https://radio.example:8443/").contains("\r\nHost: radio.example:8443\r\n"));
        assert!(req("http://[::1]:8000/x").contains("\r\nHost: [::1]:8000\r\n"));
        assert!(
            req("http://radio.example/a b?q=é#f").starts_with("GET /a%20b?q=%C3%A9 HTTP/1.1\r\n")
        );
        assert!(req("http://u@radio.example/").contains("\r\nAuthorization: Basic dTo=\r\n"));
    }

    #[test]
    fn base64_matches_buffer_tostring() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64("us er:p@ss".as_bytes()), "dXMgZXI6cEBzcw==");
        assert_eq!(base64("é:ü".as_bytes()), "w6k6w7w=");
    }

    #[tokio::test]
    async fn bad_input_is_null_not_a_panic() {
        for url in [
            "",
            "not a url",
            "ftp://x/",
            "file:///C:/x.mp3",
            "http://",
            "http://[::1",
            "data:,x",
        ] {
            assert_eq!(fetch_with(url, quick(500)).await, None, "{url}");
        }
    }
}
