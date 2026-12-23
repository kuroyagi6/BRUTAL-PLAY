//! End-to-end tests of the ported OAuth + Drive logic against a local mock of
//! Google (token, revoke, userinfo, files.list pages, alt=media downloads).
//! No real Google endpoint, account or credential is ever contacted.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::auth::{pkce_challenge, Store, SCOPE};
use super::vault::Vault;
use super::{http_client, Drive, DriveDownloadProgress, DriveStatus, Endpoints, STORE_FILE};

// ─── Mock Google ────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
struct Req {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Req {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    fn form(&self) -> HashMap<String, String> {
        url::form_urlencoded::parse(self.body.as_bytes()).into_owned().collect()
    }
    fn params(&self) -> HashMap<String, String> {
        url::form_urlencoded::parse(self.query.as_bytes()).into_owned().collect()
    }
}

struct Resp {
    status: u16,
    body: Vec<u8>,
    /// Advertise this Content-Length but close after `body` (a cut transfer).
    declared_len: Option<usize>,
    delay: Option<Duration>,
}

impl Resp {
    fn json(status: u16, v: Value) -> Self {
        Self { status, body: v.to_string().into_bytes(), declared_len: None, delay: None }
    }
    fn raw(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self { status, body: body.into(), declared_len: None, delay: None }
    }
}

type Handler = dyn Fn(&Req) -> Resp + Send + Sync;

struct Mock {
    base: String,
    log: Arc<Mutex<Vec<Req>>>,
}

impl Mock {
    async fn start(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let log2 = log.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(serve_mock(sock, handler.clone(), log2.clone()));
            }
        });
        Self { base, log }
    }

    fn requests(&self, path: &str) -> Vec<Req> {
        self.log.lock().unwrap().iter().filter(|r| r.path == path).cloned().collect()
    }

    fn hits(&self, path: &str) -> usize {
        self.requests(path).len()
    }

    fn endpoints(&self) -> Endpoints {
        Endpoints {
            auth: format!("{}/auth", self.base),
            token: format!("{}/token", self.base),
            revoke: format!("{}/revoke", self.base),
            userinfo: format!("{}/userinfo", self.base),
            files: format!("{}/drive/v3/files", self.base),
        }
    }
}

async fn serve_mock(mut sock: tokio::net::TcpStream, handler: Arc<Handler>, log: Arc<Mutex<Vec<Req>>>) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        match sock.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let method = first.next().unwrap_or_default().to_string();
    let target = first.next().unwrap_or_default().to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        match sock.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };
    let req = Req { method, path, query, headers, body: String::from_utf8_lossy(&body).into_owned() };
    log.lock().unwrap().push(req.clone());
    let resp = handler(&req);
    if let Some(d) = resp.delay {
        tokio::time::sleep(d).await;
    }
    let head = format!(
        "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp.status,
        resp.declared_len.unwrap_or(resp.body.len())
    );
    let _ = sock.write_all(head.as_bytes()).await;
    let _ = sock.write_all(&resp.body).await;
    let _ = sock.shutdown().await;
}

// ─── Fixtures ───────────────────────────────────────────────────────────────

fn test_vault() -> Vault {
    if cfg!(windows) {
        Vault::dpapi()
    } else {
        // Reversible stand-in so the logic tests also run off Windows.
        Vault {
            available: || true,
            protect: |d| Ok(d.iter().map(|b| b ^ 0x5a).collect()),
            unprotect: |d| Ok(d.iter().map(|b| b ^ 0x5a).collect()),
        }
    }
}

fn no_vault() -> Vault {
    Vault {
        available: || false,
        protect: |_| Err("unavailable".into()),
        unprotect: |_| Err("unavailable".into()),
    }
}

struct Fx {
    _dir: TempDir,
    root: std::path::PathBuf,
    drive: Drive,
}

impl Fx {
    fn new(mock: &Mock) -> Self {
        Self::with_vault(mock, test_vault())
    }
    fn with_vault(mock: &Mock, vault: Vault) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let drive = Self::drive_in(&root, mock, vault);
        Self { _dir: dir, root, drive }
    }
    fn drive_in(root: &std::path::Path, mock: &Mock, vault: Vault) -> Drive {
        Drive::new(
            mock.endpoints(),
            Some(root.join("appdata").join(STORE_FILE)),
            Some(root.join("Music").join("BrutalPlayer").join("Google Drive")),
            vault,
            http_client(true),
        )
    }
    fn store_path(&self) -> std::path::PathBuf {
        self.root.join("appdata").join(STORE_FILE)
    }
    fn dl_dir(&self) -> std::path::PathBuf {
        self.root.join("Music").join("BrutalPlayer").join("Google Drive")
    }
    /// A connected session without running the browser flow.
    fn connected(mock: &Mock) -> Self {
        let fx = Self::new(mock);
        fx.drive
            .write_store(&Store {
                client_id: Some("cid".into()),
                client_secret: Some("csecret".into()),
                refresh_token: Some("rt-1".into()),
                email: Some("me@example.com".into()),
                granted_scope: Some(SCOPE.into()),
            })
            .unwrap();
        fx
    }
}

