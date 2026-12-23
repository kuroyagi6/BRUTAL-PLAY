//! Test-only scripted TCP server on 127.0.0.1. Each route is a list of steps
//! (write bytes, sleep, trickle, hang, reset) so a test can reproduce a radio
//! server or a JSON API byte for byte, including the broken ones. The same
//! step vocabulary is used by testdata/icy_scenarios.json and parity.cjs.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

pub enum Step {
    Bytes(Vec<u8>),
    Sleep(Duration),
    /// Write one byte at a time with a pause after each.
    Trickle(Vec<u8>, Duration),
    /// Keep the connection open, writing nothing, until the client leaves.
    Hang,
    /// Abort the connection with a TCP RST.
    Reset,
}

pub type Routes = BTreeMap<String, Vec<Step>>;

pub struct Ctx {
    pub port: u16,
    pub hostport: String,
    pub origin: String,
}

#[derive(Clone, Debug)]
pub struct Recorded {
    /// The request head, latin1-decoded, through the blank line.
    pub head: String,
    pub at: Instant,
}

pub struct Fixture {
    pub addr: SocketAddr,
    pub ctx: Ctx,
    requests: Arc<Mutex<Vec<Recorded>>>,
    task: JoinHandle<()>,
}

impl Fixture {
    pub async fn start(routes: impl FnOnce(&Ctx) -> Routes) -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fixture");
        let addr = listener.local_addr().expect("fixture addr");
        let hostport = format!("127.0.0.1:{}", addr.port());
        let ctx = Ctx {
            port: addr.port(),
            origin: format!("http://{hostport}"),
            hostport,
        };
        let routes = Arc::new(routes(&ctx));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(accept_loop(listener, routes, requests.clone()));
        Fixture {
            addr,
            ctx,
            requests,
            task,
        }
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Dropping the loop's JoinSet aborts every connection task with it.
        self.task.abort();
    }
}

async fn accept_loop(
    listener: TcpListener,
    routes: Arc<Routes>,
    requests: Arc<Mutex<Vec<Recorded>>>,
) {
    let mut conns = JoinSet::new();
    while let Ok((sock, _)) = listener.accept().await {
        while conns.try_join_next().is_some() {}
        conns.spawn(serve(sock, routes.clone(), requests.clone()));
    }
}

async fn serve(mut sock: TcpStream, routes: Arc<Routes>, requests: Arc<Mutex<Vec<Recorded>>>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match sock.read(&mut tmp).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    };
    let head: String = buf[..end].iter().map(|&b| char::from(b)).collect();
    requests.lock().unwrap().push(Recorded {
        head: head.clone(),
        at: Instant::now(),
    });

    let target = head
        .split("\r\n")
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let not_found = [Step::Bytes(
        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
    )];
    let steps = routes.get(path).map_or(&not_found[..], |s| &s[..]);

    for step in steps {
        match step {
            Step::Bytes(b) => {
                if sock.write_all(b).await.is_err() {
                    return;
                }
            }
            Step::Sleep(d) => tokio::time::sleep(*d).await,
            Step::Trickle(bytes, d) => {
                for b in bytes {
                    if sock.write_all(&[*b]).await.is_err() {
                        return;
                    }
                    tokio::time::sleep(*d).await;
                }
            }
            Step::Hang => {
                drain(&mut sock).await;
                return;
            }
            Step::Reset => {
                let _ = sock.set_zero_linger();
                return;
            }
        }
    }
    // Like Node's socket.end(): send FIN, then wait for the client to close
    // so Windows doesn't turn our close into a reset.
    let _ = sock.shutdown().await;
    let _ = tokio::time::timeout(Duration::from_secs(10), drain(&mut sock)).await;
}

async fn drain(sock: &mut TcpStream) {
    let mut sink = [0u8; 4096];
    while let Ok(n) = sock.read(&mut sink).await {
        if n == 0 {
            break;
        }
    }
}

/// `{origin}`, `{hostport}`, `{port}` and `{padN}` (N times "x"), as in
/// parity.cjs.
pub fn subst(s: &str, ctx: &Ctx) -> String {
    let mut out = s
        .replace("{origin}", &ctx.origin)
        .replace("{hostport}", &ctx.hostport)
        .replace("{port}", &ctx.port.to_string());
    while let Some(start) = out.find("{pad") {
        let Some(len) = out[start..].find('}') else {
            break;
        };
        let n: usize = out[start + 4..start + len].parse().unwrap_or(0);
        out.replace_range(start..=start + len, &"x".repeat(n));
    }
    out
}

pub fn subst_value(v: &Value, ctx: &Ctx) -> Value {
    match v {
        Value::String(s) => Value::String(subst(s, ctx)),
        Value::Array(a) => Value::Array(a.iter().map(|x| subst_value(x, ctx)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), subst_value(x, ctx)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// One JSON step from icy_scenarios.json. `sleepT` is a fraction of the
/// timeout `t` under test (8 s in the JS run, much less here).
pub fn step_from_json(v: &Value, ctx: &Ctx, t: Duration) -> Step {
    let num = |k: &str| v.get(k).and_then(Value::as_f64);
    if let Some(text) = v.get("text").and_then(Value::as_str) {
        let mut b = subst(text, ctx).into_bytes();
        if let Some(pad) = num("padTo") {
            b.resize(b.len().max(pad as usize), 0);
        }
        Step::Bytes(b)
    } else if let Some(n) = num("fill") {
        Step::Bytes(vec![num("byte").unwrap_or(65.0) as u8; n as usize])
    } else if let Some(n) = num("metaLen") {
        Step::Bytes(vec![n as u8])
    } else if let Some(hex) = v.get("hex").and_then(Value::as_str) {
        let bytes = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("hex step"))
            .collect();
        Step::Bytes(bytes)
    } else if let Some(ms) = num("sleep") {
        Step::Sleep(Duration::from_millis(ms as u64))
    } else if let Some(frac) = num("sleepT") {
        Step::Sleep(t.mul_f64(frac))
    } else if let Some(text) = v.get("trickle").and_then(Value::as_str) {
        let ms = num("ms").unwrap_or(1.0) as u64;
        Step::Trickle(subst(text, ctx).into_bytes(), Duration::from_millis(ms))
    } else if v.get("hang").is_some() {
        Step::Hang
    } else if v.get("reset").is_some() {
        Step::Reset
    } else {
        panic!("unknown step {v}")
    }
}
