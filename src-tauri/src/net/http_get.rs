//! Port of electron/httpGet.cjs: an allowlisted, throttled JSON fetcher for the
//! online lookup features (artist profiles, artist photos, synced lyrics,
//! RADAR, Genius annotations, YouTube names + search).
//!
//! It lives in the backend because these APIs reject or discourage requests
//! without a descriptive User-Agent (a header the webview can't set), and
//! because MusicBrainz enforces a hard ~1 request/second limit. The renderer can
//! only ever reach the hosts below.
//!
//! Keep `HOSTS` in sync with `ALLOWED_HOSTS` in src/services/artistProfile.ts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, USER_AGENT as UA};
use serde_json::Value;
use url::Url;

use super::jsc::js_trim;

/// Per-host settings. `gap_ms` is the minimum spacing between requests TO THAT
/// HOST, and each host gets its OWN queue, so a library-wide MusicBrainz walk
/// never sits in front of a lyrics lookup. `bearer` marks the one host that
/// takes (and requires) the user's own token; a token offered for any other
/// host is ignored, so it can't leak to MusicBrainz et al.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostConfig {
    pub gap_ms: u64,
    pub bearer: bool,
}

const fn host(gap_ms: u64) -> HostConfig {
    HostConfig {
        gap_ms,
        bearer: false,
    }
}

/// The allowlist, with the reasoning from httpGet.cjs.
pub const HOSTS: [(&str, HostConfig); 9] = [
    // MusicBrainz asks for <=1 req/sec, and enforces it with 503s.
    ("musicbrainz.org", host(1100)),
    // Wikimedia is happy with far more than we send; stay polite anyway.
    ("en.wikipedia.org", host(100)),
    ("www.wikidata.org", host(100)),
    // Deezer's documented ceiling is 50 requests / 5s -> 100ms. Keep a margin.
    ("api.deezer.com", host(120)),
    // LRCLIB publishes no hard limit; this is politeness for a free service.
    ("lrclib.net", host(200)),
    // Apple documents ~20 calls/minute for the Search API and answers 403 past
    // it. 3.1s keeps us just under. RADAR's track source.
    ("itunes.apple.com", host(3100)),
    // YouTube oEmbed: names for pasted links, no key. Politeness spacing only.
    ("www.youtube.com", host(150)),
    // YouTube Data API v3 (search, playlist contents) with the user's own key,
    // passed in the query string as Google requires. Quota is Google's, per key.
    ("www.googleapis.com", host(100)),
    // Genius, for lyric ANNOTATIONS only (the MEANING corner). The only host
    // needing credentials: the user's own Client Access Token, per call.
    (
        "api.genius.com",
        HostConfig {
            gap_ms: 250,
            bearer: true,
        },
    ),
];

/// A polite, identifying User-Agent is required by the MusicBrainz API terms
/// and requested by LRCLIB.
pub const USER_AGENT: &str = "BrutalPlayer/1.0 (https://github.com/brutal-player)";

pub const DEFAULT_GAP_MS: u64 = 1100;
pub const TIMEOUT: Duration = Duration::from_millis(8000);

pub const INVALID_URL: &str = "Invalid URL";
/// What Node's fetch rejects with on a network error.
const FETCH_FAILED: &str = "fetch failed";
/// What the JS AbortController timeout rejects with.
const ABORTED: &str = "This operation was aborted";
/// What undici's `res.json()` rejects with when the body stream breaks.
const TERMINATED: &str = "terminated";

/// Hosts whose "busy" answers (503 / 429) are retried. MusicBrainz sheds load
/// with 503s, sometimes for minutes, and a single one used to sink a whole
/// artist lookup. Only it: other hosts' errors are answers callers act on.
const BUSY_RETRY_HOSTS: [&str; 1] = ["musicbrainz.org"];
const BUSY_RETRIES: u32 = 2;

/// Wait before retry `attempt` (1-based): the server's Retry-After if it gave
/// one (capped at 10s), else 2s then 4s.
fn busy_backoff(res: &reqwest::Response, attempt: u32) -> Duration {
    let fallback = Duration::from_secs(2u64 << (attempt - 1).min(3));
    res.headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|secs| Duration::from_secs(secs.min(10)))
        .unwrap_or(fallback)
}

pub fn host_config(host: &str) -> Option<HostConfig> {
    HOSTS.iter().find(|(h, _)| *h == host).map(|(_, c)| *c)
}