fn token_ok(extra: Value) -> Resp {
    let mut v = json!({ "access_token": "at-1", "expires_in": 3599, "token_type": "Bearer" });
    if let (Value::Object(m), Value::Object(e)) = (&mut v, extra) {
        m.extend(e);
    }
    Resp::json(200, v)
}

/// Google-ish happy path for every endpoint; files are served from `media`.
fn google(media: HashMap<String, Vec<u8>>) -> impl Fn(&Req) -> Resp + Send + Sync + 'static {
    move |r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({
            "refresh_token": "rt-new",
            "scope": format!("{SCOPE} https://www.googleapis.com/auth/userinfo.email openid"),
        })),
        "/userinfo" => Resp::json(200, json!({ "email": "picked@example.com", "id": "1" })),
        "/revoke" => Resp::json(200, json!({})),
        p => match p.strip_prefix("/drive/v3/files/").and_then(|id| media.get(id)) {
            Some(bytes) => Resp::raw(200, bytes.clone()),
            None => Resp::json(404, json!({ "error": { "code": 404, "message": "File not found: x." } })),
        },
    }
}

async fn http_get(url: &str) -> (u16, String) {
    let c = reqwest::Client::builder().no_proxy().build().unwrap();
    let r = c.get(url).send().await.unwrap();
    (r.status().as_u16(), r.text().await.unwrap())
}

fn query_of(url: &str) -> HashMap<String, String> {
    url::Url::parse(url).unwrap().query_pairs().into_owned().collect()
}

/// Run connect() with a scripted "browser" that receives the consent URL.
async fn connect_with<B, F>(drive: &Drive, browser: B) -> (Result<DriveStatus, String>, Option<String>, Vec<(u16, String)>)
where
    B: FnOnce(String) -> F + Send + 'static,
    F: std::future::Future<Output = Vec<(u16, String)>> + Send + 'static,
{
    type Opened = (String, JoinHandle<Vec<(u16, String)>>);
    let slot: Arc<Mutex<Option<Opened>>> = Arc::default();
    let slot2 = slot.clone();
    let result = drive
        .connect(move |url: String| {
            let task = tokio::spawn(browser(url.clone()));
            *slot2.lock().unwrap() = Some((url, task));
            async { Ok(()) }
        })
        .await;
    let taken = slot.lock().unwrap().take();
    match taken {
        Some((url, task)) => (result, Some(url), task.await.unwrap()),
        None => (result, None, Vec::new()),
    }
}

// ─── Status / credentials / store ───────────────────────────────────────────

#[tokio::test]
async fn fresh_status_shape() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    let s = fx.drive.status();
    assert_eq!(
        serde_json::to_value(&s).unwrap(),
        json!({
            "configured": false, "connected": false, "email": null,
            "encryptionAvailable": true, "grantedScope": null, "hasDriveScope": false
        })
    );
}

#[tokio::test]
async fn set_credentials_validates_trims_and_encrypts() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    for bad in [None, Some(json!(null)), Some(json!("")), Some(json!("  \t ")), Some(json!(0))] {
        assert_eq!(
            fx.drive.set_credentials(bad.as_ref(), Some(&json!("s"))).unwrap_err(),
            "Client ID is required"
        );
    }
    assert!(!fx.store_path().exists(), "nothing written for a rejected id");

    let s = fx
        .drive
        .set_credentials(Some(&json!("  my-client.apps.googleusercontent.com \n")), Some(&json!(" GOCSPX-secret ")))
        .unwrap();
    assert!(s.configured && !s.connected);
    let stored = fx.drive.read_store();
    assert_eq!(stored.client_id.as_deref(), Some("my-client.apps.googleusercontent.com"));
    assert_eq!(stored.client_secret.as_deref(), Some("GOCSPX-secret"));

    let raw = std::fs::read(fx.store_path()).unwrap();
    let needle = b"GOCSPX-secret";
    assert!(!raw.windows(needle.len()).any(|w| w == needle), "secret must not be stored in plaintext");

    // A missing secret is stored as "" (String(undefined || '')).
    fx.drive.set_credentials(Some(&json!(12345)), None).unwrap();
    let stored = fx.drive.read_store();
    assert_eq!(stored.client_id.as_deref(), Some("12345"));
    assert_eq!(stored.client_secret.as_deref(), Some(""));
}

