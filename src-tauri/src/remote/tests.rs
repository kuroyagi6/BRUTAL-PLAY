//! Tests for the LAN remote: pure helpers checked against the JS (expected
//! values were produced by running the electron/*.cjs functions with node),
//! then the real server on 127.0.0.1 ephemeral ports.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue};
use serde_json::{json, Value};

use super::page::PAGE;
use super::server::*;
use super::{legacy_dirs_in, load_devices, load_or_create_pin, DEVICES_FILE, PIN_FILE};

const PIN: &str = "4321";
const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";

// ── pure helpers vs the JS ──────────────────────────────────────────────────

#[test]
fn parse_range_matches_js() {
    // [header, size, JS parseRange result] — None = null, Err = unsatisfiable.
    let ok = |s, e| Some(Ok((s, e)));
    let bad = Some(Err(()));
    let cases: Vec<(&str, u64, RangeSpec)> = vec![
        ("bytes=0-99", 1000, ok(0, 99)),
        ("bytes=2-5", 1000, ok(2, 5)),
        ("bytes=-10", 1000, ok(990, 999)),
        ("bytes=-2000", 1000, ok(0, 999)),
        ("bytes=10-", 1000, ok(10, 999)),
        ("bytes=1000-", 1000, bad),
        ("bytes=999-", 1000, ok(999, 999)),
        ("bytes=5-2", 1000, bad),
        ("bytes=0-5000", 1000, ok(0, 999)),
        ("bytes=-", 1000, ok(0, 999)),
        ("items=0-5", 1000, ok(0, 999)),
        ("bytes=abc,bytes=3-4", 1000, ok(3, 4)),
        ("bytes=0-1,5-6", 1000, ok(0, 1)),
        ("bytes=99999999999999999999-", 1000, bad),
        ("bytes=-0", 1000, bad),
        ("bytes=007-008", 1000, ok(7, 8)),
        ("", 1000, None),
    ];
    for (h, size, want) in cases {
        assert_eq!(parse_range(Some(h), size), want, "{h} / {size}");
    }
    assert_eq!(parse_range(None, 1000), None);
    // Every header is unsatisfiable against an empty file (JS: end = -1).
    for h in ["bytes=0-99", "bytes=-10", "bytes=10-", "bytes=-", "items=0-5", "bytes=-0"] {
        assert_eq!(parse_range(Some(h), 0), Some(Err(())), "{h} / 0");
    }
}

#[test]
fn device_name_matches_js() {
    let cases = [
        (IPHONE, "iPhone · Safari"),
        ("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/120.0 Mobile/15E148 Safari/604.1", "iPhone · Chrome"),
        ("Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Mobile Safari/537.36", "Android · Chrome"),
        ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36 Edg/120.0", "Windows · Edge"),
        ("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0; rv:121.0) Gecko/20100101 Firefox/121.0", "Mac · Firefox"),
        ("Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/121.0 Mobile/15E148 Safari/605.1.15", "iPad · Firefox"),
        ("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36", "Linux · Browser"),
        ("curl/8.4.0", "Device · Browser"),
        ("", "Device · Browser"),
    ];
    for (ua, want) in cases {
        assert_eq!(device_name(ua), want, "{ua}");
    }
}

#[test]
fn read_cookies_matches_js() {
    let parse = |c: &str| {
        let mut h = HeaderMap::new();
        h.insert("cookie", HeaderValue::from_str(c).unwrap());
        let mut v: Vec<(String, String)> = read_cookies(&h).into_iter().collect();
        v.sort();
        v
    };
    let kv = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    };
    assert_eq!(parse("bt=abc; x=1"), kv(&[("bt", "abc"), ("x", "1")]));
    assert_eq!(parse(" bt = a%20b ;bt=second"), kv(&[("bt", "second")]));
    assert_eq!(parse("=nokey; bt="), kv(&[("bt", "")]));
    assert_eq!(parse("novalue; bt=t1"), kv(&[("bt", "t1")]));
    assert!(read_cookies(&HeaderMap::new()).is_empty());
}

#[test]
fn lan_address_prefers_private_ranges_in_os_order() {
    let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
    let pick = |v: &[(&str, bool)]| pick_lan_address(v.iter().map(|(a, i)| (ip(a), *i)));
    assert_eq!(pick(&[("8.8.8.8", false), ("192.168.1.5", false)]), "192.168.1.5");
    assert_eq!(pick(&[("127.0.0.1", true), ("10.0.0.7", false), ("192.168.1.5", false)]), "10.0.0.7");
    assert_eq!(pick(&[("172.31.0.2", false)]), "172.31.0.2"); // any 172.*, like the JS regex
    assert_eq!(pick(&[("169.254.3.4", false), ("100.64.0.1", false)]), "169.254.3.4");
    assert_eq!(pick(&[("127.0.0.1", true)]), "127.0.0.1");
    assert_eq!(pick(&[]), "127.0.0.1");
    // The live call returns a dotted IPv4 address.
    assert!(lan_address().parse::<Ipv4Addr>().is_ok());
}