/// A URL that passed the pre-throttle checks.
#[derive(Debug)]
pub struct Checked {
    pub url: Url,
    pub host: String,
    pub bearer: Option<String>,
}

/// The checks the JS makes before touching the throttle, in its order:
/// `new URL` -> protocol + allowlist -> bearer requirement. `scheme` is
/// `"https"` in the app; tests use `"http"` against a local fixture.
pub fn check(raw: &str, opts: Option<&Value>, scheme: &str) -> Result<Checked, String> {
    let url = Url::parse(raw).map_err(|_| INVALID_URL.to_string())?;
    let host = url.host_str().unwrap_or("").to_string();
    let cfg = match host_config(&host) {
        Some(cfg) if url.scheme() == scheme => cfg,
        _ => return Err(format!("Host not allowed: {host}")),
    };
    let bearer = if cfg.bearer {
        // `opts && typeof opts.bearer === 'string' ? opts.bearer.trim() : ''`
        let token = opts
            .and_then(|o| o.get("bearer"))
            .and_then(Value::as_str)
            .map(js_trim)
            .unwrap_or("");
        if token.is_empty() {
            return Err(format!("Missing token for {host}"));
        }
        Some(token.to_string())
    } else {
        None
    };
    Ok(Checked { url, host, bearer })
}

/// What undici's `new Request(url, { headers })` would refuse, in its order:
/// header values that aren't ByteStrings, URLs carrying credentials, then
/// header values with CR/LF/NUL. Messages match Node's, except the last one,
/// which in Node echoes the whole `Bearer <token>` value. That would put the
/// user's token in an error the renderer displays, so it's left out here.
pub fn request_headers(checked: &Checked) -> Result<HeaderMap, String> {
    let auth = checked.bearer.as_ref().map(|t| format!("Bearer {t}"));
    let mut latin1_auth = None;
    if let Some(value) = &auth {
        for (index, unit) in value.encode_utf16().enumerate() {
            if unit > 255 {
                return Err(format!(
                    "Cannot convert argument to a ByteString because the character at index \
                     {index} has a value of {unit} which is greater than 255."
                ));
            }
        }
        // Every char is <= U+00FF here, so latin1 is lossless.
        latin1_auth = Some(value.chars().map(|c| c as u8).collect::<Vec<u8>>());
    }

    let url = &checked.url;
    if !url.username().is_empty() || url.password().is_some_and(|p| !p.is_empty()) {
        return Err(format!(
            "Request cannot be constructed from a URL that includes credentials: {url}"
        ));
    }

    let mut headers = HeaderMap::new();
    headers.insert(UA, HeaderValue::from_static(USER_AGENT));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    if let Some(bytes) = latin1_auth {
        let invalid = || "Headers.append: invalid Authorization header value.".to_string();
        if bytes.iter().any(|b| matches!(b, 0 | b'\r' | b'\n')) {
            return Err(invalid());
        }
        let mut value = HeaderValue::from_bytes(&bytes).map_err(|_| invalid())?;
        value.set_sensitive(true);
        headers.insert(AUTHORIZATION, value);
    }
    Ok(headers)
}

/// `res.json()`: UTF-8 decode (lossy, BOM stripped), then strict JSON.
/// Returns the JSON text itself so the webview parses it with `JSON.parse`
/// semantics (key order, number precision) rather than a re-serialised copy.
pub fn json_text(body: &[u8]) -> Result<String, String> {
    let text = String::from_utf8_lossy(body);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let text = text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
    match serde_json::from_str::<serde::de::IgnoredAny>(text) {
        Ok(_) => Ok(text.to_string()),
        Err(e) if e.is_eof() => Err("Unexpected end of JSON input".into()),
        Err(e) => Err(format!(
            "Unexpected token in JSON at line {} column {}",
            e.line(),
            e.column()
        )),
    }
}

/// One FIFO queue per host. `tokio::sync::Mutex` is fair, so waiters are served
/// in call order, like the JS promise chain; the guarded value is `lastAt`.
type Queue = Arc<tokio::sync::Mutex<Option<Instant>>>;

pub struct HttpGet {
    client: reqwest::Client,
    queues: Mutex<HashMap<String, Queue>>,
    scheme: &'static str,
    timeout: Duration,
}