#[tokio::test]
async fn set_credentials_clears_the_session() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::connected(&mock);
    assert!(fx.drive.status().connected);
    let s = fx.drive.set_credentials(Some(&json!("other")), Some(&json!(""))).unwrap();
    assert!(s.configured && !s.connected && s.email.is_none());
    assert_eq!(fx.drive.access_token().await.unwrap_err(), "Not connected to Google Drive");
}

#[tokio::test]
async fn refuses_plaintext_without_secure_storage() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::with_vault(&mock, no_vault());
    assert_eq!(
        fx.drive.set_credentials(Some(&json!("id")), Some(&json!("s"))).unwrap_err(),
        "OS secure storage unavailable — refusing to store credentials in plaintext"
    );
    assert!(!fx.store_path().exists());
    let s = fx.drive.status();
    assert!(!s.encryption_available && !s.configured);

    // A store left from before reads as "not set up", not as an error.
    std::fs::create_dir_all(fx.store_path().parent().unwrap()).unwrap();
    std::fs::write(fx.store_path(), b"whatever").unwrap();
    assert_eq!(fx.drive.read_store(), Store::default());
}

#[tokio::test]
async fn corrupt_or_foreign_store_reads_as_not_set_up() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    std::fs::create_dir_all(fx.store_path().parent().unwrap()).unwrap();
    // e.g. an Electron safeStorage blob ("v10" + AES-GCM) or random bytes.
    std::fs::write(fx.store_path(), b"v10\x01\x02\x03garbage").unwrap();
    assert!(!fx.drive.status().configured);
    // Valid ciphertext of non-JSON is also just "not set up".
    std::fs::write(fx.store_path(), (fx.drive.vault.protect)(b"not json").unwrap()).unwrap();
    assert!(!fx.drive.status().configured);
}

#[tokio::test]
async fn store_survives_a_restart() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::connected(&mock);
    let again = Fx::drive_in(&fx.root, &mock, test_vault());
    let s = again.status();
    assert!(s.configured && s.connected && s.has_drive_scope);
    assert_eq!(s.email.as_deref(), Some("me@example.com"));
}

// ─── Consent flow ───────────────────────────────────────────────────────────

#[tokio::test]
async fn connect_requires_a_client_and_opens_nothing() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    let (res, url, _) = connect_with(&fx.drive, |_| async { Vec::new() }).await;
    assert_eq!(res.unwrap_err(), "Add your Google OAuth client ID first");
    assert!(url.is_none(), "the browser must not open");
}

#[tokio::test]
async fn connect_full_loopback_pkce_flow() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    fx.drive.set_credentials(Some(&json!("cid.apps")), Some(&json!("csecret"))).unwrap();

    let (res, url, hits) = connect_with(&fx.drive, |auth_url| async move {
        let q = query_of(&auth_url);
        let redirect = q["redirect_uri"].clone();
        let state = q["state"].clone();
        vec![
            http_get(&format!("{redirect}/?code=stray&state=not-ours")).await,
            http_get(&format!("{redirect}/favicon.ico")).await,
            http_get(&format!("{redirect}/?code=&state={state}")).await,
            http_get(&format!("{redirect}/?code=4%2F0Ab-code&state={state}&scope=x")).await,
        ]
    })
    .await;

    let status = res.expect("connect");
    assert_eq!(
        status,
        DriveStatus {
            configured: true,
            connected: true,
            email: Some("picked@example.com".into()),
            encryption_available: true,
            granted_scope: Some(format!("{SCOPE} https://www.googleapis.com/auth/userinfo.email openid")),
            has_drive_scope: true,
        }
    );

    // The browser saw: not-ours (keep listening), 404, empty code, then ours.
    assert_eq!(hits[0].0, 200);
    assert!(hits[0].1.contains("UNEXPECTED_RESPONSE"));
    assert_eq!(hits[1].0, 404);
    assert!(hits[2].1.contains("UNEXPECTED_RESPONSE"));
    assert_eq!(hits[3].0, 200);
    assert!(hits[3].1.contains("CONNECTED — you can close this tab and return to the app."));
    assert!(hits[3].1.starts_with("<!doctype html><meta charset=\"utf-8\"><title>BRUTAL PLAYER</title>"));

    // The consent URL: same endpoint, scopes and flags as the JS.
    let url = url.unwrap();
    assert!(url.starts_with(&format!("{}/auth?client_id=cid.apps&redirect_uri=http%3A%2F%2F127.0.0.1%3A", mock.base)));
    let q = query_of(&url);
    let keys: Vec<&str> = {
        let mut k: Vec<&str> = q.keys().map(String::as_str).collect();
        k.sort_unstable();
        k
    };
    assert_eq!(
        keys,
        ["access_type", "client_id", "code_challenge", "code_challenge_method", "prompt", "redirect_uri", "response_type", "scope", "state"]
    );
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["scope"], format!("{SCOPE} email"));
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["access_type"], "offline");
    assert_eq!(q["prompt"], "consent");
    assert_eq!(q["state"].len(), 22, "16 random bytes, base64url");
    assert!(q["redirect_uri"].starts_with("http://127.0.0.1:"));

    // Token exchange: PKCE verifier matches the challenge, code decoded.
    let tok = mock.requests("/token");
    assert_eq!(tok.len(), 1);
    assert_eq!(tok[0].method, "POST");
    assert_eq!(tok[0].header("content-type"), Some("application/x-www-form-urlencoded"));
    let form = tok[0].form();
    assert_eq!(form["grant_type"], "authorization_code");
    assert_eq!(form["code"], "4/0Ab-code");
    assert_eq!(form["client_id"], "cid.apps");
    assert_eq!(form["client_secret"], "csecret");
    assert_eq!(form["redirect_uri"], q["redirect_uri"]);
    assert_eq!(form["code_verifier"].len(), 43, "32 random bytes, base64url");
    assert_eq!(pkce_challenge(&form["code_verifier"]), q["code_challenge"]);

    // Userinfo used the fresh access token.
    assert_eq!(mock.requests("/userinfo")[0].header("authorization"), Some("Bearer at-1"));

    // Stored refresh token; the cached access token serves the next call.
    assert_eq!(fx.drive.read_store().refresh_token.as_deref(), Some("rt-new"));
    assert_eq!(fx.drive.access_token().await.unwrap(), "at-1");
    assert_eq!(mock.hits("/token"), 1);

    // The listener is gone once the code arrived.
    let port: u16 = q["redirect_uri"].rsplit(':').next().unwrap().parse().unwrap();
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[tokio::test]
async fn connect_reports_denial() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    fx.drive.set_credentials(Some(&json!("cid")), None).unwrap();
    let (res, _, hits) = connect_with(&fx.drive, |auth_url| async move {
        let q = query_of(&auth_url);
        vec![http_get(&format!("{}/?error=access_denied&state={}", q["redirect_uri"], q["state"])).await]
    })
    .await;
    assert_eq!(res.unwrap_err(), "Google returned: access_denied");
    assert!(hits[0].1.contains("AUTHORIZATION_DENIED — you can close this tab."));
    assert_eq!(mock.hits("/token"), 0);
    assert!(!fx.drive.status().connected);
}

