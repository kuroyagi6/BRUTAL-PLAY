//! The LAN remote HTTP server: an axum port of electron/remoteServer.cjs.
//!
//! Tauri-independent on purpose, so the tests can drive it on 127.0.0.1
//! ephemeral ports. `remote.rs` wires it to the app (PIN + device files,
//! `remote-command` to the main window, the IPC commands).
//!
//! Access model (two tiers), unchanged from the JS:
//!   PIN   — the 4-digit PIN (POST /auth) mints a per-device cookie token,
//!           required for everything but the page shell and /auth. The QR
//!           embeds `?pin=` so a scan authenticates in one step.
//!   TRUST — a token alone lets a device VIEW now-playing, browse, and play
//!           songs/videos on its OWN phone, but not control the PC. POST
//!           /command also requires the device to be trusted, which only the
//!           PC can grant (Settings → IPC), never over HTTP.
//! Hardening on top of the JS (never looser): constant-time PIN/token
//! comparison, a per-IP limit on wrong PINs, bounded SSE queues, a byte cap on
//! the art cache, atomic device-file writes, and stop() ending in-flight
//! streams instead of waiting for them.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path as UrlPath, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

use super::page::PAGE;

/// Same fallback list as the JS; the first free one wins.
pub const PORT_CANDIDATES: [u16; 4] = [8080, 8090, 8100, 8422];
const ART_CACHE_MAX: usize = 60;
/// Extra bound the JS didn't have: covers can be several MB each.
const ART_CACHE_MAX_BYTES: usize = 48 * 1024 * 1024;
/// express.json({ limit: '256kb' })
const JSON_LIMIT: usize = 256 * 1024;
const SSE_PING: Duration = Duration::from_secs(25);
/// Per-client queue. State is a snapshot, so a stalled phone just misses
/// intermediate pushes instead of growing memory without bound.
const SSE_QUEUE: usize = 64;
const AUTH_WINDOW: Duration = Duration::from_secs(60);
const AUTH_MAX_FAILS: usize = 10;
const STOP_GRACE: Duration = Duration::from_secs(3);
const STREAM_CHUNK: usize = 64 * 1024;

/// `resolveExistingPath` — `crate::paths::resolve_existing_path` in the app.
pub type Resolver = fn(&str) -> Option<PathBuf>;
/// Where phone commands go (the main window's `remote-command` in the app).
pub type CommandSink = Box<dyn Fn(Value) + Send + Sync>;

pub struct Config {
    /// A persisted 4-digit PIN; anything else means "generate an ephemeral one".
    pub pin: Option<String>,
    /// Device records as loaded from `remote-devices.json` (`{ devices: [...] }`).
    pub devices: Vec<Value>,
    /// Where to persist the registry; None = in-memory only.
    pub devices_file: Option<PathBuf>,
    pub host: IpAddr,
    pub ports: Vec<u16>,
    pub resolve: Resolver,
    pub on_command: CommandSink,
}

/// One paired phone, keyed by its cookie token. Field order matches the JS
/// object so the persisted file looks the same.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub token: String,
    pub name: String,
    pub ip: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub trusted: bool,
}

impl Device {
    /// JS: `if (d && d.token && d.id) devices.set(d.token, { lastSeen: d.firstSeen, ...d, trusted: !!d.trusted })`
    fn from_record(v: &Value) -> Option<Device> {
        let o = v.as_object()?;
        let text = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let num = |k: &str| {
            o.get(k)
                .and_then(|n| n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)))
        };
        let id = text("id");
        let token = text("token");
        if id.is_empty() || token.is_empty() {
            return None;
        }
        let first_seen = num("firstSeen").unwrap_or(0);
        Some(Device {
            id,
            token,
            name: text("name"),
            ip: text("ip"),
            first_seen,
            last_seen: num("lastSeen").unwrap_or(first_seen),
            trusted: o.get("trusted").is_some_and(js_truthy),
        })
    }
}

/// An id → entry index that keeps first-insertion order, like a JS Map.
#[derive(Default)]
struct Index {
    order: Vec<String>,
    map: HashMap<String, Value>,
}

impl Index {
    fn from_entries(entries: &[Value]) -> Index {
        let mut ix = Index::default();
        for e in entries {
            // JS: `if (e && e.id) next.set(e.id, e)` — ids are track/video id strings.
            let Some(id) = e.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            if ix.map.insert(id.to_owned(), e.clone()).is_none() {
                ix.order.push(id.to_owned());
            }
        }
        ix
    }