/// The process-wide fetcher (the JS module state). Every window shares it, so
/// the per-host spacing holds across popped-out windows too.
pub fn shared() -> Result<&'static HttpGet, String> {
    static SHARED: OnceLock<Result<HttpGet, String>> = OnceLock::new();
    SHARED
        .get_or_init(|| HttpGet::new(client_builder(), "https", TIMEOUT))
        .as_ref()
        .map_err(Clone::clone)
}

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        // Node's fetch follows up to 20 redirects and, like reqwest, drops
        // Authorization when a redirect leaves the origin.
        .redirect(reqwest::redirect::Policy::limited(20))
        // Node's fetch ignores system proxy settings; so does this.
        .no_proxy()
}

impl HttpGet {
    fn new(
        builder: reqwest::ClientBuilder,
        scheme: &'static str,
        timeout: Duration,
    ) -> Result<Self, String> {
        let client = builder
            .build()
            .map_err(|e| format!("HTTP client unavailable: {e}"))?;
        Ok(Self {
            client,
            queues: Mutex::new(HashMap::new()),
            scheme,
            timeout,
        })
    }

    /// Test instance: plain http to the allowlisted host names, all resolved to
    /// a local fixture, with its own queues and a short timeout.
    #[cfg(test)]
    pub fn for_fixture(addr: std::net::SocketAddr, timeout: Duration) -> Self {
        let builder = HOSTS
            .iter()
            .fold(client_builder(), |b, (h, _)| b.resolve(h, addr));
        match Self::new(builder, "http", timeout) {
            Ok(this) => this,
            Err(e) => panic!("{e}"),
        }
    }

    /// Serialize lookups PER HOST and space their starts out to that host's
    /// rate limit. Only the start is serialised: a slow response doesn't hold
    /// the next request back beyond the gap, exactly as in the JS.
    pub async fn throttle(&self, host: &str) {
        let queue = {
            let mut queues = self.queues.lock().unwrap_or_else(|e| e.into_inner());
            queues.entry(host.to_string()).or_default().clone()
        };
        let gap = Duration::from_millis(host_config(host).map_or(DEFAULT_GAP_MS, |c| c.gap_ms));
        let mut last_at = queue.lock().await;
        if let Some(at) = *last_at {
            tokio::time::sleep_until((at + gap).into()).await;
        }
        *last_at = Some(Instant::now());
    }