#[tokio::test]
async fn connect_times_out_and_closes_the_port() {
    let mock = Mock::start(google(HashMap::new())).await;
    let mut fx = Fx::new(&mock);
    fx.drive.consent_timeout = Duration::from_millis(300);
    fx.drive.set_credentials(Some(&json!("cid")), None).unwrap();
    let (res, url, _) = connect_with(&fx.drive, |_| async {
        // An idle preconnect-style socket must not hold the flow open.
        Vec::new()
    })
    .await;
    assert_eq!(res.unwrap_err(), "Timed out waiting for Google sign-in");
    let redirect = query_of(&url.unwrap())["redirect_uri"].clone();
    let port: u16 = redirect.rsplit(':').next().unwrap().parse().unwrap();
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[tokio::test]
async fn connect_survives_an_idle_socket() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    fx.drive.set_credentials(Some(&json!("cid")), Some(&json!("s"))).unwrap();
    let (res, _, _) = connect_with(&fx.drive, |auth_url| async move {
        let q = query_of(&auth_url);
        let port: u16 = q["redirect_uri"].rsplit(':').next().unwrap().parse().unwrap();
        // Browsers open speculative sockets that never send a request.
        let _idle = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        vec![http_get(&format!("{}/?code=c&state={}", q["redirect_uri"], q["state"])).await]
    })
    .await;
    assert!(res.unwrap().connected);
}

#[tokio::test]
async fn connect_without_refresh_token_fails_and_stores_nothing() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        _ => Resp::json(200, json!({ "email": "x@example.com" })),
    })
    .await;
    let fx = Fx::new(&mock);
    fx.drive.set_credentials(Some(&json!("cid")), Some(&json!(""))).unwrap();
    let (res, _, _) = connect_with(&fx.drive, |auth_url| async move {
        let q = query_of(&auth_url);
        vec![http_get(&format!("{}/?code=c&state={}", q["redirect_uri"], q["state"])).await]
    })
    .await;
    assert_eq!(
        res.unwrap_err(),
        "Google did not return a refresh token — remove the app at myaccount.google.com/permissions and try again"
    );
    let s = fx.drive.status();
    assert!(s.configured && !s.connected);
    // An empty secret is not sent (`clientSecret ? {client_secret} : {}`).
    assert!(!mock.requests("/token")[0].form().contains_key("client_secret"));
}