    fn native_path(&self, id: &str) -> Option<String> {
        self.map
            .get(id)?
            .get("nativePath")?
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// The safe subset for the phone: only `keys`, never `nativePath`. Keys the
    /// entry lacks are left out, as JSON.stringify drops `undefined`.
    fn list(&self, keys: &[&str]) -> Vec<Value> {
        self.order
            .iter()
            .filter_map(|id| self.map.get(id))
            .map(|e| {
                let mut out = Map::new();
                for k in keys {
                    if let Some(v) = e.get(*k) {
                        out.insert((*k).to_owned(), v.clone());
                    }
                }
                Value::Object(out)
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Audio,
    Video,
}

#[derive(Clone)]
struct ArtRec {
    mime: String,
    data: Bytes,
}

/// FIFO cover cache: at most 60 entries (as the JS) and ART_CACHE_MAX_BYTES.
#[derive(Default)]
struct ArtCache {
    items: VecDeque<(String, ArtRec)>,
    bytes: usize,
}

impl ArtCache {
    fn get(&self, id: &str) -> Option<ArtRec> {
        self.items.iter().find(|(k, _)| k == id).map(|(_, r)| r.clone())
    }

    fn insert(&mut self, id: String, rec: ArtRec) {
        if rec.data.len() > ART_CACHE_MAX_BYTES || self.get(&id).is_some() {
            return;
        }
        self.bytes += rec.data.len();
        self.items.push_back((id, rec));
        while self.items.len() > ART_CACHE_MAX || self.bytes > ART_CACHE_MAX_BYTES {
            match self.items.pop_front() {
                Some((_, old)) => self.bytes -= old.data.len(),
                None => break,
            }
        }
    }
}

struct SseClient {
    token: String,
    tx: mpsc::Sender<Bytes>,
}

struct St {
    library: Index,
    videos: Index,
    last_state: Option<Value>,
    devices: Vec<Device>,
    sse: HashMap<u64, SseClient>,
    next_client: u64,
    art: ArtCache,
    auth_fails: HashMap<IpAddr, VecDeque<Instant>>,
    persist_gen: u64,
    port: Option<u16>,
    qr: Option<String>,
    /// Cancelled by stop(): ends every streaming body of the current run.
    run_token: CancellationToken,
}

struct Running {
    token: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

pub struct RemoteServer {
    pin: String,
    host: IpAddr,
    ports: Vec<u16>,
    resolve: Resolver,
    on_command: CommandSink,
    devices_file: Option<PathBuf>,
    st: Mutex<St>,
    run: tokio::sync::Mutex<Option<Running>>,
    /// Generation of the last snapshot written, so a slow older write can never
    /// land after a newer one.
    persist_written: Arc<Mutex<u64>>,
}

impl RemoteServer {
    pub fn new(cfg: Config) -> Result<Arc<RemoteServer>, String> {
        let pin = match cfg.pin.filter(|p| valid_pin(p)) {
            Some(p) => p,
            None => random_pin().ok_or("remote: no secure random source")?,
        };
        let mut devices: Vec<Device> = Vec::new();
        for d in cfg.devices.iter().filter_map(Device::from_record) {
            match devices.iter_mut().find(|x| x.token == d.token) {
                Some(slot) => *slot = d, // later duplicate wins, keeps its slot
                None => devices.push(d),
            }
        }
        Ok(Arc::new(RemoteServer {
            pin,
            host: cfg.host,
            ports: cfg.ports,
            resolve: cfg.resolve,
            on_command: cfg.on_command,
            devices_file: cfg.devices_file,
            st: Mutex::new(St {
                library: Index::default(),
                videos: Index::default(),
                last_state: None,
                devices,
                sse: HashMap::new(),
                next_client: 0,
                art: ArtCache::default(),
                auth_fails: HashMap::new(),
                persist_gen: 0,
                port: None,
                qr: None,
                run_token: CancellationToken::new(),
            }),
            run: tokio::sync::Mutex::new(None),
            persist_written: Arc::new(Mutex::new(0)),
        }))
    }

    fn st(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Listen on the first free candidate port. A no-op if already running.
    pub async fn start(self: &Arc<Self>) -> Result<Value, String> {
        let mut run = self.run.lock().await;
        if run.is_none() {
            let (listener, port) = try_listen(self.host, &self.ports).await?;
            let token = CancellationToken::new();
            {
                let mut st = self.st();
                st.run_token = token.clone();
                st.port = Some(port);
                st.qr = None;
            }
            let app = router(self.clone()).into_make_service_with_connect_info::<SocketAddr>();
            let shutdown = token.clone().cancelled_owned();
            let task = tokio::spawn(async move {
                if let Err(e) = axum::serve(listener, app).with_graceful_shutdown(shutdown).await {
                    log::error!("[remote] server error: {e}");
                }
            });
            *run = Some(Running { token, task });
            let qr = qr_data_url(&format!("http://{}:{}/?pin={}", lan_address(), port, self.pin));
            if qr.is_none() {
                log::error!("[remote] QR generation failed");
            }
            self.st().qr = qr;
        }
        Ok(self.status())
    }

    /// Close every event stream and the listener. In-flight streams are ended
    /// rather than awaited (Node's close() would wait for them).
    pub async fn stop(&self) {
        let mut run = self.run.lock().await;
        self.st().sse.clear();
        if let Some(Running { token, mut task }) = run.take() {
            token.cancel();
            if tokio::time::timeout(STOP_GRACE, &mut task).await.is_err() {
                task.abort();
            }
            let mut st = self.st();
            st.port = None;
            st.qr = None;
        }
    }

    /// stop() for app exit, where there is nothing to await on.
    pub fn stop_now(&self) {
        {
            let mut st = self.st();
            st.sse.clear();
            st.run_token.cancel();
        }
        if let Ok(mut run) = self.run.try_lock() {
            if let Some(r) = run.take() {
                r.token.cancel();
                r.task.abort();
            }
        }
    }

    /// `{ running, port, ip, url, pin, qr }`
    pub fn status(&self) -> Value {
        let ip = lan_address();
        let st = self.st();
        json!({
            "running": st.port.is_some(),
            "port": st.port,
            "ip": ip,
            "url": st.port.map(|p| format!("http://{ip}:{p}")),
            "pin": self.pin,
            "qr": st.qr,
        })
    }

    /// Device list for the PC's Settings, most recently seen first.
    pub fn list_devices(&self) -> Vec<Value> {
        let st = self.st();
        let mut list: Vec<&Device> = st.devices.iter().collect();
        list.sort_by_key(|d| std::cmp::Reverse(d.last_seen)); // stable, like Array#sort
        list.iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "name": d.name,
                    "ip": d.ip,
                    "firstSeen": d.first_seen,
                    "lastSeen": d.last_seen,
                    "trusted": d.trusted,
                    "connected": st.sse.values().any(|c| c.token == d.token),
                })
            })
            .collect()
    }

    pub async fn set_trusted(&self, id: &str, trusted: bool) -> bool {
        let found = {
            let mut st = self.st();
            match st.devices.iter_mut().find(|d| d.id == id) {
                Some(d) => {
                    d.trusted = trusted;
                    true
                }
                None => false,
            }
        };
        if found {
            self.persist().await;
        }
        found
    }

    /// Revoke a device's token and close its event streams.
    pub async fn kick(&self, id: &str) -> bool {
        let found = {
            let mut st = self.st();
            match st.devices.iter().position(|d| d.id == id) {
                Some(i) => {
                    let token = st.devices.remove(i).token;
                    st.sse.retain(|_, c| c.token != token);
                    true
                }
                None => false,
            }
        };
        if found {
            self.persist().await;
        }
        found
    }

    /// JS: `for (const e of entries || []) …` — null/absent clears; an array
    /// rebuilds; anything the JS loop would throw on leaves it unchanged.
    pub fn set_library(&self, entries: Option<&Value>) {
        if let Some(ix) = index_from(entries) {
            self.st().library = ix;
        }
    }

    pub fn set_video_library(&self, entries: Option<&Value>) {
        if let Some(ix) = index_from(entries) {
            self.st().videos = ix;
        }
    }

    /// Store the snapshot (replayed to phones that connect later, if truthy)
    /// and push it to every open event stream.
    pub fn push_state(&self, state: Option<Value>) {
        let body = match &state {
            Some(v) => v.to_string(),
            None => "undefined".to_owned(), // JSON.stringify(undefined), as the JS wrote
        };
        let line = Bytes::from(format!("data: {body}\n\n"));
        let mut st = self.st();
        st.last_state = state.filter(js_truthy);
        for c in st.sse.values() {
            let _ = c.tx.try_send(line.clone()); // full or closed: dropped, like a dead res
        }
    }

    /// Write the registry in the background; awaiting it never blocks the runtime.
    async fn persist(&self) {
        let Some(path) = self.devices_file.clone() else {
            return;
        };
        let (gen, snapshot) = {
            let mut st = self.st();
            st.persist_gen += 1;
            (st.persist_gen, st.devices.clone())
        };
        let written = self.persist_written.clone();
        let res = tokio::task::spawn_blocking(move || {
            let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
            if gen <= *last {
                return Ok(());
            }
            write_devices(&path, &snapshot)?;
            *last = gen;
            Ok::<(), std::io::Error>(())
        })
        .await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log::error!("Could not persist remote devices: {e}"),
            Err(e) => log::error!("Could not persist remote devices: {e}"),
        }
    }

    fn native_path(&self, kind: Kind, id: &str) -> Option<String> {
        let st = self.st();
        match kind {
            Kind::Audio => st.library.native_path(id),
            Kind::Video => st.videos.native_path(id),
        }
    }

    /// requireAuth: a known cookie token → (token, trusted), and bumps lastSeen.
    #[allow(clippy::result_large_err)]
    fn require_auth(&self, headers: &HeaderMap) -> Result<(String, bool), Response> {
        let cookies = read_cookies(headers);
        let given = cookies.get("bt").map(String::as_str).unwrap_or("");
        let mut st = self.st();
        let dev = if given.is_empty() {
            None
        } else {
            st.devices.iter_mut().find(|d| ct_eq(d.token.as_bytes(), given.as_bytes()))
        };
        match dev {
            Some(d) => {
                d.last_seen = now_ms();
                Ok((d.token.clone(), d.trusted))
            }
            None => Err(json_status(StatusCode::UNAUTHORIZED, json!({ "error": "auth required" }))),
        }
    }

    /// True if this IP has used up its wrong-PIN budget for the window.
    fn auth_blocked(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let mut st = self.st();
        st.auth_fails.retain(|_, q| {
            while q.front().is_some_and(|t| now.duration_since(*t) >= AUTH_WINDOW) {
                q.pop_front();
            }
            !q.is_empty()
        });
        st.auth_fails.get(&ip).is_some_and(|q| q.len() >= AUTH_MAX_FAILS)
    }
}

fn index_from(entries: Option<&Value>) -> Option<Index> {
    match entries {
        Some(Value::Array(a)) => Some(Index::from_entries(a)),
        Some(Value::Object(_)) => None,
        Some(v @ (Value::Number(_) | Value::Bool(_))) if js_truthy(v) => None,
        _ => Some(Index::default()),
    }
}

fn write_devices(path: &Path, devices: &[Device]) -> std::io::Result<()> {
    let body = serde_json::to_string(&json!({ "devices": devices }))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)
}

