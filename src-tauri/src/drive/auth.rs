//! Port of electron/googleAuth.cjs: the encrypted store, the loopback + PKCE
//! consent flow, and access-token refresh.
//!
//! Design notes carried over from the JS (easy to get wrong):
//! 1. The SYSTEM browser, not a webview: Google refuses OAuth in embedded
//!    webviews, and the app must never see the password — only the code.
//! 2. Loopback redirect on 127.0.0.1:<OS port> plus PKCE (RFC 8252), with
//!    `state` checked so a stray request can't inject a code.
//! 3. `access_type=offline` makes Google issue a refresh token;
//!    `prompt=consent` makes it re-issue one on a re-connect.

use std::future::Future;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{sleep_until, timeout, Duration, Instant};

use super::{js, AccessToken, Drive};

/// Read-only across the user's Drive. 'drive.file' would only expose files this
/// app created, which can't browse an existing library. Never a write scope.
pub(crate) const SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";

/// Refresh a little early so a long download never dies mid-flight on a 401.
const TOKEN_EARLY_REFRESH_MS: f64 = 60_000.0;

/// Loopback request limits (the JS relied on Node's http server defaults).
const MAX_REQUEST_HEAD: usize = 16 * 1024;
const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) const NOT_CONNECTED: &str = "Not connected to Google Drive";

/// The encrypted store: `{ clientId, clientSecret, refreshToken, email,
/// grantedScope }`, same fields as the JS.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Store {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub granted_scope: Option<String>,
}

/// `getStatus()` — field-for-field what useGoogleDrive's DriveStatus expects.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DriveStatus {
    /// Has the user pasted a Google Cloud OAuth client yet?
    pub configured: bool,
    /// Is there a usable refresh token?
    pub connected: bool,
    pub email: Option<String>,
    pub encryption_available: bool,
    /// The scopes Google ACTUALLY granted (from the token response). A
    /// restricted scope missing from the consent screen is silently dropped,
    /// and this makes that a one-look diagnosis.
    pub granted_scope: Option<String>,
    pub has_drive_scope: bool,
}