#[tokio::test]
async fn connect_surfaces_token_endpoint_errors() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => Resp::json(401, json!({ "error": "invalid_client", "error_description": "The OAuth client was not found." })),
        _ => Resp::json(404, json!({})),
    })
    .await;
    let fx = Fx::new(&mock);
    fx.drive.set_credentials(Some(&json!("cid")), Some(&json!("bad"))).unwrap();
    let (res, _, _) = connect_with(&fx.drive, |auth_url| async move {
        let q = query_of(&auth_url);
        vec![http_get(&format!("{}/?code=c&state={}", q["redirect_uri"], q["state"])).await]
    })
    .await;
    assert_eq!(res.unwrap_err(), "The OAuth client was not found.");
}

#[tokio::test]
async fn connect_propagates_a_browser_launch_failure() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    fx.drive.set_credentials(Some(&json!("cid")), None).unwrap();
    let res = fx.drive.connect(|_| async { Err("Failed to open: no browser".to_string()) }).await;
    assert_eq!(res.unwrap_err(), "Failed to open: no browser");
}

// ─── Token refresh ──────────────────────────────────────────────────────────

async fn refresh_error(resp: impl Fn() -> Resp + Send + Sync + 'static) -> String {
    let mock = Mock::start(move |_r: &Req| resp()).await;
    let fx = Fx::connected(&mock);
    fx.drive.access_token().await.unwrap_err()
}

#[tokio::test]
async fn post_form_error_messages_match_js() {
    assert_eq!(
        refresh_error(|| Resp::json(400, json!({ "error": "invalid_grant", "error_description": "Token has been expired or revoked." }))).await,
        "Token has been expired or revoked."
    );
    assert_eq!(refresh_error(|| Resp::json(400, json!({ "error": "invalid_grant" }))).await, "invalid_grant");
    assert_eq!(refresh_error(|| Resp::json(400, json!({ "error_description": "" }))).await, "HTTP 400");
    assert_eq!(
        refresh_error(|| Resp::raw(502, "<html>Bad Gateway</html>")).await,
        "Token endpoint returned non-JSON (HTTP 502)"
    );
    assert_eq!(
        refresh_error(|| Resp::raw(200, "")).await,
        "Token endpoint returned non-JSON (HTTP 200)"
    );
}

#[tokio::test]
async fn transport_failure_reads_like_node_fetch() {
    // Nothing listens on the endpoint: Node's fetch said "fetch failed".
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", free.local_addr().unwrap());
    drop(free);
    let mock = Mock::start(google(HashMap::new())).await;
    let mut fx = Fx::connected(&mock);
    fx.drive.ep.token = format!("{dead}/token");
    assert_eq!(fx.drive.access_token().await.unwrap_err(), "fetch failed");
}

#[tokio::test]
async fn refresh_uses_stored_client_and_caches() {
    let mock = Mock::start(|_r: &Req| token_ok(json!({}))).await;
    let fx = Fx::connected(&mock);
    assert_eq!(fx.drive.access_token().await.unwrap(), "at-1");
    assert_eq!(fx.drive.access_token().await.unwrap(), "at-1");
    let tok = mock.requests("/token");
    assert_eq!(tok.len(), 1, "second call served from the in-memory token");
    let form = tok[0].form();
    assert_eq!(form["grant_type"], "refresh_token");
    assert_eq!(form["refresh_token"], "rt-1");
    assert_eq!(form["client_id"], "cid");
    assert_eq!(form["client_secret"], "csecret");
}

#[tokio::test]
async fn refresh_runs_early_near_expiry() {
    // 30 s left is inside the 60 s early-refresh window: refresh every time.
    let mock = Mock::start(|_r: &Req| Resp::json(200, json!({ "access_token": "short", "expires_in": 30 }))).await;
    let fx = Fx::connected(&mock);
    fx.drive.access_token().await.unwrap();
    fx.drive.access_token().await.unwrap();
    assert_eq!(mock.hits("/token"), 2);
}

#[tokio::test]
async fn refresh_defaults_expiry_to_an_hour() {
    let mock = Mock::start(|_r: &Req| Resp::json(200, json!({ "access_token": "a", "expires_in": null }))).await;
    let fx = Fx::connected(&mock);
    fx.drive.access_token().await.unwrap();
    fx.drive.access_token().await.unwrap();
    assert_eq!(mock.hits("/token"), 1);
}

#[tokio::test]
async fn not_connected_errors() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    assert_eq!(fx.drive.access_token().await.unwrap_err(), "Not connected to Google Drive");
    fx.drive.set_credentials(Some(&json!("cid")), None).unwrap();
    assert_eq!(fx.drive.list_all_media_files(|_| {}).await.unwrap_err(), "Not connected to Google Drive");
    assert_eq!(mock.hits("/token"), 0);
}