    /// Fetch and parse JSON from an allowlisted host; see the command docs for
    /// the error strings. The status is in the message ("HTTP 404") because
    /// callers depend on it: lyricsFetch treats LRCLIB's exact-endpoint 404 as
    /// "try the search", and useGenius maps 401/403 to "no token".
    pub async fn get_json(&self, raw: &str, opts: Option<&Value>) -> Result<String, String> {
        let checked = check(raw, opts, self.scheme)?;
        let headers = request_headers(&checked)?;
        let retries = if BUSY_RETRY_HOSTS.contains(&checked.host.as_str()) {
            BUSY_RETRIES
        } else {
            0
        };

        let mut attempt = 0;
        let res = loop {
            self.throttle(&checked.host).await;
            // Covers connect, headers and the whole body, like the JS timer that
            // starts after the throttle and is cleared after `res.json()`.
            let res = self
                .client
                .get(checked.url.as_str())
                .headers(headers.clone())
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        ABORTED
                    } else {
                        FETCH_FAILED
                    }
                    .to_string()
                })?;
            let code = res.status().as_u16();
            if (code == 503 || code == 429) && attempt < retries {
                attempt += 1;
                tokio::time::sleep(busy_backoff(&res, attempt)).await;
                continue;
            }
            break res;
        };
        let status = res.status();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        let body = res
            .bytes()
            .await
            .map_err(|e| if e.is_timeout() { ABORTED } else { TERMINATED }.to_string())?;
        json_text(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fixture::{Fixture, Step};
    use serde::Deserialize;
    use std::collections::BTreeMap;

    #[derive(Deserialize)]
    struct Case {
        url: String,
        #[serde(default, deserialize_with = "present")]
        opts: Option<Value>,
        error: Option<String>,
        #[serde(rename = "rustError")]
        rust_error: Option<String>,
        fetch: Option<Fetch>,
    }

    #[derive(Deserialize)]
    struct Fetch {
        url: String,
        headers: BTreeMap<String, String>,
    }

    /// Keeps an explicit JSON `null` as `Some(Value::Null)` (JS passes null).
    fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
        Value::deserialize(d).map(Some)
    }

    /// The table parity.cjs checks against the real httpGet.cjs (with fetch
    /// stubbed, so undici's own Request validation is what answers).
    #[test]
    fn case_table_matches_js() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("testdata/http_get_cases.json")).unwrap();
        assert!(cases.len() > 30);
        let mut failures = Vec::new();
        for c in &cases {
            let got = check(&c.url, c.opts.as_ref(), "https").and_then(|checked| {
                let headers = request_headers(&checked)?;
                let mut map = BTreeMap::new();
                for (k, v) in &headers {
                    let v = v
                        .as_bytes()
                        .iter()
                        .map(|&b| char::from(b))
                        .collect::<String>();
                    map.insert(k.as_str().to_string(), v);
                }
                Ok((checked.url.to_string(), map))
            });
            let ok = match (&c.fetch, c.rust_error.as_ref().or(c.error.as_ref()), &got) {
                (Some(f), _, Ok((url, headers))) => *url == f.url && *headers == f.headers,
                (None, Some(want), Err(e)) => e == want,
                _ => false,
            };
            if !ok {
                failures.push(format!("{:?}: {:?}", c.url, got));
            }
        }
        assert!(failures.is_empty(), "mismatches:\n{}", failures.join("\n"));
    }

    #[test]
    fn allowlist_and_gaps_are_the_js_table() {
        let hosts: Vec<_> = HOSTS
            .iter()
            .map(|(h, c)| (*h, c.gap_ms, c.bearer))
            .collect();
        assert_eq!(
            hosts,
            [
                ("musicbrainz.org", 1100, false),
                ("en.wikipedia.org", 100, false),
                ("www.wikidata.org", 100, false),
                ("api.deezer.com", 120, false),
                ("lrclib.net", 200, false),
                ("itunes.apple.com", 3100, false),
                ("www.youtube.com", 150, false),
                ("www.googleapis.com", 100, false),
                ("api.genius.com", 250, true),
            ]
        );
        // The renderer's copy (src/services/artistProfile.ts) must agree.
        let ts = include_str!("../../../src/services/artistProfile.ts");
        let start = ts.find("export const ALLOWED_HOSTS = [").unwrap();
        let list = &ts[start..start + ts[start..].find("] as const").unwrap()];
        let ts_hosts: Vec<&str> = list
            .lines()
            .filter_map(|l| l.trim().strip_prefix('\'')?.split('\'').next())
            .collect();
        let mut ours: Vec<&str> = HOSTS.iter().map(|(h, _)| *h).collect();
        let mut theirs = ts_hosts.clone();
        ours.sort_unstable();
        theirs.sort_unstable();
        assert_eq!(ours, theirs);
    }

    #[test]
    fn json_text_is_res_json() {
        assert_eq!(
            json_text(b"{\"b\":1,\"a\":2}").unwrap(),
            "{\"b\":1,\"a\":2}"
        );
        assert_eq!(json_text(b"\xEF\xBB\xBF [1] \n").unwrap(), "[1]");
        assert_eq!(json_text(b"").unwrap_err(), "Unexpected end of JSON input");
        assert_eq!(
            json_text(b"  ").unwrap_err(),
            "Unexpected end of JSON input"
        );
        assert_eq!(
            json_text(b"{\"a\":").unwrap_err(),
            "Unexpected end of JSON input"
        );
        assert!(json_text(b"<html>")
            .unwrap_err()
            .starts_with("Unexpected token"));
        assert!(json_text(b"[1] x")
            .unwrap_err()
            .starts_with("Unexpected token"));
        assert!(json_text(b"{'a':1}").is_err());
        // Invalid UTF-8 inside a string is replaced, as TextDecoder does.
        assert_eq!(json_text(b"\"\xff\"").unwrap(), "\"\u{fffd}\"");
        // Precision and duplicate keys are left for JSON.parse to decide.
        assert_eq!(
            json_text(b"123456789012345678901234567890").unwrap(),
            "123456789012345678901234567890"
        );
    }

    fn json_response(status: &str, body: &str) -> Vec<Step> {
        vec![Step::Bytes(
            format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            )
            .into_bytes(),
        )]
    }

    fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }

    #[tokio::test]
    async fn sends_ua_accept_and_bearer_only_to_genius() {
        let fx = Fixture::start(|_| {
            [
                (
                    "/api/get",
                    json_response("200 OK", "{\"syncedLyrics\":\"[00:01.00] hi\"}"),
                ),
                (
                    "/search",
                    json_response("200 OK", "{\"response\":{\"hits\":[]}}"),
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
        })
        .await;
        let http = HttpGet::for_fixture(fx.addr, Duration::from_secs(5));
        let opts = serde_json::json!({ "bearer": "  secret-token \n" });

        let body = http
            .get_json("http://lrclib.net/api/get?x=1", Some(&opts))
            .await
            .unwrap();
        assert_eq!(body, "{\"syncedLyrics\":\"[00:01.00] hi\"}");
        let body = http
            .get_json("http://api.genius.com/search?q=a", Some(&opts))
            .await
            .unwrap();
        assert_eq!(body, "{\"response\":{\"hits\":[]}}");

        let reqs = fx.requests();
        assert_eq!(reqs.len(), 2);
        let (lrclib, genius) = (&reqs[0].head, &reqs[1].head);
        assert!(
            lrclib.starts_with("GET /api/get?x=1 HTTP/1.1\r\n"),
            "{lrclib}"
        );
        assert_eq!(header(lrclib, "host"), Some("lrclib.net"));
        assert_eq!(header(lrclib, "user-agent"), Some(USER_AGENT));
        assert_eq!(header(lrclib, "accept"), Some("application/json"));
        assert_eq!(
            header(lrclib, "authorization"),
            None,
            "token leaked to lrclib"
        );
        assert_eq!(header(genius, "host"), Some("api.genius.com"));
        assert_eq!(header(genius, "authorization"), Some("Bearer secret-token"));
        assert_eq!(header(genius, "user-agent"), Some(USER_AGENT));
    }

    #[tokio::test]
    async fn status_and_body_errors_use_the_js_messages() {
        let fx = Fixture::start(|_| {
            let mut routes = BTreeMap::new();
            routes.insert(
                "/404".into(),
                json_response("404 Not Found", "{\"error\":1}"),
            );
            routes.insert("/503".into(), json_response("503 Service Unavailable", ""));
            routes.insert("/401".into(), json_response("401 Unauthorized", "{}"));
            routes.insert("/html".into(), json_response("200 OK", "<!DOCTYPE html>"));
            routes.insert("/empty".into(), json_response("200 OK", ""));
            routes.insert(
                "/bom".into(),
                json_response("200 OK", "\u{feff}{\"ok\":true}"),
            );
            routes.insert(
                "/moved".into(),
                vec![Step::Bytes(
                    b"HTTP/1.1 302 Found\r\nLocation: /bom\r\nContent-Length: 0\r\n\r\n".to_vec(),
                )],
            );
            routes.insert(
                "/redirect-no-location".into(),
                vec![Step::Bytes(
                    b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
                )],
            );
            routes.insert("/hang".into(), vec![Step::Hang]);
            routes.insert(
                "/truncated".into(),
                vec![Step::Bytes(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n{\"a\":".to_vec(),
                )],
            );
            routes
        })
        .await;
        let http = HttpGet::for_fixture(fx.addr, Duration::from_millis(700));
        let get = |p: &str| {
            let url = format!("http://api.deezer.com{p}");
            let http = &http;
            async move { http.get_json(&url, None).await }
        };
        assert_eq!(get("/404").await.unwrap_err(), "HTTP 404");
        assert_eq!(get("/503").await.unwrap_err(), "HTTP 503");
        assert_eq!(get("/401").await.unwrap_err(), "HTTP 401");
        assert_eq!(get("/redirect-no-location").await.unwrap_err(), "HTTP 302");
        assert!(get("/html")
            .await
            .unwrap_err()
            .starts_with("Unexpected token"));
        assert_eq!(
            get("/empty").await.unwrap_err(),
            "Unexpected end of JSON input"
        );
        assert_eq!(get("/bom").await.unwrap(), "{\"ok\":true}");
        assert_eq!(get("/moved").await.unwrap(), "{\"ok\":true}");
        assert_eq!(get("/truncated").await.unwrap_err(), "terminated");
        let started = Instant::now();
        assert_eq!(
            get("/hang").await.unwrap_err(),
            "This operation was aborted"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(650),
            "{:?}",
            started.elapsed()
        );
    }

    /// Live check of the app's real client (https, rustls, Mozilla roots). The
    /// same keyless LRCLIB search the lyrics feature makes, with no user data.
    /// Ignored so the suite never needs the network:
    /// `cargo test --lib net::http_get::tests::live -- --ignored`
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn live_lrclib_search_over_https() {
        let body = shared()
            .unwrap()
            .get_json("https://lrclib.net/api/search?q=test", None)
            .await
            .unwrap();
        assert!(body.starts_with('['), "{}", &body[..body.len().min(200)]);
    }

    #[tokio::test]
    async fn network_failure_is_fetch_failed() {
        // Bind then drop to get a port nothing listens on.
        let addr = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap()
        };
        let http = HttpGet::for_fixture(addr, Duration::from_secs(5));
        assert_eq!(
            http.get_json("http://lrclib.net/api/get", None)
                .await
                .unwrap_err(),
            "fetch failed"
        );
    }

    #[tokio::test]
    async fn throttle_spaces_each_host_and_keeps_hosts_independent() {
        let http = HttpGet::for_fixture("127.0.0.1:9".parse().unwrap(), TIMEOUT);
        // First call to a host never waits.
        let t0 = Instant::now();
        http.throttle("lrclib.net").await;
        assert!(t0.elapsed() < Duration::from_millis(50));
        // Three more calls fired together run in order, >= 200 ms apart.
        let starts = Arc::new(Mutex::new(Vec::new()));
        let calls = (0..3).map(|i| {
            let (http, starts) = (&http, starts.clone());
            async move {
                // Stagger the calls by a hair so their queue order is known.
                tokio::time::sleep(Duration::from_millis(i * 5)).await;
                http.throttle("lrclib.net").await;
                starts.lock().unwrap().push((i, t0.elapsed()));
            }
        });
        // Meanwhile a Deezer call must not wait behind LRCLIB's queue.
        let deezer = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let t = Instant::now();
            http.throttle("api.deezer.com").await;
            t.elapsed()
        };
        let (_, deezer_wait) = tokio::join!(futures_util::future::join_all(calls), deezer);
        assert!(
            deezer_wait < Duration::from_millis(50),
            "deezer waited {deezer_wait:?}"
        );

        let starts = starts.lock().unwrap().clone();
        assert_eq!(
            starts.iter().map(|s| s.0).collect::<Vec<_>>(),
            [0, 1, 2],
            "FIFO order"
        );
        let mut prev = Duration::ZERO;
        for (_, at) in &starts {
            assert!(
                *at >= prev + Duration::from_millis(200),
                "gap too short: {starts:?}"
            );
            prev = *at;
        }
        assert!(
            prev < Duration::from_millis(600 + 250),
            "throttle too slow: {starts:?}"
        );
    }

    #[tokio::test]
    async fn musicbrainz_gets_its_1100ms_leash_end_to_end() {
        let fx = Fixture::start(|_| {
            let mut r = BTreeMap::new();
            r.insert(
                "/ws/2/artist/".to_string(),
                json_response("200 OK", "{\"artists\":[]}"),
            );
            r
        })
        .await;
        let http = HttpGet::for_fixture(fx.addr, Duration::from_secs(5));
        let url = "http://musicbrainz.org/ws/2/artist/?query=x&fmt=json";
        let (a, b) = tokio::join!(http.get_json(url, None), http.get_json(url, None));
        assert!(a.is_ok() && b.is_ok());
        let reqs = fx.requests();
        assert_eq!(reqs.len(), 2);
        let gap = reqs[1].at.duration_since(reqs[0].at);
        assert!(gap >= Duration::from_millis(1100), "gap {gap:?}");
        assert!(gap < Duration::from_millis(1600), "gap {gap:?}");
    }

    #[tokio::test]
    async fn rejected_calls_do_not_take_a_throttle_slot() {
        let http = HttpGet::for_fixture("127.0.0.1:9".parse().unwrap(), TIMEOUT);
        // A missing token fails before the throttle, as in the JS...
        let err = http
            .get_json("http://api.genius.com/search?q=a", None)
            .await
            .unwrap_err();
        assert_eq!(err, "Missing token for api.genius.com");
        // ...so the next Genius call starts at once.
        let t = Instant::now();
        http.throttle("api.genius.com").await;
        assert!(t.elapsed() < Duration::from_millis(50));
        // https is refused by the test instance's scheme check like http is by
        // the app's.
        let err = http
            .get_json("https://lrclib.net/api/get", None)
            .await
            .unwrap_err();
        assert_eq!(err, "Host not allowed: lrclib.net");
    }
}