// ── HTTP ────────────────────────────────────────────────────────────────────

type Shared = State<Arc<RemoteServer>>;

fn router(server: Arc<RemoteServer>) -> Router {
    Router::new()
        // The page shell is always served: it contains the PIN login UI itself.
        .route("/", get(page))
        .route("/auth", post(auth))
        .route("/events", get(events))
        .route("/command", post(command))
        .route("/library", get(library))
        .route("/art/{id}", get(art))
        .route("/stream/{id}", get(stream_audio))
        .route("/videos", get(videos))
        .route("/vstream/{id}", get(stream_video))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn(cors))
        .with_state(server)
}

/// LAN-only tool; a permissive CORS header keeps the phone browser happy.
async fn cors(req: Request, next: Next) -> Response {
    let mut res = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("Content-Type"));
    res
}

async fn page() -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], PAGE).into_response()
}

/// Exchange the PIN for a cookie token + a new (untrusted) device record.
async fn auth(
    State(sh): Shared,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let ip = addr.ip();
    if sh.auth_blocked(ip) {
        return json_status(StatusCode::TOO_MANY_REQUESTS, json!({ "error": "too many attempts" }));
    }
    let body = match read_json(&headers, body).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    // JS: String(req.body.pin) !== pin
    let given = body.get("pin").map(js_string).unwrap_or_else(|| "undefined".to_owned());
    if !ct_eq(given.as_bytes(), sh.pin.as_bytes()) {
        sh.st().auth_fails.entry(ip).or_default().push_back(Instant::now());
        return json_status(StatusCode::FORBIDDEN, json!({ "error": "bad pin" }));
    }
    let (Some(token), Some(id)) = (random_hex::<18>(), random_hex::<4>()) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let ua = headers
        .get(header::USER_AGENT)
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .unwrap_or_default();
    let now = now_ms();
    {
        let mut st = sh.st();
        st.auth_fails.remove(&ip);
        st.devices.push(Device {
            id,
            token: token.clone(),
            name: device_name(&ua),
            ip: client_ip(&addr),
            first_seen: now,
            last_seen: now,
            trusted: false,
        });
    }
    sh.persist().await;
    let mut res = Json(json!({ "ok": true, "trusted": false })).into_response();
    if let Ok(v) = HeaderValue::from_str(&format!(
        "bt={token}; Path=/; Max-Age=86400; SameSite=Lax; HttpOnly"
    )) {
        res.headers_mut().insert(header::SET_COOKIE, v);
    }
    res
}