#[test]
fn qr_is_an_svg_data_url_with_a_one_module_margin() {
    use base64::Engine as _;
    let url = "http://192.168.1.5:8080/?pin=4321";
    let qr = qr_data_url(url).unwrap();
    let b64 = qr.strip_prefix("data:image/svg+xml;base64,").unwrap();
    let svg = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(b64).unwrap()).unwrap();
    let w = qrcode::QrCode::with_error_correction_level(url, qrcode::EcLevel::M).unwrap().width();
    assert!(svg.starts_with("<svg"), "{svg}");
    assert!(svg.contains(&format!("viewBox=\"0 0 {n} {n}\"", n = w + 2)));
    assert!(svg.contains("width=\"260\""));
    assert!(svg.contains("<path fill=\"#000\" d=\"M"));
}

#[test]
fn page_is_the_js_page_verbatim() {
    // node: PAGE.length === 23091 (UTF-16 units), LF line endings only.
    assert_eq!(PAGE.encode_utf16().count(), 23091);
    assert!(!PAGE.contains('\r'));
    assert!(PAGE.starts_with("<!doctype html>\n<html lang=\"en\">"));
    assert!(PAGE.ends_with("</html>"));
    // The template literal's `\\?` must have become `\?`.
    assert!(PAGE.contains("location.search.replace(/^\\?/,'')"));
    for marker in ["fetch('/auth'", "new EventSource('/events')", "'/stream/'+", "'/vstream/'+", "'/art/'+"] {
        assert!(PAGE.contains(marker), "{marker}");
    }
}

#[test]
fn js_string_and_truthiness() {
    assert_eq!(js_string(&json!("4321")), "4321");
    assert_eq!(js_string(&json!(4321)), "4321");
    assert_eq!(js_string(&json!(4321.0)), "4321");
    assert_eq!(js_string(&json!(null)), "null");
    assert_eq!(js_string(&json!(["43", 21])), "43,21");
    assert_eq!(js_string(&json!({})), "[object Object]");
    for v in [json!(null), json!(false), json!(0), json!(""), json!(0.0)] {
        assert!(!js_truthy(&v), "{v}");
    }
    for v in [json!(true), json!(1), json!("x"), json!([]), json!({})] {
        assert!(js_truthy(&v), "{v}");
    }
}

#[test]
fn random_pins_are_four_digits() {
    for _ in 0..500 {
        let p = random_pin().unwrap();
        assert!(valid_pin(&p), "{p}");
        let n: u32 = p.parse().unwrap();
        assert!((1000..=9999).contains(&n));
    }
    assert!(!valid_pin("123"));
    assert!(!valid_pin("12a4"));
    assert!(!valid_pin("12345"));
    assert!(!valid_pin("١٢٣٤")); // \d is ASCII-only in the JS regex
}

#[test]
fn extract_cover_matches_music_metadata() {
    // music-metadata on the same bytes: png.mp3 → image/png + PNG, jpg.mp3 →
    // image/jpeg + JPG, none.mp3 → no picture, cover.flac → image/png + PNG.
    let dir = tempfile::tempdir().unwrap();
    let f = write_art_fixtures(dir.path());
    assert_eq!(extract_cover(&f.png_mp3), Some(("image/png".into(), PNG.to_vec())));
    assert_eq!(extract_cover(&f.jpg_mp3), Some(("image/jpeg".into(), JPG.to_vec())));
    assert_eq!(extract_cover(&f.none_mp3), None);
    assert_eq!(extract_cover(&f.flac), Some(("image/png".into(), PNG.to_vec())));
    assert_eq!(extract_cover(&dir.path().join("missing.mp3")), None);
}

#[test]
fn device_records_load_leniently_like_the_js() {
    let s = server(
        vec![
            json!({ "id": "a1", "token": "t1", "name": "Old", "ip": "10.0.0.2", "firstSeen": 100, "trusted": "yes" }),
            json!({ "id": "b2", "token": "", "firstSeen": 1 }), // no token: skipped
            json!({ "token": "t3" }),                               // no id: skipped
            json!(null),
            json!({ "id": "c3", "token": "t4", "firstSeen": 50, "lastSeen": 900, "trusted": false }),
            json!({ "id": "a1-new", "token": "t1", "firstSeen": 200, "lastSeen": 300 }), // dup token: wins
        ],
        None,
    );
    assert_eq!(
        Value::Array(s.list_devices()),
        json!([
            { "id": "c3", "name": "", "ip": "", "firstSeen": 50, "lastSeen": 900, "trusted": false, "connected": false },
            { "id": "a1-new", "name": "", "ip": "", "firstSeen": 200, "lastSeen": 300, "trusted": false, "connected": false },
        ])
    );
    let s = server(vec![json!({ "id": "a1", "token": "t1", "firstSeen": 100, "trusted": "yes" })], None);
    assert_eq!(s.list_devices()[0]["lastSeen"], json!(100)); // defaults to firstSeen
    assert_eq!(s.list_devices()[0]["trusted"], json!(true)); // !!"yes"
}

#[test]
fn server_pin_falls_back_to_an_ephemeral_one_when_invalid() {
    let make = |pin: Option<&str>| {
        RemoteServer::new(Config {
            pin: pin.map(str::to_owned),
            devices: vec![],
            devices_file: None,
            host: Ipv4Addr::LOCALHOST.into(),
            ports: vec![0],
            resolve: crate::paths::resolve_existing_path,
            on_command: Box::new(|_| {}),
        })
        .unwrap()
    };
    assert_eq!(make(Some("0420")).status()["pin"], json!("0420"));
    for bad in [None, Some("12a4"), Some("12345"), Some("")] {
        let pin = make(bad).status()["pin"].as_str().unwrap().to_owned();
        assert!(valid_pin(&pin), "{pin}");
    }
}