// ─── Disconnect / forget ────────────────────────────────────────────────────

#[tokio::test]
async fn disconnect_revokes_and_keeps_the_client() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::connected(&mock);
    fx.drive.access_token().await.unwrap();
    let s = fx.drive.disconnect().await.unwrap();
    assert!(s.configured && !s.connected && s.email.is_none() && s.granted_scope.is_none());
    let revoke = mock.requests("/revoke");
    assert_eq!(revoke.len(), 1);
    assert_eq!(revoke[0].form()["token"], "rt-1");
    let kept = fx.drive.read_store();
    assert_eq!((kept.client_id.as_deref(), kept.client_secret.as_deref()), (Some("cid"), Some("csecret")));
    // The in-memory access token went with it.
    assert_eq!(fx.drive.access_token().await.unwrap_err(), "Not connected to Google Drive");
}

#[tokio::test]
async fn disconnect_wipes_locally_even_if_revoke_fails() {
    let mock = Mock::start(|_r: &Req| Resp::json(400, json!({ "error": "invalid_token" }))).await;
    let fx = Fx::connected(&mock);
    let s = fx.drive.disconnect().await.unwrap();
    assert!(s.configured && !s.connected);
}

#[tokio::test]
async fn disconnect_with_nothing_stored_is_harmless() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    let s = fx.drive.disconnect().await.unwrap();
    assert!(!s.configured && !s.connected);
    assert_eq!(mock.hits("/revoke"), 0);
}

#[tokio::test]
async fn forget_removes_everything() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::connected(&mock);
    let s = fx.drive.forget().await.unwrap();
    assert!(!s.configured && !s.connected);
    assert!(!fx.store_path().exists());
    assert_eq!(mock.hits("/revoke"), 1);
}

// ─── Listing ────────────────────────────────────────────────────────────────

fn file(id: &str, name: &str, mime: &str) -> Value {
    json!({ "id": id, "name": name, "mimeType": mime, "size": "3", "modifiedTime": "2026-01-01T00:00:00.000Z" })
}

#[tokio::test]
async fn list_walks_every_page_with_progress() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        "/drive/v3/files" => match r.params().get("pageToken").map(String::as_str) {
            None => Resp::json(200, json!({ "nextPageToken": "p2", "files": [file("1", "a.mp3", "audio/mpeg"), file("2", "b.flac", "audio/flac")] })),
            Some("p2") => Resp::json(200, json!({ "nextPageToken": "p/3+", "files": [file("3", "c.mp4", "video/mp4"), file("4", "d.m4a", "audio/mp4")] })),
            Some("p/3+") => Resp::json(200, json!({ "nextPageToken": "", "files": [file("5", "e.ogg", "audio/ogg")] })),
            Some(_) => Resp::json(400, json!({ "error": { "message": "bad token" } })),
        },
        _ => Resp::json(404, json!({})),
    })
    .await;
    let fx = Fx::connected(&mock);
    let mut progress = Vec::new();
    let files = fx.drive.list_all_media_files(|n| progress.push(n)).await.unwrap();
    assert_eq!(progress, [2, 4, 5]);
    let ids: Vec<&str> = files.iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["1", "2", "3", "4", "5"]);
    assert_eq!(files[0], file("1", "a.mp3", "audio/mpeg"), "objects pass through untouched");

    let reqs = mock.requests("/drive/v3/files");
    assert_eq!(reqs.len(), 3);
    // Byte-for-byte the query node's URLSearchParams produced.
    assert_eq!(
        reqs[0].query,
        "q=%28mimeType+contains+%27audio%2F%27+or+mimeType+contains+%27video%2F%27%29+and+trashed+%3D+false\
         &fields=nextPageToken%2C+files%28id%2C+name%2C+mimeType%2C+size%2C+modifiedTime%29\
         &pageSize=200&orderBy=name&supportsAllDrives=true&includeItemsFromAllDrives=true&corpora=allDrives"
    );
    assert!(reqs[1].query.ends_with("&pageToken=p2"));
    assert!(reqs[2].query.ends_with("&pageToken=p%2F3%2B"));
    for r in &reqs {
        assert_eq!(r.header("authorization"), Some("Bearer at-1"));
    }
    assert_eq!(mock.hits("/token"), 1, "one refresh serves every page");
}

#[tokio::test]
async fn list_handles_missing_files_and_token() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        _ => Resp::json(200, json!({})),
    })
    .await;
    let fx = Fx::connected(&mock);
    let mut progress = Vec::new();
    assert!(fx.drive.list_all_media_files(|n| progress.push(n)).await.unwrap().is_empty());
    assert_eq!(progress, [0]);
}