/// JS truthiness for a stored string.
fn set(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

fn base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn random_base64url(len: usize) -> Result<String, String> {
    let mut buf = vec![0u8; len];
    getrandom::fill(&mut buf).map_err(|e| format!("No secure random source: {e}"))?;
    Ok(base64url(&buf))
}

/// PKCE S256: base64url(sha256(verifier)).
pub(crate) fn pkce_challenge(verifier: &str) -> String {
    base64url(Sha256::digest(verifier.as_bytes()).as_slice())
}

/// Node's `fetch failed`: what Electron's renderer showed for any transport
/// error. The reqwest detail goes to the debug log (URLs here carry no tokens).
pub(crate) fn fetch_failed(e: reqwest::Error) -> String {
    log::debug!("[drive] request failed: {e}");
    "fetch failed".into()
}

impl Drive {
    // ─── Encrypted store ────────────────────────────────────────────────────

    /// Missing, corrupt, undecryptable, or no secure storage: all mean "not
    /// set up", a normal state rather than an error.
    pub(crate) fn read_store(&self) -> Store {
        let Some(path) = &self.store_path else { return Store::default() };
        let Ok(sealed) = std::fs::read(path) else { return Store::default() };
        if !(self.vault.available)() {
            return Store::default();
        }
        (self.vault.unprotect)(&sealed)
            .ok()
            .and_then(|plain| serde_json::from_slice(&plain).ok())
            .unwrap_or_default()
    }

    pub(crate) fn write_store(&self, store: &Store) -> Result<(), String> {
        if !(self.vault.available)() {
            return Err("OS secure storage unavailable — refusing to store credentials in plaintext".into());
        }
        let path = self.store_path.as_ref().ok_or("App data folder unavailable")?;
        let plain = serde_json::to_vec(store).map_err(|e| e.to_string())?;
        let sealed = (self.vault.protect)(&plain)?;
        if let Some(dir) = path.parent() {
            // Electron's userData always existed; Tauri's app_data_dir may not yet.
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // Write-then-rename, so a crash mid-write can't leave a torn store.
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        std::fs::write(&tmp, &sealed).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
    }

    pub(crate) fn clear_store(&self) {
        if let Some(path) = &self.store_path {
            let _ = std::fs::remove_file(path); // already gone is fine
        }
    }

    fn clear_access(&self) {
        *self.access.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Cache the access token from a token response; returns it.
    fn remember_access(&self, json: &Value) -> String {
        // Faithful to `json.access_token` / `json.expires_in ?? 3600`.
        let token = js::string(json.get("access_token"));
        let expires_in = match json.get("expires_in") {
            None | Some(Value::Null) => 3600.0,
            v => js::number(v),
        };
        *self.access.lock().unwrap_or_else(|e| e.into_inner()) = Some(AccessToken {
            token: token.clone(),
            expires_at: now_ms() + expires_in * 1000.0,
        });
        token
    }

    // ─── Token endpoint ─────────────────────────────────────────────────────

    /// POST a form; parse JSON; surface Google's error_description on failure.
    pub(crate) async fn post_form(&self, endpoint: &str, params: &[(&str, &str)]) -> Result<Value, String> {
        let res = self
            .http
            .post(endpoint)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(js::search_params(params))
            .send()
            .await
            .map_err(fetch_failed)?;
        let status = res.status();
        let text = res.text().await.map_err(|_| "terminated".to_string())?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|_| format!("Token endpoint returned non-JSON (HTTP {})", status.as_u16()))?;
        if !status.is_success() {
            // Google's error_description is genuinely useful (bad secret, wrong
            // client type, redirect mismatch), so prefer it to a bare status.
            let msg = ["error_description", "error"]
                .into_iter()
                .map(|k| json.get(k))
                .find(|v| js::truthy(*v))
                .map(js::string)
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(msg);
        }
        Ok(json)
    }

    /// Exchange the refresh token for a fresh access token (cached in memory).
    async fn refresh_access_token(&self) -> Result<String, String> {
        let store = self.read_store();
        let (Some(client_id), Some(refresh)) = (set(&store.client_id), set(&store.refresh_token)) else {
            return Err(NOT_CONNECTED.into());
        };
        let mut params = vec![("client_id", client_id)];
        if let Some(secret) = set(&store.client_secret) {
            params.push(("client_secret", secret));
        }
        params.push(("refresh_token", refresh));
        params.push(("grant_type", "refresh_token"));
        let json = self.post_form(&self.ep.token, &params).await?;
        Ok(self.remember_access(&json))
    }

    /// A valid access token, refreshing when missing or close to expiry.
    pub(crate) async fn access_token(&self) -> Result<String, String> {
        let cached = self.access.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(t) = cached {
            if t.expires_at - TOKEN_EARLY_REFRESH_MS > now_ms() {
                return Ok(t.token);
            }
        }
        self.refresh_access_token().await
    }

    // ─── Public API (one per command) ───────────────────────────────────────

    pub(crate) fn status(&self) -> DriveStatus {
        let s = self.read_store();
        DriveStatus {
            configured: set(&s.client_id).is_some(),
            connected: set(&s.refresh_token).is_some(),
            has_drive_scope: s.granted_scope.as_deref().is_some_and(|g| g.contains(SCOPE)),
            email: s.email,
            encryption_available: (self.vault.available)(),
            granted_scope: s.granted_scope,
        }
    }

    /// Save the user's own OAuth client. Clears any existing session (a new
    /// client invalidates tokens issued by the old one).
    pub(crate) fn set_credentials(&self, client_id: Option<&Value>, client_secret: Option<&Value>) -> Result<DriveStatus, String> {
        // String(x || '').trim()
        let coerce = |v: Option<&Value>| if js::truthy(v) { js::trim(&js::string(v)).to_string() } else { String::new() };
        let id = coerce(client_id);
        let secret = coerce(client_secret);
        if id.is_empty() {
            return Err("Client ID is required".into());
        }
        self.write_store(&Store { client_id: Some(id), client_secret: Some(secret), ..Store::default() })?;
        self.clear_access();
        Ok(self.status())
    }

    /// Run the full consent flow: open the user's real browser, wait for the
    /// loopback redirect, redeem the code. `open` is injected for tests.
    pub(crate) async fn connect<O, F>(&self, open: O) -> Result<DriveStatus, String>
    where
        O: FnOnce(String) -> F,
        F: Future<Output = Result<(), String>>,
    {
        let store = self.read_store();
        let Some(client_id) = set(&store.client_id).map(str::to_string) else {
            return Err("Add your Google OAuth client ID first".into());
        };

        let state = random_base64url(16)?;
        let verifier = random_base64url(32)?;
        let challenge = pkce_challenge(&verifier);

        // Port 0 = let the OS pick a free one. Google permits any loopback port.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
        let deadline = Instant::now() + self.consent_timeout;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}");

        let auth_url = format!(
            "{}?{}",
            self.ep.auth,
            js::search_params(&[
                ("client_id", &client_id),
                ("redirect_uri", &redirect_uri),
                ("response_type", "code"),
                ("scope", &format!("{SCOPE} email")),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("state", &state),
                ("access_type", "offline"),
                ("prompt", "consent"),
            ])
        );

        open(auth_url).await?;
        let code = wait_for_code(listener, state, deadline).await?;

        let mut params = vec![("client_id", client_id.as_str())];
        if let Some(secret) = set(&store.client_secret) {
            params.push(("client_secret", secret));
        }
        params.push(("code", &code));
        params.push(("code_verifier", &verifier));
        params.push(("grant_type", "authorization_code"));
        params.push(("redirect_uri", &redirect_uri));
        let json = self.post_form(&self.ep.token, &params).await?;
        let access = self.remember_access(&json);

        // Which account did they pick? Nice to show; failure is cosmetic.
        let email = self.fetch_email(&access).await;

        if !js::truthy(json.get("refresh_token")) {
            return Err("Google did not return a refresh token — remove the app at myaccount.google.com/permissions and try again".into());
        }

        // Record what Google actually granted (json.scope), so a silently
        // dropped restricted scope shows in the UI instead of as a later 403.
        self.write_store(&Store {
            client_id: Some(client_id),
            client_secret: store.client_secret,
            refresh_token: Some(js::string(json.get("refresh_token"))),
            email,
            granted_scope: match json.get("scope") {
                None | Some(Value::Null) => None,
                v => Some(js::string(v)),
            },
        })?;
        Ok(self.status())
    }

    async fn fetch_email(&self, access: &str) -> Option<String> {
        let res = self.http.get(&self.ep.userinfo).bearer_auth(access).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let json: Value = res.json().await.ok()?;
        json.get("email").and_then(Value::as_str).map(str::to_string)
    }

    /// Revoke at Google (best effort) and wipe the local session, keeping the
    /// client id/secret so the user doesn't have to paste it again.
    pub(crate) async fn disconnect(&self) -> Result<DriveStatus, String> {
        let store = self.read_store();
        if let Some(refresh) = set(&store.refresh_token) {
            // Already revoked or offline: the local wipe below still matters.
            let _ = self.post_form(&self.ep.revoke, &[("token", refresh)]).await;
        }
        self.clear_access();
        if set(&store.client_id).is_some() {
            self.write_store(&Store {
                client_id: store.client_id,
                client_secret: store.client_secret,
                ..Store::default()
            })?;
        } else {
            self.clear_store();
        }
        Ok(self.status())
    }

    /// Forget everything, including the OAuth client.
    pub(crate) async fn forget(&self) -> Result<DriveStatus, String> {
        let _ = self.disconnect().await;
        self.clear_store();
        self.clear_access();
        Ok(self.status())
    }
}

// ─── Loopback listener ──────────────────────────────────────────────────────

enum Outcome {
    Code(String),
    Denied(String),
}

/// The page the browser shows after the redirect (the app can't focus the
/// browser for the user, so it says what to do).
pub(crate) fn reply_page(msg: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>BRUTAL PLAYER</title>\
         <body style=\"background:#0a0a0a;color:#eee;font:14px ui-monospace,monospace;display:flex;\
         align-items:center;justify-content:center;height:100vh;margin:0;text-align:center\">\
         <div><h1 style=\"letter-spacing:.1em\">BRUTAL PLAYER</h1><p>{msg}</p></div>"
    )
}