// ── persistence + one-time Electron import ──────────────────────────────────

fn snapshot(p: &Path) -> (Vec<u8>, std::time::SystemTime) {
    (std::fs::read(p).unwrap(), std::fs::metadata(p).unwrap().modified().unwrap())
}

#[test]
fn pin_is_imported_once_from_electron_brutal_first() {
    let root = tempfile::tempdir().unwrap();
    let ours = root.path().join("com.brutal.player");
    let legacy = legacy_dirs_in(root.path(), Some(&ours));
    assert_eq!(legacy, vec![root.path().join("BRUTAL"), root.path().join("react-example")]);
    for (d, pin) in legacy.iter().zip(["1111\n", "2222"]) {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join(PIN_FILE), pin).unwrap();
    }
    let before: Vec<_> = legacy.iter().map(|d| snapshot(&d.join(PIN_FILE))).collect();

    assert_eq!(load_or_create_pin(&ours, &legacy).as_deref(), Some("1111"));
    assert_eq!(std::fs::read_to_string(ours.join(PIN_FILE)).unwrap(), "1111");
    assert_eq!(snapshot(&legacy[0].join(PIN_FILE)), before[0]);
    // Ours now exists, so a later Electron change is not re-imported.
    std::fs::write(legacy[0].join(PIN_FILE), "3333").unwrap();
    assert_eq!(load_or_create_pin(&ours, &legacy).as_deref(), Some("1111"));
    // react-example was only read.
    assert_eq!(snapshot(&legacy[1].join(PIN_FILE)), before[1]);
}

#[test]
fn pin_import_falls_back_to_react_example_then_random() {
    let root = tempfile::tempdir().unwrap();
    let legacy = legacy_dirs_in(root.path(), None);
    std::fs::create_dir_all(&legacy[0]).unwrap();
    std::fs::write(legacy[0].join(PIN_FILE), "not-a-pin").unwrap(); // invalid: skipped
    std::fs::create_dir_all(&legacy[1]).unwrap();
    std::fs::write(legacy[1].join(PIN_FILE), "2222").unwrap();
    let ours = root.path().join("a");
    assert_eq!(load_or_create_pin(&ours, &legacy).as_deref(), Some("2222"));

    // No Electron data at all: a fresh random PIN, persisted.
    let ours = root.path().join("b");
    let pin = load_or_create_pin(&ours, &[]).unwrap();
    assert!(valid_pin(&pin));
    assert_eq!(std::fs::read_to_string(ours.join(PIN_FILE)).unwrap(), pin);
    assert_eq!(load_or_create_pin(&ours, &[]).unwrap(), pin); // stable across restarts

    // A corrupt PIN of ours is replaced (JS behaviour), never re-imported.
    let ours = root.path().join("c");
    std::fs::create_dir_all(&ours).unwrap();
    std::fs::write(ours.join(PIN_FILE), "12").unwrap();
    let pin = load_or_create_pin(&ours, &legacy).unwrap();
    assert!(valid_pin(&pin));
    assert_eq!(std::fs::read_to_string(ours.join(PIN_FILE)).unwrap(), pin);
}

#[test]
fn devices_are_imported_once_and_electron_files_are_untouched() {
    let root = tempfile::tempdir().unwrap();
    let legacy = legacy_dirs_in(root.path(), None);
    std::fs::create_dir_all(&legacy[1]).unwrap();
    let rec = json!({ "id": "ab12cd34", "token": "f".repeat(36), "name": "iPhone · Safari", "ip": "192.168.1.9", "firstSeen": 1, "lastSeen": 2, "trusted": true });
    let file = legacy[1].join(DEVICES_FILE);
    std::fs::write(&file, json!({ "devices": [rec.clone()] }).to_string()).unwrap();
    let before = snapshot(&file);

    let ours = root.path().join("ours");
    assert_eq!(load_devices(&ours, &legacy), vec![rec.clone()]);
    assert!(ours.join(DEVICES_FILE).exists(), "imported copy written");
    assert_eq!(snapshot(&file), before);
    // From now on ours is authoritative.
    std::fs::write(&file, json!({ "devices": [] }).to_string()).unwrap();
    assert_eq!(load_devices(&ours, &legacy), vec![rec]);

    // A corrupt file of ours reads as no devices, like the JS (no re-import).
    std::fs::write(ours.join(DEVICES_FILE), "{oops").unwrap();
    assert!(load_devices(&ours, &legacy).is_empty());
    // Nothing anywhere: empty, and nothing written.
    let fresh = root.path().join("fresh");
    assert!(load_devices(&fresh, &[]).is_empty());
    assert!(!fresh.join(DEVICES_FILE).exists());
}

#[test]
fn legacy_dirs_never_include_our_own_dir() {
    let base = Path::new("C:\\Users\\x\\AppData\\Roaming");
    let dirs = legacy_dirs_in(base, Some(&base.join("brutal")));
    assert_eq!(dirs, vec![base.join("react-example")]);
}

// ── the real server ─────────────────────────────────────────────────────────

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
    0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00,
    0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d,
    0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
const JPG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46];

