//! Pure helpers for popped-out windows and link routing: the window config a
//! pop-out is built from, its `?window=<id>` URL and title, and which URLs
//! leave the app for the system browser. No live Tauri objects, so all of it is
//! unit-tested.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::path::PathBuf;
use tauri::utils::config::{Color, WebviewUrl, WindowConfig};
use url::Url;

/// Exactly the characters JavaScript's `encodeURIComponent` leaves alone.
const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub fn encode_uri_component(s: &str) -> String {
    utf8_percent_encode(s, URI_COMPONENT).to_string()
}

/// The app-relative URL a pop-out loads. Tauri joins it onto the dev server
/// (`http://localhost:3042/?window=…`) or the bundled app
/// (`http://tauri.localhost/?window=…`), the same two URLs main.cjs used.
pub fn popout_url(id: &str) -> WebviewUrl {
    WebviewUrl::App(PathBuf::from(format!("?window={}", encode_uri_component(id))))
}

/// `'BRUTAL // ' + String(id).toUpperCase()`
pub fn popout_title(id: &str) -> String {
    format!("BRUTAL // {}", id.to_uppercase())
}

pub const POPOUT_WIDTH: f64 = 520.0;
pub const POPOUT_HEIGHT: f64 = 640.0;

/// The config a pop-out window is built from: a copy of the main window's, so
/// every WebView2 environment option (browser args above all, but also the
/// data directory, https scheme, extensions…) is identical. WebView2 refuses
/// to create a webview whose environment options differ from the first one,
/// and a different scheme would also split localStorage/IndexedDB. Geometry and
/// window state are reset to what main.cjs gave its child windows.
pub fn popout_config(main: &WindowConfig, id: &str, label: &str) -> WindowConfig {
    let mut c = main.clone();
    c.label = label.to_string();
    c.create = true;
    c.url = popout_url(id);
    c.title = popout_title(id);
    c.width = POPOUT_WIDTH;
    c.height = POPOUT_HEIGHT;
    c.min_width = None;
    c.min_height = None;
    c.max_width = None;
    c.max_height = None;
    // BrowserWindow without x/y is centred.
    c.x = None;
    c.y = None;
    c.center = true;
    c.maximized = false;
    c.fullscreen = false;
    c.visible = true;
    c.focus = true;
    c.parent = None;
    c.always_on_top = false;
    c.always_on_bottom = false;
    c.skip_taskbar = false;
    c.background_color = Some(Color(0, 0, 0, 255));
    // HTML5 drag-and-drop (track drags) must reach the page, not Tauri's
    // file-drop handler.
    c.drag_drop_enabled = false;
    c
}

/// How a URL a webview wants to open should be handled.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// The app itself (dev server origin or a Tauri `*.localhost` host).
    App,
    /// An external http(s) page: hand it to the system browser.
    External,
    /// Anything else (about:, data:, blob:, mailto:, …).
    Other,
}

/// Classify a URL. `dev_origin` is the dev server URL when running in dev.
pub fn classify_link(url: &Url, dev_origin: Option<&Url>) -> LinkKind {
    if !matches!(url.scheme(), "http" | "https") {
        return LinkKind::Other;
    }
    // Tauri serves the bundle, IPC and the local-media protocol from
    // http(s)://<name>.localhost.
    if let Some(host) = url.host_str() {
        if host.ends_with(".localhost") {
            return LinkKind::App;
        }
    }
    if dev_origin.is_some_and(|d| d.origin() == url.origin()) {
        return LinkKind::App;
    }
    LinkKind::External
}

#[cfg(test)]
mod tests {
    use super::*;

    // (id, encodeURIComponent(id), title, new URL('?window='+enc, dev).href),
    // produced by running the JS in node.
    const NODE: &[(&str, &str, &str, &str)] = &[
        ("queue", "queue", "BRUTAL // QUEUE", "http://localhost:3042/?window=queue"),
        (
            "folder:C:\\Music\\Björk & Co (Live)",
            "folder%3AC%3A%5CMusic%5CBj%C3%B6rk%20%26%20Co%20(Live)",
            "BRUTAL // FOLDER:C:\\MUSIC\\BJÖRK & CO (LIVE)",
            "http://localhost:3042/?window=folder%3AC%3A%5CMusic%5CBj%C3%B6rk%20%26%20Co%20(Live)",
        ),
        ("playlist:abc-123", "playlist%3Aabc-123", "BRUTAL // PLAYLIST:ABC-123", "http://localhost:3042/?window=playlist%3Aabc-123"),
        (
            "it's *fine* ~ok! 100%",
            "it's%20*fine*%20~ok!%20100%25",
            "BRUTAL // IT'S *FINE* ~OK! 100%",
            "http://localhost:3042/?window=it%27s%20*fine*%20~ok!%20100%25",
        ),
        ("ß straße", "%C3%9F%20stra%C3%9Fe", "BRUTAL // SS STRASSE", "http://localhost:3042/?window=%C3%9F%20stra%C3%9Fe"),
        (
            "日本 音楽/x?y=z#h",
            "%E6%97%A5%E6%9C%AC%20%E9%9F%B3%E6%A5%BD%2Fx%3Fy%3Dz%23h",
            "BRUTAL // 日本 音楽/X?Y=Z#H",
            "http://localhost:3042/?window=%E6%97%A5%E6%9C%AC%20%E9%9F%B3%E6%A5%BD%2Fx%3Fy%3Dz%23h",
        ),
        ("", "", "BRUTAL // ", "http://localhost:3042/?window="),
    ];