/// Removes an SSE client from the registry when its response is dropped
/// (the phone disconnected, was kicked, or the server stopped).
struct SseGuard {
    server: Weak<RemoteServer>,
    id: u64,
}

impl Drop for SseGuard {
    fn drop(&mut self) {
        if let Some(s) = self.server.upgrade() {
            s.st().sse.remove(&self.id);
        }
    }
}

/// PC → phone state stream.
async fn events(State(sh): Shared, headers: HeaderMap) -> Response {
    let (token, _) = match sh.require_auth(&headers) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let (tx, rx) = mpsc::channel::<Bytes>(SSE_QUEUE);
    let (id, cancel) = {
        let mut st = sh.st();
        if let Some(s) = &st.last_state {
            let _ = tx.try_send(Bytes::from(format!("data: {s}\n\n")));
        }
        let id = st.next_client;
        st.next_client += 1;
        st.sse.insert(id, SseClient { token, tx });
        (id, st.run_token.clone())
    };
    let guard = SseGuard { server: Arc::downgrade(&sh), id };
    // Comment ping keeps intermediaries from closing an idle connection.
    let ping = tokio::time::interval_at(tokio::time::Instant::now() + SSE_PING, SSE_PING);
    let stream = futures_util::stream::unfold(
        (rx, ping, guard, cancel),
        |(mut rx, mut ping, guard, cancel)| async move {
            let chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => return None,
                m = rx.recv() => match m {
                    Some(b) => b,
                    None => return None, // kicked / stopped: sender dropped
                },
                _ = ping.tick() => Bytes::from_static(b": ping\n\n"),
            };
            Some((Ok::<Bytes, Infallible>(chunk), (rx, ping, guard, cancel)))
        },
    );
    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONNECTION, "keep-alive")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// phone → PC command. Requires TRUST, not just a valid PIN token.