fn mpeg_frames() -> Vec<u8> {
    let mut f = vec![0u8; 417]; // MPEG-1 Layer III, 128 kbps, 44.1 kHz
    f[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    f.repeat(12)
}

fn id3_apic(mime: &str, pic: &[u8]) -> Vec<u8> {
    let mut body = vec![0u8];
    body.extend_from_slice(mime.as_bytes());
    body.extend_from_slice(&[0, 3, 0]); // NUL, front cover, empty description
    body.extend_from_slice(pic);
    let mut frame = b"APIC".to_vec();
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&body);
    let n = frame.len();
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend_from_slice(&[(n >> 21) as u8 & 0x7f, (n >> 14) as u8 & 0x7f, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f]);
    tag.extend_from_slice(&frame);
    tag
}

fn flac_with_picture(pic: &[u8]) -> Vec<u8> {
    let mut si = vec![0x10, 0x00, 0x10, 0x00, 0, 0, 0, 0, 0, 0, 0x0a, 0xc4, 0x42, 0xf0];
    si.resize(34, 0);
    let mut pb = Vec::new();
    for n in [3u32, 9] {
        pb.extend_from_slice(&n.to_be_bytes());
    }
    pb.extend_from_slice(b"image/png");
    for n in [0u32, 1, 1, 32, 0, pic.len() as u32] {
        pb.extend_from_slice(&n.to_be_bytes());
    }
    pb.extend_from_slice(pic);
    let hdr = |last: bool, ty: u8, len: usize| {
        [(if last { 0x80 } else { 0 }) | ty, (len >> 16) as u8, (len >> 8) as u8, len as u8]
    };
    let mut f = b"fLaC".to_vec();
    f.extend_from_slice(&hdr(false, 0, si.len()));
    f.extend_from_slice(&si);
    f.extend_from_slice(&hdr(true, 6, pb.len()));
    f.extend_from_slice(&pb);
    f
}

struct ArtFixtures {
    png_mp3: PathBuf,
    jpg_mp3: PathBuf,
    none_mp3: PathBuf,
    flac: PathBuf,
}

fn write_art_fixtures(dir: &Path) -> ArtFixtures {
    let w = |name: &str, bytes: Vec<u8>| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    ArtFixtures {
        png_mp3: w("png.mp3", [id3_apic("image/png", PNG), mpeg_frames()].concat()),
        jpg_mp3: w("jpg.mp3", [id3_apic("image/jpeg", JPG), mpeg_frames()].concat()),
        none_mp3: w("none.mp3", mpeg_frames()),
        flac: w("cover.flac", flac_with_picture(PNG)),
    }
}

type Cmds = Arc<Mutex<Vec<Value>>>;

fn server_with(devices: Vec<Value>, devices_file: Option<PathBuf>, ports: Vec<u16>) -> (Arc<RemoteServer>, Cmds) {
    let cmds: Cmds = Arc::default();
    let sink = cmds.clone();
    let s = RemoteServer::new(Config {
        pin: Some(PIN.to_owned()),
        devices,
        devices_file,
        host: Ipv4Addr::LOCALHOST.into(),
        ports,
        resolve: crate::paths::resolve_existing_path,
        on_command: Box::new(move |v| sink.lock().unwrap().push(v)),
    })
    .unwrap();
    (s, cmds)
}

fn server(devices: Vec<Value>, devices_file: Option<PathBuf>) -> Arc<RemoteServer> {
    server_with(devices, devices_file, vec![0]).0
}

struct H {
    s: Arc<RemoteServer>,
    cmds: Cmds,
    base: String,
    c: reqwest::Client,
}

impl H {
    async fn start(devices: Vec<Value>, devices_file: Option<PathBuf>) -> H {
        let (s, cmds) = server_with(devices, devices_file, vec![0]);
        H::running(s, cmds).await
    }