    #[test]
    fn encoding_title_and_url_match_node() {
        let dev = Url::parse("http://localhost:3042").unwrap();
        let prod = Url::parse("http://tauri.localhost").unwrap();
        for (id, enc, title, dev_href) in NODE {
            assert_eq!(encode_uri_component(id), *enc, "encode {id:?}");
            assert_eq!(popout_title(id), *title, "title {id:?}");
            let WebviewUrl::App(path) = popout_url(id) else { panic!("app url") };
            // Tauri resolves WebviewUrl::App by `base.join(path)`.
            let rel = path.to_string_lossy().to_string();
            let joined = dev.join(&rel).unwrap();
            assert_eq!(joined.as_str(), *dev_href, "dev url {id:?}");
            // main.tsx reads it back with URLSearchParams.get('window').
            let back = joined.query_pairs().find(|(k, _)| k == "window").map(|(_, v)| v.into_owned());
            assert_eq!(back.as_deref(), Some(*id), "round trip {id:?}");
            let p = prod.join(&rel).unwrap();
            assert_eq!(p.path(), "/");
            assert_eq!(p.query(), joined.query());
        }
    }

    fn main_cfg() -> WindowConfig {
        serde_json::from_value(serde_json::json!({
            "label": "main",
            "create": false,
            "title": "BRUTAL",
            "width": 1200,
            "height": 800,
            "minWidth": 900,
            "maximized": true,
            "backgroundColor": "#000000",
            "dragDropEnabled": false,
            "additionalBrowserArgs": "--disable-features=msWebOOUI --autoplay-policy=no-user-gesture-required",
            "useHttpsScheme": true
        }))
        .unwrap()
    }

    #[test]
    fn popout_config_copies_webview_environment_and_resets_geometry() {
        let main = main_cfg();
        let c = popout_config(&main, "folder:C:\\x", "pop-1-folder_C__x");
        assert_eq!(c.additional_browser_args, main.additional_browser_args);
        assert_eq!(c.use_https_scheme, main.use_https_scheme);
        assert_eq!(c.data_directory, main.data_directory);
        assert_eq!(c.label, "pop-1-folder_C__x");
        assert!(c.create);
        assert_eq!(c.title, "BRUTAL // FOLDER:C:\\X");
        assert_eq!((c.width, c.height), (520.0, 640.0));
        assert_eq!(c.min_width, None);
        assert!(!c.maximized && !c.fullscreen && c.visible && c.focus && c.center);
        assert!(!c.drag_drop_enabled);
        assert_eq!(c.background_color, Some(Color(0, 0, 0, 255)));
        assert_eq!(c.url, popout_url("folder:C:\\x"));
    }

    #[test]
    fn real_tauri_conf_main_window_is_usable() {
        // The shipped config must keep the main window for bus::setup to build
        // (create: false) and carry the browser args pop-outs copy.
        let raw = include_str!("../../tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(raw).unwrap();
        let wins = conf["app"]["windows"].as_array().unwrap();
        let main = wins.iter().find(|w| w["label"] == "main").expect("main window in tauri.conf.json");
        assert_eq!(main["create"], serde_json::json!(false));
        let cfg: WindowConfig = serde_json::from_value(main.clone()).unwrap();
        assert!(cfg.additional_browser_args.as_deref().unwrap_or("").contains("--disable-background-timer-throttling"));
        assert!(!cfg.drag_drop_enabled);
        let pop = popout_config(&cfg, "player", "pop-1-player");
        assert_eq!(pop.additional_browser_args, cfg.additional_browser_args);
    }

    #[test]
    fn links_route_to_the_browser_only_when_external() {
        let dev = Url::parse("http://localhost:3042").unwrap();
        let u = |s: &str| Url::parse(s).unwrap();
        assert_eq!(classify_link(&u("https://www.deezer.com/artist/1"), Some(&dev)), LinkKind::External);
        assert_eq!(classify_link(&u("http://192.168.1.5:3043/"), None), LinkKind::External);
        assert_eq!(classify_link(&u("http://localhost:8080/x"), Some(&dev)), LinkKind::External);
        assert_eq!(classify_link(&u("http://localhost:3042/?window=queue"), Some(&dev)), LinkKind::App);
        assert_eq!(classify_link(&u("http://localhost:3042/"), None), LinkKind::External);
        assert_eq!(classify_link(&u("http://tauri.localhost/?window=x"), None), LinkKind::App);
        assert_eq!(classify_link(&u("https://tauri.localhost/"), None), LinkKind::App);
        assert_eq!(classify_link(&u("http://local-media.localhost/C:/a.mp3"), None), LinkKind::App);
        assert_eq!(classify_link(&u("about:blank"), Some(&dev)), LinkKind::Other);
        assert_eq!(classify_link(&u("mailto:a@b.c"), None), LinkKind::Other);
        assert_eq!(classify_link(&u("tauri://localhost/"), None), LinkKind::Other);
        // Not fooled by look-alike hosts.
        assert_eq!(classify_link(&u("https://evil.localhost.example.com/"), None), LinkKind::External);
    }
}