async fn list_error(status: u16, body: Resp) -> String {
    let body = Arc::new(Mutex::new(Some(body)));
    let mock = Mock::start(move |r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        _ => {
            let mut b = body.lock().unwrap().take().unwrap_or_else(|| Resp::raw(500, ""));
            b.status = status;
            b
        }
    })
    .await;
    let fx = Fx::connected(&mock);
    fx.drive.list_all_media_files(|_| {}).await.unwrap_err()
}

#[tokio::test]
async fn list_error_messages_match_js() {
    assert_eq!(
        list_error(403, Resp::json(0, json!({ "error": { "code": 403, "message": "Request had insufficient authentication scopes.", "errors": [{ "reason": "insufficientPermissions" }] } }))).await,
        "Drive refused the request — Request had insufficient authentication scopes. — add the drive.readonly scope under Google Auth Platform > Data Access, then SIGN_OUT and sign in again to mint a new token"
    );
    assert_eq!(
        list_error(403, Resp::json(0, json!({ "error": { "message": "Google Drive API has not been used in project 1 before or it is disabled." } }))).await,
        "Drive refused the request — Google Drive API has not been used in project 1 before or it is disabled. (is the Drive API enabled in your Google Cloud project?)"
    );
    assert_eq!(
        list_error(403, Resp::raw(0, "Forbidden")).await,
        "Drive refused the request (is the Drive API enabled in your Google Cloud project?)"
    );
    assert_eq!(
        list_error(500, Resp::json(0, json!({ "error": { "message": "Backend Error" } }))).await,
        "Drive HTTP 500 — Backend Error"
    );
    assert_eq!(list_error(404, Resp::raw(0, "<html>nope</html>")).await, "Drive HTTP 404");
    assert_eq!(list_error(401, Resp::json(0, json!({ "error": "x" }))).await, "Drive HTTP 401");
}

#[tokio::test]
async fn list_page_times_out_like_the_abort_controller() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        _ => Resp { delay: Some(Duration::from_secs(5)), ..Resp::json(200, json!({ "files": [] })) },
    })
    .await;
    let mut fx = Fx::connected(&mock);
    fx.drive.list_timeout = Duration::from_millis(200);
    assert_eq!(fx.drive.list_all_media_files(|_| {}).await.unwrap_err(), "This operation was aborted");
}

#[tokio::test]
async fn list_rejects_a_malformed_files_field() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        _ => Resp::json(200, json!({ "files": { "not": "an array" } })),
    })
    .await;
    let fx = Fx::connected(&mock);
    assert!(fx.drive.list_all_media_files(|_| {}).await.is_err());
}

// ─── Downloads ──────────────────────────────────────────────────────────────

fn media(pairs: &[(&str, &[u8])]) -> HashMap<String, Vec<u8>> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_vec())).collect()
}

fn dl(id: &str, name: Value, size: Value) -> Value {
    json!({ "id": id, "name": name, "mimeType": "audio/mpeg", "size": size })
}

#[tokio::test]
async fn download_writes_files_and_reports_progress() {
    let big: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    let mock = Mock::start(google(media(&[("id1", b"abc"), ("id%202%2Fx", &big)]))).await;
    let fx = Fx::connected(&mock);
    let files = vec![
        dl("id1", json!("one.mp3"), json!("3")),
        dl("id 2/x", json!("two: the sequel.flac"), json!(big.len().to_string())),
    ];
    let mut progress = Vec::new();
    let out = fx.drive.download_files(&files, |p| progress.push(p)).await;

    assert!(out.failed.is_empty(), "{:?}", out.failed);
    let dir = fx.dl_dir();
    assert_eq!(
        out.paths,
        [dir.join("one.mp3").to_string_lossy().into_owned(), dir.join("two_ the sequel.flac").to_string_lossy().into_owned()]
    );
    assert_eq!(std::fs::read(dir.join("one.mp3")).unwrap(), b"abc");
    assert_eq!(std::fs::read(dir.join("two_ the sequel.flac")).unwrap(), big);
    assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part")));

    assert_eq!(
        progress,
        [
            DriveDownloadProgress { done: 0, total: 2, name: json!("one.mp3") },
            DriveDownloadProgress { done: 1, total: 2, name: json!("two: the sequel.flac") },
            DriveDownloadProgress { done: 2, total: 2, name: Value::Null },
        ]
    );
    let gets = mock.requests("/drive/v3/files/id%202%2Fx");
    assert_eq!(gets.len(), 1, "id is encodeURIComponent'd");
    assert_eq!(gets[0].query, "alt=media&supportsAllDrives=true");
    assert_eq!(gets[0].header("authorization"), Some("Bearer at-1"));
    assert_eq!(serde_json::to_value(&out).unwrap()["failed"], json!([]));
}