/// Accept connections until Google's redirect carries our `state` (or an
/// error), or the deadline passes. Connections are served concurrently, so a
/// browser's idle preconnect socket can't stall the real redirect.
async fn wait_for_code(listener: TcpListener, state: String, deadline: Instant) -> Result<String, String> {
    let state: Arc<str> = state.into();
    let (tx, mut rx) = mpsc::channel::<Outcome>(4);
    // Dropping the set on return aborts any connection still being read.
    let mut conns = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            Some(outcome) = rx.recv() => {
                return match outcome {
                    Outcome::Code(code) => Ok(code),
                    Outcome::Denied(err) => Err(format!("Google returned: {err}")),
                };
            }
            _ = sleep_until(deadline) => return Err("Timed out waiting for Google sign-in".into()),
            accepted = listener.accept() => {
                if let Ok((sock, _)) = accepted {
                    conns.spawn(serve_redirect(sock, state.clone(), tx.clone()));
                }
            }
            Some(_) = conns.join_next(), if !conns.is_empty() => {}
        }
    }
}

async fn respond(sock: &mut TcpStream, status: &str, body: &str) {
    let content_type = if body.is_empty() { "" } else { "Content-Type: text/html; charset=utf-8\r\n" };
    let head = format!(
        "HTTP/1.1 {status}\r\n{content_type}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = sock.write_all(head.as_bytes()).await;
    let _ = sock.write_all(body.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// One loopback connection: read the request head, answer it, and report the
/// outcome if this was our redirect.
async fn serve_redirect(mut sock: TcpStream, state: Arc<str>, tx: mpsc::Sender<Outcome>) {
    let mut buf = Vec::with_capacity(1024);
    let head_end = timeout(REQUEST_HEAD_TIMEOUT, async {
        let mut chunk = [0u8; 2048];
        loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                return Some(i);
            }
            if buf.len() > MAX_REQUEST_HEAD {
                return None;
            }
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    })
    .await;
    let Ok(Some(end)) = head_end else { return };

    let head = String::from_utf8_lossy(&buf[..end]);
    let target = head.lines().next().and_then(|line| line.split(' ').nth(1));
    // `new URL(req.url, 'http://127.0.0.1')`
    let base = url::Url::parse("http://127.0.0.1").ok();
    let Some(url) = target.and_then(|t| base?.join(t).ok()) else {
        respond(&mut sock, "400 Bad Request", "").await;
        return;
    };
    if url.path() != "/" {
        respond(&mut sock, "404 Not Found", "").await;
        return;
    }

    // URLSearchParams.get: the first value for a key.
    let param = |key: &str| url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned());
    let code = param("code").filter(|c| !c.is_empty());
    let err = param("error").filter(|e| !e.is_empty());
    let got_state = param("state");

    if let Some(err) = err {
        respond(&mut sock, "200 OK", &reply_page("AUTHORIZATION_DENIED — you can close this tab.")).await;
        let _ = tx.send(Outcome::Denied(err)).await;
        return;
    }
    match code {
        Some(code) if got_state.as_deref() == Some(&*state) => {
            respond(&mut sock, "200 OK", &reply_page("CONNECTED — you can close this tab and return to the app.")).await;
            let _ = tx.send(Outcome::Code(code)).await;
        }
        // Not our redirect: say so and keep listening.
        _ => respond(&mut sock, "200 OK", &reply_page("UNEXPECTED_RESPONSE — you can close this tab.")).await,
    }
}

// ─── System browser ─────────────────────────────────────────────────────────

/// `shell.openExternal(url)`: ShellExecuteExW off the async runtime, with COM
/// initialised as Microsoft recommends for ShellExecuteEx.
pub(crate) async fn open_in_browser(url: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        let _com = com::Apartment::enter();
        open::that_detached(&url).map_err(|e| format!("Failed to open: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
mod com {
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };

    /// Balanced CoInitializeEx/CoUninitialize for one blocking call.
    pub struct Apartment(bool);

    impl Apartment {
        pub fn enter() -> Self {
            // SAFETY: plain COM init on this thread; balanced in Drop only when it
            // succeeded (S_OK/S_FALSE), never after RPC_E_CHANGED_MODE.
            let hr = unsafe {
                CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32)
            };
            Self(hr >= 0)
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: matches the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        }
    }
}