async fn command(State(sh): Shared, headers: HeaderMap, body: Body) -> Response {
    let trusted = match sh.require_auth(&headers) {
        Ok((_, t)) => t,
        Err(r) => return r,
    };
    if !trusted {
        return json_status(StatusCode::FORBIDDEN, json!({ "error": "untrusted" }));
    }
    match read_json(&headers, body).await {
        Ok(v) => {
            (sh.on_command)(v);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(r) => r,
    }
}

/// Safe subset of the library for the phone's list (no disk paths).
async fn library(State(sh): Shared, headers: HeaderMap) -> Response {
    if let Err(r) = sh.require_auth(&headers) {
        return r;
    }
    let list = sh.st().library.list(&["id", "name", "artist", "album", "duration"]);
    Json(Value::Array(list)).into_response()
}

/// Safe subset of the video library for the phone's VIDEO tab (no disk paths).
async fn videos(State(sh): Shared, headers: HeaderMap) -> Response {
    if let Err(r) = sh.require_auth(&headers) {
        return r;
    }
    let list = sh.st().videos.list(&["id", "name", "duration", "ext"]);
    Json(Value::Array(list)).into_response()
}

fn art_response(rec: ArtRec) -> Response {
    let mime = HeaderValue::from_str(&rec.mime).unwrap_or(HeaderValue::from_static("image/jpeg"));
    (
        [(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, HeaderValue::from_static("max-age=3600"))],
        rec.data,
    )
        .into_response()
}

/// Embedded cover art for a track, extracted from its tags on demand + cached.
async fn art(State(sh): Shared, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Response {
    if let Err(r) = sh.require_auth(&headers) {
        return r;
    }
    if let Some(rec) = sh.st().art.get(&id) {
        return art_response(rec);
    }
    let Some(native) = sh.native_path(Kind::Audio, &id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let resolve = sh.resolve;
    let found = tokio::task::spawn_blocking(move || extract_cover(&resolve(&native)?))
        .await
        .ok()
        .flatten();
    match found {
        Some((mime, data)) => {
            let rec = ArtRec { mime, data: Bytes::from(data) };
            sh.st().art.insert(id, rec.clone());
            art_response(rec)
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// First embedded picture (primary tag first), and its MIME (`image/jpeg` if
/// the tag doesn't say) — what `mm.parseFile(...).common.picture[0]` gave.
pub(crate) fn extract_cover(path: &Path) -> Option<(String, Vec<u8>)> {
    use lofty::config::ParseOptions;
    use lofty::file::TaggedFileExt;
    use lofty::probe::Probe;

    let tagged = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_properties(false))
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    let pic = tagged
        .primary_tag()
        .and_then(|t| t.pictures().first())
        .or_else(|| tagged.tags().iter().find_map(|t| t.pictures().first()))?;
    let mime = pic
        .mime_type()
        .map(|m| m.as_str().to_owned())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "image/jpeg".to_owned());
    Some((mime, pic.data().to_vec()))
}

async fn stream_audio(State(sh): Shared, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Response {
    stream_from(sh, Kind::Audio, id, headers).await
}

async fn stream_video(State(sh): Shared, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Response {
    stream_from(sh, Kind::Video, id, headers).await
}

fn text_status(status: StatusCode, body: &'static str) -> Response {
    (status, body).into_response()
}

fn json_status(status: StatusCode, v: Value) -> Response {
    (status, Json(v)).into_response()
}

/// Range-stream a file from disk so the phone's <audio>/<video> can seek.
/// Shared by /stream (audio) and /vstream (video); only the index differs.
async fn stream_from(sh: Arc<RemoteServer>, kind: Kind, id: String, headers: HeaderMap) -> Response {
    if let Err(r) = sh.require_auth(&headers) {
        return r;
    }
    let Some(native) = sh.native_path(kind, &id) else {
        return text_status(StatusCode::NOT_FOUND, "unknown id");
    };
    let resolve = sh.resolve;
    let found = tokio::task::spawn_blocking(move || {
        let p = resolve(&native)?;
        let md = std::fs::metadata(&p).ok()?;
        md.is_file().then_some((p, md.len()))
    })
    .await
    .ok()
    .flatten();
    let Some((path, size)) = found else {
        return text_status(StatusCode::NOT_FOUND, "file not found");
    };

    let range_header = headers
        .get(header::RANGE)
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
    let builder = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, mime_for(&path));
    let cancel = sh.st().run_token.clone();

    let res = match parse_range(range_header.as_deref(), size) {
        Some(Err(())) => builder
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{size}"))
            .body(Body::empty()),
        Some(Ok((start, end))) => {
            let len = end - start + 1;
            match file_body(&path, start, len, cancel).await {
                Some(body) => builder
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
                    .header(header::CONTENT_LENGTH, len)
                    .body(body),
                None => return text_status(StatusCode::NOT_FOUND, "file not found"),
            }
        }
        None => match file_body(&path, 0, size, cancel).await {
            Some(body) => builder.header(header::CONTENT_LENGTH, size).body(body),
            None => return text_status(StatusCode::NOT_FOUND, "file not found"),
        },
    };
    res.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Exactly `len` bytes from `start`, streamed in chunks (never the whole file
/// in RAM), ending early if the server stops.
async fn file_body(path: &Path, start: u64, len: u64, cancel: CancellationToken) -> Option<Body> {
    let mut f = tokio::fs::File::open(path).await.ok()?;
    if start > 0 {
        f.seek(std::io::SeekFrom::Start(start)).await.ok()?;
    }
    let stream = ReaderStream::with_capacity(f.take(len), STREAM_CHUNK)
        .take_until(cancel.cancelled_owned());
    Some(Body::from_stream(stream))
}

/// MIME_TYPES from electron/localMediaProtocol.cjs.
pub(crate) fn mime_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp3" => "audio/mpeg",
        "flac" => "audio/x-flac",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "opus" => "audio/opus",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        _ => "application/octet-stream",
    }
}

/// parse_range's result: None = no Range header, Err = unsatisfiable (416).
pub(crate) type RangeSpec = Option<Result<(u64, u64), ()>>;

/// Port of `parseRange` (localMediaProtocol.cjs), quirks included:
/// None = no header (200); Some(Err) = 416; Some(Ok((start, end))) inclusive.
/// Like the JS regex `/bytes=(\d*)-(\d*)/` it isn't anchored, and a header it
/// can't read at all means "the whole file" as a 206.
pub(crate) fn parse_range(header: Option<&str>, size: u64) -> RangeSpec {
    let h = header.filter(|h| !h.is_empty())?;
    let (d1, d2) = find_bytes_spec(h).unwrap_or(("", ""));
    // i128 mirrors JS number arithmetic here (size - 1 may be -1).
    let num = |d: &str| -> Option<i128> {
        if d.is_empty() {
            None
        } else {
            Some(d.parse::<i128>().unwrap_or(i128::MAX / 4)) // parseInt of a huge run of digits
        }
    };
    let size_i = size as i128;
    let (mut start, mut end) = match (num(d1), num(d2)) {
        (None, None) => (0, size_i - 1),
        (None, Some(e)) => ((size_i - e).max(0), size_i - 1),
        (Some(s), None) => (s, size_i - 1),
        (Some(s), Some(e)) => (s, e),
    };
    end = end.min(size_i - 1);
    if start > end || start >= size_i {
        return Some(Err(()));
    }
    start = start.max(0);
    Some(Ok((start as u64, end as u64)))
}

/// Leftmost `bytes=<digits>-<digits>`, as the unanchored JS regex finds it.
fn find_bytes_spec(h: &str) -> Option<(&str, &str)> {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut from = 0;
    while let Some(off) = h[from..].find("bytes=") {
        let at = from + off + "bytes=".len();
        let n1 = digits(&h[at..]);
        if h[at + n1..].starts_with('-') {
            let rest = at + n1 + 1;
            let n2 = digits(&h[rest..]);
            return Some((&h[at..at + n1], &h[rest..rest + n2]));
        }
        from += off + 1;
    }
    None
}

/// express.json(): only parses `application/json`; anything else is `{}`.
/// Empty → `{}`; strict (top level must be an object or array) → else 400;
/// over 256 KB → 413.
#[allow(clippy::result_large_err)]
async fn read_json(headers: &HeaderMap, body: Body) -> Result<Value, Response> {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false);
    if !is_json {
        return Ok(json!({}));
    }
    let bad = || text_status(StatusCode::BAD_REQUEST, "Bad Request");
    let bytes = axum::body::to_bytes(body, JSON_LIMIT)
        .await
        .map_err(|_| text_status(StatusCode::PAYLOAD_TOO_LARGE, "request entity too large"))?;
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| bad())?;
    let first = text.trim_start_matches([' ', '\t', '\n', '\r']).chars().next();
    if !matches!(first, Some('{') | Some('[')) {
        return Err(bad());
    }
    serde_json::from_str(text).map_err(|_| bad())
}

// ── helpers ported from the JS ──────────────────────────────────────────────

/// Parse the Cookie header(s) into a map (later duplicates win, as in the JS).
pub(crate) fn read_cookies(headers: &HeaderMap) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for value in headers.get_all(header::COOKIE) {
        let header = String::from_utf8_lossy(value.as_bytes());
        for part in header.split(';') {
            if let Some(i) = part.find('=').filter(|&i| i > 0) {
                let key = part[..i].trim().to_owned();
                let raw = part[i + 1..].trim();
                let val = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().into_owned();
                out.insert(key, val);
            }
        }
    }
    out
}

/// A friendly device label from a User-Agent (order matters: Edge/Chrome/Safari).
pub(crate) fn device_name(ua: &str) -> String {
    let has = |s: &str| ua.contains(s);
    let plat = if has("iPhone") {
        "iPhone"
    } else if has("iPad") {
        "iPad"
    } else if has("Android") {
        "Android"
    } else if has("Windows") {
        "Windows"
    } else if has("Mac OS X") || has("Macintosh") {
        "Mac"
    } else if has("Linux") {
        "Linux"
    } else {
        "Device"
    };
    let br = if has("Edg/") {
        "Edge"
    } else if has("CriOS") || has("Chrome") {
        "Chrome"
    } else if has("FxiOS") || has("Firefox") {
        "Firefox"
    } else if has("Safari") {
        "Safari"
    } else {
        "Browser"
    };
    format!("{plat} \u{b7} {br}")
}

fn client_ip(addr: &SocketAddr) -> String {
    let s = addr.ip().to_string().replace("::ffff:", "");
    if s.is_empty() {
        "?".to_owned()
    } else {
        s
    }
}

/// First non-internal IPv4 address (what the phone connects to).
pub fn lan_address() -> String {
    let addrs = if_addrs::get_if_addrs().unwrap_or_default();
    pick_lan_address(addrs.iter().filter_map(|i| match i.ip() {
        IpAddr::V4(v4) => Some((v4, i.is_loopback())),
        IpAddr::V6(_) => None,
    }))
}

/// 192.168.* / 10.* / 172.* are LAN/hotspot ranges, so they're preferred.
pub(crate) fn pick_lan_address(addrs: impl Iterator<Item = (Ipv4Addr, bool)>) -> String {
    let mut prefer = None;
    let mut rest = None;
    for (ip, internal) in addrs {
        if internal {
            continue;
        }
        let o = ip.octets();
        let slot = if (o[0] == 192 && o[1] == 168) || o[0] == 10 || o[0] == 172 {
            &mut prefer
        } else {
            &mut rest
        };
        slot.get_or_insert(ip);
    }
    prefer
        .or(rest)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_owned())
}

/// QR (as a data: URL) of `text` — EC level M and a 1-module margin, like
/// QRCode.toDataURL(text, { margin: 1, width: 260 }), rendered as crisp SVG.
pub(crate) fn qr_data_url(text: &str) -> Option<String> {
    use base64::Engine as _;
    use qrcode::{Color, EcLevel, QrCode};

    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let w = code.width();
    let colors = code.to_colors();
    let n = w + 2;
    let mut d = String::new();
    for y in 0..w {
        let mut x = 0;
        while x < w {
            if colors[y * w + x] == Color::Dark {
                let run = (x..w).take_while(|&i| colors[y * w + i] == Color::Dark).count();
                d.push_str(&format!("M{} {}h{}v1h-{}z", x + 1, y + 1, run, run));
                x += run;
            } else {
                x += 1;
            }
        }
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"260\" height=\"260\" viewBox=\"0 0 {n} {n}\" shape-rendering=\"crispEdges\"><rect width=\"{n}\" height=\"{n}\" fill=\"#fff\"/><path fill=\"#000\" d=\"{d}\"/></svg>"
    );
    Some(format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    ))
}