#[tokio::test]
async fn download_skips_same_size_and_redoes_a_short_file() {
    let mock = Mock::start(google(media(&[("a", b"fresh"), ("b", b"12345")]))).await;
    let fx = Fx::connected(&mock);
    let dir = fx.dl_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("same.mp3"), b"12345").unwrap();
    std::fs::write(dir.join("short.mp3"), b"fr").unwrap();
    std::fs::write(dir.join("nosize.mp3"), b"kept").unwrap();

    let files = vec![
        dl("b", json!("same.mp3"), json!("5")),
        dl("a", json!("short.mp3"), json!("5")),
        dl("zzz", json!("nosize.mp3"), Value::Null),
    ];
    let out = fx.drive.download_files(&files, |_| {}).await;
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    assert_eq!(out.paths.len(), 3);
    assert_eq!(mock.hits("/drive/v3/files/b"), 0, "same name + size is not re-downloaded");
    assert_eq!(mock.hits("/drive/v3/files/zzz"), 0, "no size to compare: keep what's there");
    assert_eq!(mock.hits("/drive/v3/files/a"), 1);
    assert_eq!(std::fs::read(dir.join("short.mp3")).unwrap(), b"fresh");
    assert_eq!(std::fs::read(dir.join("nosize.mp3")).unwrap(), b"kept");
}

#[tokio::test]
async fn one_bad_file_does_not_abandon_the_rest() {
    let mock = Mock::start(google(media(&[("ok", b"data")]))).await;
    let fx = Fx::connected(&mock);
    let files = vec![dl("missing", json!("gone.mp3"), json!("9")), dl("ok", json!("fine.mp3"), json!("4"))];
    let out = fx.drive.download_files(&files, |_| {}).await;
    assert_eq!(out.paths, [fx.dl_dir().join("fine.mp3").to_string_lossy().into_owned()]);
    assert_eq!(out.failed, [json!({ "name": "gone.mp3", "error": "Drive HTTP 404 — File not found: x." })]);
    assert!(!fx.dl_dir().join("gone.mp3").exists());
    assert!(!fx.dl_dir().join("gone.mp3.part").exists());
}

#[tokio::test]
async fn a_cut_transfer_leaves_no_partial_file() {
    let mock = Mock::start(|r: &Req| match r.path.as_str() {
        "/token" => token_ok(json!({})),
        _ => Resp { declared_len: Some(10_000), ..Resp::raw(200, vec![7u8; 100]) },
    })
    .await;
    let fx = Fx::connected(&mock);
    let out = fx.drive.download_files(&[dl("x", json!("cut.mp3"), json!("10000"))], |_| {}).await;
    assert!(out.paths.is_empty());
    assert_eq!(out.failed, [json!({ "name": "cut.mp3", "error": "terminated" })]);
    assert!(!fx.dl_dir().join("cut.mp3").exists());
    assert!(!fx.dl_dir().join("cut.mp3.part").exists());
}

#[tokio::test]
async fn hostile_names_stay_inside_the_download_folder() {
    let mock = Mock::start(google(media(&[("e1", b"1"), ("e2", b"2"), ("e3", b"3")]))).await;
    let fx = Fx::connected(&mock);
    let files = vec![
        dl("e1", json!("../../evil.mp3"), json!("1")),
        dl("e2", json!(" .."), json!("1")),
        dl("e3", Value::Null, json!("1")),
    ];
    let out = fx.drive.download_files(&files, |_| {}).await;
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    let dir = fx.dl_dir();
    for p in &out.paths {
        let p = std::path::Path::new(p);
        assert_eq!(p.parent(), Some(dir.as_path()), "{p:?} escaped");
        assert!(p.is_file());
    }
    let names: Vec<String> =
        out.paths.iter().map(|p| std::path::Path::new(p).file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["__.._evil.mp3", "_", "untitled"]);
}

#[tokio::test]
async fn download_without_a_session_fails_per_file() {
    let mock = Mock::start(google(HashMap::new())).await;
    let fx = Fx::new(&mock);
    let mut progress = Vec::new();
    let out = fx.drive.download_files(&[dl("a", json!("a.mp3"), json!("1"))], |p| progress.push(p.done)).await;
    assert_eq!(out.failed, [json!({ "name": "a.mp3", "error": "Not connected to Google Drive" })]);
    assert_eq!(progress, [0, 1]);
}

#[tokio::test]
async fn download_dir_matches_electron_layout() {
    let mock = Mock::start(google(HashMap::new())).await;
    let mut fx = Fx::new(&mock);
    let d = fx.drive.download_dir().unwrap();
    assert!(d.ends_with(std::path::Path::new("Music").join("BrutalPlayer").join("Google Drive")));
    fx.drive.download_dir = None;
    assert_eq!(fx.drive.download_dir().unwrap_err(), "Failed to get 'music' path");
}

#[test]
fn pkce_matches_rfc7636_vector() {
    assert_eq!(
        pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}