    async fn running(s: Arc<RemoteServer>, cmds: Cmds) -> H {
        let status = s.start().await.unwrap();
        assert_eq!(status["running"], json!(true));
        let port = status["port"].as_u64().unwrap();
        H {
            s,
            cmds,
            base: format!("http://127.0.0.1:{port}"),
            c: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    fn url(&self, p: &str) -> String {
        format!("{}{p}", self.base)
    }

    async fn get(&self, p: &str, cookie: Option<&str>) -> reqwest::Response {
        let mut r = self.c.get(self.url(p));
        if let Some(c) = cookie {
            r = r.header("Cookie", c);
        }
        r.send().await.unwrap()
    }

    async fn ranged(&self, p: &str, cookie: &str, range: &str) -> reqwest::Response {
        self.c.get(self.url(p)).header("Cookie", cookie).header("Range", range).send().await.unwrap()
    }

    async fn command(&self, cookie: &str, body: Value) -> reqwest::Response {
        self.c.post(self.url("/command")).header("Cookie", cookie).json(&body).send().await.unwrap()
    }

    /// PIN login as an iPhone; returns the `bt=<token>` cookie pair.
    async fn login(&self) -> String {
        let r = self
            .c
            .post(self.url("/auth"))
            .header("User-Agent", IPHONE)
            .json(&json!({ "pin": PIN }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let set = r.headers()["set-cookie"].to_str().unwrap().to_owned();
        set.split(';').next().unwrap().to_owned()
    }

    fn device_id(&self, n: usize) -> String {
        self.s.list_devices()[n]["id"].as_str().unwrap().to_owned()
    }
}

async fn json_of(r: reqwest::Response) -> Value {
    r.json().await.unwrap()
}

#[tokio::test]
async fn nothing_listens_until_start_and_stop_closes_the_port() {
    let s = server(vec![], None);
    let st = s.status();
    assert_eq!((st["running"].clone(), st["port"].clone(), st["url"].clone()), (json!(false), json!(null), json!(null)));
    assert_eq!(st["pin"], json!(PIN));
    assert_eq!(st["qr"], json!(null));

    let h = H::running(s, Arc::default()).await;
    let st = h.s.status();
    let ip = st["ip"].as_str().unwrap();
    assert_eq!(st["url"], json!(format!("http://{ip}:{}", st["port"])));
    assert!(st["qr"].as_str().unwrap().starts_with("data:image/svg+xml;base64,"));
    // start() again is a no-op returning the same status.
    assert_eq!(h.s.start().await.unwrap()["port"], st["port"]);
    assert_eq!(h.get("/", None).await.status(), 200);

    h.s.stop().await;
    let st = h.s.status();
    assert_eq!((st["running"].clone(), st["port"].clone(), st["qr"].clone()), (json!(false), json!(null), json!(null)));
    assert!(h.c.get(h.url("/")).send().await.is_err(), "port must be closed after stop");
}

#[tokio::test]
async fn page_and_cors_need_no_auth() {
    let h = H::start(vec![], None).await;
    let r = h.get("/", None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/html; charset=utf-8");
    assert_eq!(r.headers()["access-control-allow-origin"], "*");
    assert_eq!(r.text().await.unwrap(), PAGE);

    for p in ["/library", "/nope", "/auth"] {
        let r = h.c.request(reqwest::Method::OPTIONS, h.url(p)).send().await.unwrap();
        assert_eq!(r.status(), 204, "{p}");
        assert_eq!(r.headers()["access-control-allow-origin"], "*");
        assert_eq!(r.headers()["access-control-allow-headers"], "Content-Type");
    }
    assert_eq!(h.get("/nope", None).await.status(), 404);
}

#[tokio::test]
async fn every_data_route_requires_a_valid_token() {
    let h = H::start(vec![], None).await;
    let _real = h.login().await;
    for cookie in [None, Some("bt=deadbeef"), Some("bt="), Some("other=1")] {
        for p in ["/events", "/library", "/videos", "/art/x", "/stream/x", "/vstream/x"] {
            let r = h.get(p, cookie).await;
            assert_eq!(r.status(), 401, "{p} {cookie:?}");
            assert_eq!(json_of(r).await, json!({ "error": "auth required" }));
        }
        let mut req = h.c.post(h.url("/command")).json(&json!({ "type": "toggle" }));
        if let Some(c) = cookie {
            req = req.header("Cookie", c);
        }
        assert_eq!(req.send().await.unwrap().status(), 401);
    }
    assert!(h.cmds.lock().unwrap().is_empty());
}

#[tokio::test]
async fn auth_checks_the_pin_and_registers_an_untrusted_device() {
    let h = H::start(vec![], None).await;
    let post = |body: Option<Value>| {
        let mut r = h.c.post(h.url("/auth")).header("User-Agent", IPHONE);
        if let Some(b) = body {
            r = r.json(&b);
        }
        r.send()
    };
    for bad in [Some(json!({ "pin": "0000" })), Some(json!({})), None, Some(json!({ "pin": 43210 }))] {
        let r = post(bad.clone()).await.unwrap();
        assert_eq!(r.status(), 403, "{bad:?}");
        assert!(r.headers().get("set-cookie").is_none());
        assert_eq!(json_of(r).await, json!({ "error": "bad pin" }));
    }
    assert!(h.s.list_devices().is_empty());

    // String(4321) === "4321": a numeric PIN works too, as in the JS.
    let r = post(Some(json!({ "pin": 4321 }))).await.unwrap();
    assert_eq!(r.status(), 200);
    let set = r.headers()["set-cookie"].to_str().unwrap().to_owned();
    assert_eq!(json_of(r).await, json!({ "ok": true, "trusted": false }));
    let token = set.strip_prefix("bt=").unwrap().split(';').next().unwrap();
    assert_eq!(set, format!("bt={token}; Path=/; Max-Age=86400; SameSite=Lax; HttpOnly"));
    assert!(token.len() == 36 && token.bytes().all(|b| b.is_ascii_hexdigit()));

    let devs = h.s.list_devices();
    assert_eq!(devs.len(), 1);
    let d = &devs[0];
    assert_eq!(d["name"], json!("iPhone · Safari"));
    assert_eq!(d["ip"], json!("127.0.0.1"));
    assert_eq!(d["trusted"], json!(false));
    assert_eq!(d["connected"], json!(false));
    assert_eq!(d["firstSeen"], d["lastSeen"]);
    assert!(d.get("token").is_none(), "tokens never leave the server");
    let id = d["id"].as_str().unwrap();
    assert!(id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()));

    // The cookie now opens the data routes, and every login is a new device.
    assert_eq!(h.get("/library", Some(&format!("bt={token}"))).await.status(), 200);
    h.login().await;
    assert_eq!(h.s.list_devices().len(), 2);
}

#[tokio::test]
async fn wrong_pins_are_rate_limited_per_ip() {
    let h = H::start(vec![], None).await;
    for _ in 0..10 {
        let r = h.c.post(h.url("/auth")).json(&json!({ "pin": "0000" })).send().await.unwrap();
        assert_eq!(r.status(), 403);
    }
    let r = h.c.post(h.url("/auth")).json(&json!({ "pin": PIN })).send().await.unwrap();
    assert_eq!(r.status(), 429, "even the right PIN waits out the window");
    assert!(h.s.list_devices().is_empty());
}

#[tokio::test]
async fn commands_need_trust_and_reach_the_handler() {
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    let r = h.command(&cookie, json!({ "type": "toggle" })).await;
    assert_eq!(r.status(), 403);
    assert_eq!(json_of(r).await, json!({ "error": "untrusted" }));
    assert!(h.cmds.lock().unwrap().is_empty());

    assert!(!h.s.set_trusted("nope", true).await);
    assert!(h.s.set_trusted(&h.device_id(0), true).await);
    assert_eq!(h.s.list_devices()[0]["trusted"], json!(true));
    let r = h.command(&cookie, json!({ "type": "playTrack", "value": "t1" })).await;
    assert_eq!(r.status(), 204);
    assert_eq!(*h.cmds.lock().unwrap(), vec![json!({ "type": "playTrack", "value": "t1" })]);

    // express.json() parity: bad JSON 400, a scalar top level 400 (strict),
    // >256 KB 413, and a non-JSON body arrives as {}.
    let raw = |ct: &str, body: String| {
        h.c.post(h.url("/command")).header("Cookie", &cookie).header("Content-Type", ct).body(body).send()
    };
    assert_eq!(raw("application/json", "{oops".into()).await.unwrap().status(), 400);
    assert_eq!(raw("application/json", "\"toggle\"".into()).await.unwrap().status(), 400);
    let huge = format!("{{\"x\":\"{}\"}}", "a".repeat(300 * 1024));
    assert_eq!(raw("application/json; charset=utf-8", huge).await.unwrap().status(), 413);
    assert_eq!(raw("text/plain", "toggle".into()).await.unwrap().status(), 204);
    assert_eq!(h.cmds.lock().unwrap().last(), Some(&json!({})));

    // Untrusting takes control away again.
    assert!(h.s.set_trusted(&h.device_id(0), false).await);
    assert_eq!(h.command(&cookie, json!({ "type": "next" })).await.status(), 403);
}

#[tokio::test]
async fn library_and_videos_are_safe_subsets_without_paths() {
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    h.s.set_library(Some(&json!([
        { "id": "a", "name": "A", "artist": "X", "album": "Y", "duration": 61.5, "nativePath": "C:\\Music\\a.mp3" },
        { "id": "b", "name": "B", "artist": null, "duration": 10, "nativePath": "C:\\Music\\b.mp3" },
        { "name": "no id" },
        null,
        { "id": "a", "name": "A2", "nativePath": "C:\\Music\\a2.mp3" },
    ])));
    let body = h.get("/library", Some(&cookie)).await.text().await.unwrap();
    assert!(!body.contains("nativePath") && !body.contains("Music"), "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!([{ "id": "a", "name": "A2" }, { "id": "b", "name": "B", "artist": null, "duration": 10 }])
    );

    h.s.set_video_library(Some(&json!([
        { "id": "v1", "name": "Clip", "duration": 3, "ext": ".mp4", "nativePath": "C:\\Videos\\clip.mp4" },
    ])));
    assert_eq!(
        json_of(h.get("/videos", Some(&cookie)).await).await,
        json!([{ "id": "v1", "name": "Clip", "duration": 3, "ext": ".mp4" }])
    );

    // JS `entries || []`: an object would throw (unchanged), null clears.
    h.s.set_library(Some(&json!({ "id": "x" })));
    assert_eq!(json_of(h.get("/library", Some(&cookie)).await).await.as_array().unwrap().len(), 2);
    h.s.set_library(None);
    assert_eq!(json_of(h.get("/library", Some(&cookie)).await).await, json!([]));
    h.s.set_video_library(Some(&Value::Null));
    assert_eq!(json_of(h.get("/videos", Some(&cookie)).await).await, json!([]));
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

#[tokio::test]
async fn stream_serves_byte_ranges_from_disk() {
    let dir = tempfile::tempdir().unwrap();
    let data = pattern(1000);
    for name in ["song.mp3", "song.flac", "clip.mp4", "blob.xyz"] {
        std::fs::write(dir.path().join(name), &data).unwrap();
    }
    let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    h.s.set_library(Some(&json!([
        { "id": "s", "nativePath": p("song.mp3") },
        { "id": "f", "nativePath": p("song.flac") },
        { "id": "x", "nativePath": p("blob.xyz") },
        { "id": "gone", "nativePath": p("nowhere/missing.mp3") },
        { "id": "nopath" },
    ])));
    h.s.set_video_library(Some(&json!([{ "id": "v", "nativePath": p("clip.mp4") }])));

    let r = h.get("/stream/s", Some(&cookie)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "audio/mpeg");
    assert_eq!(r.headers()["accept-ranges"], "bytes");
    assert_eq!(r.headers()["content-length"], "1000");
    assert_eq!(r.bytes().await.unwrap().as_ref(), &data[..]);

    for (range, start, end) in [("bytes=2-5", 2, 5), ("bytes=-10", 990, 999), ("bytes=990-", 990, 999), ("bytes=0-5000", 0, 999)] {
        let r = h.ranged("/stream/s", &cookie, range).await;
        assert_eq!(r.status(), 206, "{range}");
        assert_eq!(r.headers()["content-range"], format!("bytes {start}-{end}/1000").as_str());
        assert_eq!(r.headers()["content-length"], (end - start + 1).to_string().as_str());
        assert_eq!(r.bytes().await.unwrap().as_ref(), &data[start..=end], "{range}");
    }

    let r = h.ranged("/stream/s", &cookie, "bytes=1000-").await;
    assert_eq!(r.status(), 416);
    assert_eq!(r.headers()["content-range"], "bytes */1000");
    assert_eq!(r.headers()["content-type"], "audio/mpeg");

    let r = h.get("/stream/unknown", Some(&cookie)).await;
    assert_eq!((r.status().as_u16(), r.text().await.unwrap()), (404, "unknown id".to_owned()));
    let r = h.get("/stream/nopath", Some(&cookie)).await;
    assert_eq!((r.status().as_u16(), r.text().await.unwrap()), (404, "unknown id".to_owned()));
    let r = h.get("/stream/gone", Some(&cookie)).await;
    assert_eq!((r.status().as_u16(), r.text().await.unwrap()), (404, "file not found".to_owned()));
    // The audio index and the video index are separate, as in the JS.
    assert_eq!(h.get("/stream/v", Some(&cookie)).await.status(), 404);
    assert_eq!(h.get("/vstream/s", Some(&cookie)).await.status(), 404);

    assert_eq!(h.get("/stream/f", Some(&cookie)).await.headers()["content-type"], "audio/x-flac");
    assert_eq!(h.get("/stream/x", Some(&cookie)).await.headers()["content-type"], "application/octet-stream");
    let r = h.ranged("/vstream/v", &cookie, "bytes=100-199").await;
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()["content-type"], "video/mp4");
    assert_eq!(r.bytes().await.unwrap().as_ref(), &data[100..200]);

    // HEAD: same headers, no body.
    let r = h.c.head(h.url("/stream/s")).header("Cookie", &cookie).header("Range", "bytes=0-9").send().await.unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()["content-length"], "10");
    assert!(r.bytes().await.unwrap().is_empty());
}

#[tokio::test]
async fn stream_follows_moved_files_through_resolve_existing_path() {
    let dir = tempfile::tempdir().unwrap();
    let real_dir = dir.path().join("Artist").join("Album");
    std::fs::create_dir_all(&real_dir).unwrap();
    let data = pattern(300);
    std::fs::write(real_dir.join("Track.MP3"), &data).unwrap();
    let stale = dir.path().join("OldFolder").join("track.mp3");
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    h.s.set_library(Some(&json!([{ "id": "t", "nativePath": stale.to_string_lossy() }])));
    let r = h.ranged("/stream/t", &cookie, "bytes=10-19").await;
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()["content-range"], "bytes 10-19/300");
    assert_eq!(r.bytes().await.unwrap().as_ref(), &data[10..20]);
}

#[tokio::test]
async fn art_is_extracted_from_tags_and_cached() {
    let dir = tempfile::tempdir().unwrap();
    let f = write_art_fixtures(dir.path());
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    let path = |p: &PathBuf| p.to_string_lossy().into_owned();
    h.s.set_library(Some(&json!([
        { "id": "png", "nativePath": path(&f.png_mp3) },
        { "id": "jpg", "nativePath": path(&f.jpg_mp3) },
        { "id": "none", "nativePath": path(&f.none_mp3) },
        { "id": "flac", "nativePath": path(&f.flac) },
    ])));

    let r = h.get("/art/png", Some(&cookie)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.headers()["cache-control"], "max-age=3600");
    assert_eq!(r.bytes().await.unwrap().as_ref(), PNG);
    let r = h.get("/art/jpg", Some(&cookie)).await;
    assert_eq!(r.headers()["content-type"], "image/jpeg");
    assert_eq!(r.bytes().await.unwrap().as_ref(), JPG);
    let r = h.get("/art/flac", Some(&cookie)).await;
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.bytes().await.unwrap().as_ref(), PNG);
    assert_eq!(h.get("/art/none", Some(&cookie)).await.status(), 404);
    assert_eq!(h.get("/art/unknown", Some(&cookie)).await.status(), 404);

    // Served from the cache once extracted, even if the file goes away.
    std::fs::remove_file(&f.png_mp3).unwrap();
    let r = h.get("/art/png", Some(&cookie)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.bytes().await.unwrap().as_ref(), PNG);
}

async fn next_chunk(r: &mut reqwest::Response) -> Option<String> {
    match tokio::time::timeout(Duration::from_secs(5), r.chunk()).await {
        Ok(Ok(Some(b))) => Some(String::from_utf8_lossy(&b).into_owned()),
        Ok(_) => None, // stream ended (or was cut off)
        Err(_) => panic!("timed out waiting for an SSE chunk"),
    }
}

#[tokio::test]
async fn events_replay_and_push_state_and_kick_closes_the_stream() {
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    h.s.push_state(Some(json!({ "name": "Song", "isPlaying": true })));

    let mut es = h.get("/events", Some(&cookie)).await;
    assert_eq!(es.status(), 200);
    assert_eq!(es.headers()["content-type"], "text/event-stream");
    assert_eq!(es.headers()["cache-control"], "no-cache");
    let first = next_chunk(&mut es).await.unwrap();
    let state: Value = serde_json::from_str(first.strip_prefix("data: ").unwrap().trim_end()).unwrap();
    assert_eq!(state, json!({ "name": "Song", "isPlaying": true }));
    assert!(first.ends_with("\n\n"));
    assert_eq!(h.s.list_devices()[0]["connected"], json!(true));

    h.s.push_state(Some(json!({ "name": "Next" })));
    let pushed = next_chunk(&mut es).await.unwrap();
    assert_eq!(pushed, format!("data: {}\n\n", json!({ "name": "Next" })));

    // Kick: the stream ends, the token is dead, the device is gone.
    assert!(h.s.kick(&h.device_id(0)).await);
    assert_eq!(next_chunk(&mut es).await, None);
    assert_eq!(h.get("/library", Some(&cookie)).await.status(), 401);
    assert!(h.s.list_devices().is_empty());
    assert!(!h.s.kick("nope").await);
}

#[tokio::test]
async fn events_open_promptly_without_state_and_falsy_state_is_not_replayed() {
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    // Headers must arrive (EventSource.onopen) before any state exists.
    let mut es = tokio::time::timeout(Duration::from_secs(3), h.get("/events", Some(&cookie)))
        .await
        .expect("SSE headers should be flushed immediately");
    assert_eq!(es.status(), 200);
    h.s.push_state(Some(Value::Null)); // pushed as `data: null`, never replayed
    assert_eq!(next_chunk(&mut es).await.unwrap(), "data: null\n\n");
    h.s.push_state(None);
    assert_eq!(next_chunk(&mut es).await.unwrap(), "data: undefined\n\n");
    drop(es);

    h.s.push_state(Some(json!({ "name": "Real" })));
    h.s.push_state(Some(json!(false)));
    let mut es = h.get("/events", Some(&cookie)).await;
    h.s.push_state(Some(json!({ "name": "Live" })));
    // `if (lastState)` was false, so the first chunk is the live push.
    assert_eq!(next_chunk(&mut es).await.unwrap(), format!("data: {}\n\n", json!({ "name": "Live" })));
}

#[tokio::test]
async fn stop_ends_open_streams_promptly() {
    let dir = tempfile::tempdir().unwrap();
    let big = dir.path().join("big.mp3");
    std::fs::write(&big, pattern(8 * 1024 * 1024)).unwrap();
    let h = H::start(vec![], None).await;
    let cookie = h.login().await;
    h.s.set_library(Some(&json!([{ "id": "big", "nativePath": big.to_string_lossy() }])));
    h.s.push_state(Some(json!({ "name": "x" })));
    let mut es = h.get("/events", Some(&cookie)).await;
    next_chunk(&mut es).await.unwrap();
    // A download that is still in flight when stop() runs.
    let mut dl = h.get("/stream/big", Some(&cookie)).await;
    dl.chunk().await.unwrap();

    tokio::time::timeout(Duration::from_secs(2), h.s.stop()).await.expect("stop must not wait on streams");
    assert_eq!(next_chunk(&mut es).await, None);
    let mut got = 0usize;
    while let Ok(Ok(Some(b))) = tokio::time::timeout(Duration::from_secs(5), dl.chunk()).await {
        got += b.len();
    }
    assert!(got < 8 * 1024 * 1024, "the download was cut off by stop()");
    assert_eq!(h.s.list_devices()[0]["connected"], json!(false));
}

#[tokio::test]
async fn devices_persist_and_trust_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("data").join(DEVICES_FILE);
    let h = H::start(vec![], Some(file.clone())).await;
    let cookie = h.login().await;
    let id = h.device_id(0);
    assert!(h.s.set_trusted(&id, true).await);
    h.s.stop().await;

    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let rec = &saved["devices"][0];
    let mut keys: Vec<&str> = rec.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, vec!["firstSeen", "id", "ip", "lastSeen", "name", "token", "trusted"]);
    assert_eq!(rec["id"], json!(id));
    assert_eq!(rec["trusted"], json!(true));
    assert_eq!(format!("bt={}", rec["token"].as_str().unwrap()), cookie);

    // A new server (app restart) recognises the phone's cookie and its trust.
    let loaded = load_devices(file.parent().unwrap(), &[]);
    let h2 = H::start(loaded, Some(file.clone())).await;
    assert_eq!(h2.get("/library", Some(&cookie)).await.status(), 200);
    assert_eq!(h2.command(&cookie, json!({ "type": "toggle" })).await.status(), 204);
    assert_eq!(h2.cmds.lock().unwrap().len(), 1);

    assert!(h2.s.kick(&id).await);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, json!({ "devices": [] }));
}

#[tokio::test]
async fn port_fallback_skips_busy_ports() {
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = busy.local_addr().unwrap().port();

    let (s, cmds) = server_with(vec![], None, vec![taken, 0]);
    let h = H::running(s, cmds).await;
    let port = h.s.status()["port"].as_u64().unwrap() as u16;
    assert_ne!(port, taken);
    assert_eq!(h.get("/", None).await.status(), 200);

    let (only_busy, _) = server_with(vec![], None, vec![taken]);
    let err = only_busy.start().await.unwrap_err();
    assert!(err.contains("EADDRINUSE"), "{err}");
    assert_eq!(only_busy.status()["running"], json!(false));

    let (none, _) = server_with(vec![], None, vec![]);
    assert_eq!(none.start().await.unwrap_err(), "no free port");
}