async fn try_listen(host: IpAddr, ports: &[u16]) -> Result<(tokio::net::TcpListener, u16), String> {
    for (i, &port) in ports.iter().enumerate() {
        match tokio::net::TcpListener::bind(SocketAddr::new(host, port)).await {
            Ok(l) => {
                let bound = l.local_addr().map(|a| a.port()).unwrap_or(port);
                return Ok((l, bound));
            }
            Err(e) => {
                use std::io::ErrorKind::*;
                // AddrInUse is the JS's fallback case; PermissionDenied is what
                // Windows reports for ports in an excluded (Hyper-V) range.
                let retry = matches!(e.kind(), AddrInUse | PermissionDenied);
                if !retry || i + 1 == ports.len() {
                    let what = match e.kind() {
                        AddrInUse => "EADDRINUSE: address already in use".to_owned(),
                        PermissionDenied => "EACCES: permission denied".to_owned(),
                        AddrNotAvailable => "EADDRNOTAVAIL: address not available".to_owned(),
                        _ => e.to_string(),
                    };
                    return Err(format!("listen {what} {host}:{port}"));
                }
            }
        }
    }
    Err("no free port".to_owned())
}

pub(crate) fn valid_pin(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())
}

fn random_bytes<const N: usize>() -> Option<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).ok()?;
    Some(b)
}

/// crypto.randomBytes(N).toString('hex')
fn random_hex<const N: usize>() -> Option<String> {
    Some(random_bytes::<N>()?.iter().map(|b| format!("{b:02x}")).collect())
}

/// A uniform 4-digit PIN (1000–9999) from the OS CSPRNG.
pub fn random_pin() -> Option<String> {
    const SPAN: u32 = 9000;
    let limit = u32::MAX - u32::MAX % SPAN;
    loop {
        let r = u32::from_le_bytes(random_bytes::<4>()?);
        if r < limit {
            return Some((1000 + r % SPAN).to_string());
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// JS truthiness of a JSON value.
pub(crate) fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// JS `String(v)` for a JSON value.
pub(crate) fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => i.to_string(),
            (_, Some(u), _) => u.to_string(),
            (_, _, Some(f)) if f.fract() == 0.0 && f.abs() < 1e21 => format!("{f:.0}"),
            (_, _, Some(f)) => f.to_string(),
            _ => n.to_string(),
        },
        Value::Array(a) => a
            .iter()
            .map(|x| if x.is_null() { String::new() } else { js_string(x) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}
