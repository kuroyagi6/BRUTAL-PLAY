//! [bus] Port of the cross-window hub in electron/main.cjs: `broadcast`, the
//! PLAYER BUS relay (cached snapshot + progress merge), the visualizer stream
//! (demand + frames), the cross-window drag session, and popped-out windows
//! (open/close/list/dock). It also builds the main window, so that every
//! webview sends external http(s) links to the system browser.
//!
//! The rules live in plain structs (`state`, `popout`) with unit tests; this
//! file is only the Tauri glue. Keep the command signatures in step with
//! src/platform/tauri/bus.ts.
//!
//! Ordering: the relay commands (`player_*`, `viz_*`, `dnd_begin`/`dnd_end`)
//! are deliberately synchronous, so Tauri runs them on the main thread in the
//! order the webview sent them, as Electron's ipcMain did. Async commands run
//! concurrently on the tokio pool, and a stale snapshot (or a subscribe landing
//! after its unsubscribe) could otherwise win. Each one is a short lock plus an
//! emit.

mod popout;
mod state;

use popout::{classify_link, popout_config, LinkKind};
use state::{DragSession, OpenSlot, PlayerBus, VizDemand, VizSinks, WindowRegistry};

use serde::Serialize;
use serde_json::Value;
use std::sync::{Mutex, MutexGuard};
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody, Request};
use tauri::utils::config::WindowConfig;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{
    App, AppHandle, Emitter, Manager, Webview, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    Wry,
};
use url::Url;

/// The desktop window: the engine host, and the only target of `window:dock`.
pub const MAIN_LABEL: &str = "main";

/// A webview's visualizer frame channel (binary, see bus.ts).
type FrameSink = Channel<InvokeResponseBody>;

#[derive(Default)]
struct Hub {
    player: PlayerBus,
    viz: VizDemand,
    sinks: VizSinks<FrameSink>,
    drag: DragSession,
    windows: WindowRegistry,
}

struct Bus {
    hub: Mutex<Hub>,
    /// The main window's config. Pop-outs are built from a copy of it so their
    /// WebView2 environment (browser args etc.) is identical.
    main_config: WindowConfig,
    /// The dev server origin in dev builds (tells app links from external ones).
    dev_origin: Option<Url>,
}

impl Bus {
    fn hub(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Run `f` on the hub. None only if setup never ran.
fn with_hub<T>(app: &AppHandle, f: impl FnOnce(&mut Hub) -> T) -> Option<T> {
    let bus = app.try_state::<Bus>()?;
    let mut hub = bus.hub();
    Some(f(&mut hub))
}

/// `broadcast(channel, payload)`: every open webview. A webview that is going
/// away simply misses it (Electron's guarded `wc.send`).
fn broadcast<S: Serialize + Clone>(app: &AppHandle, event: &str, payload: S) {
    if let Err(e) = app.emit(event, payload) {
        log::warn!("[bus] broadcast {event} failed: {e}");
    }
}

fn broadcast_window_list(app: &AppHandle) {
    let ids = with_hub(app, |h| h.windows.ids()).unwrap_or_default();
    broadcast(app, "window:list", ids);
}

// ─── Setup: the main window ─────────────────────────────────────────────────

pub fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let main_config = match app.config().app.windows.iter().find(|w| w.label == MAIN_LABEL) {
        Some(c) => c.clone(),
        None => {
            log::warn!("[bus] tauri.conf.json has no `main` window; using defaults");
            WindowConfig {
                label: MAIN_LABEL.into(),
                title: "BRUTAL".into(),
                ..Default::default()
            }
        }
    };
    let dev_origin = if tauri::is_dev() { app.config().build.dev_url.clone() } else { None };
    app.manage(Bus {
        hub: Mutex::new(Hub::default()),
        main_config: main_config.clone(),
        dev_origin: dev_origin.clone(),
    });

    let handle = app.handle().clone();
    // tauri.conf.json declares the main window with `create: false` so it is
    // built here, with every option it lists, plus the link and lifecycle
    // hooks. If the config ever creates it itself, keep that window and just
    // track it (its links then stay Tauri's default: blocked).
    let main = match handle.get_webview_window(MAIN_LABEL) {
        Some(w) => {
            log::warn!("[bus] main window was created by tauri.conf.json; external links are not routed");
            w
        }
        None => hooks(WebviewWindowBuilder::from_config(&handle, &main_config)?, &handle, dev_origin)
            .build()?,
    };
    watch(&handle, &main);
    Ok(())
}

/// Hooks every BRUTAL webview gets: external links to the system browser, and
/// per-webview bus state dropped when its page (re)loads.
fn hooks<'a, M: Manager<Wry>>(
    builder: WebviewWindowBuilder<'a, Wry, M>,
    app: &AppHandle,
    dev_origin: Option<Url>,
) -> WebviewWindowBuilder<'a, Wry, M> {
    let nav_origin = dev_origin.clone();
    let page_app = app.clone();
    builder
        // A plain link click would navigate the whole app away.
        .on_navigation(move |url| match classify_link(url, nav_origin.as_ref()) {
            LinkKind::External => {
                open_in_browser(url);
                false
            }
            LinkKind::App | LinkKind::Other => true,
        })
        // `target="_blank"` / window.open. Electron opened these in a new
        // Electron window; external pages now go to the browser and nothing
        // opens inside the app.
        .on_new_window(move |url, _features| {
            if classify_link(&url, dev_origin.as_ref()) == LinkKind::External {
                open_in_browser(&url);
            }
            NewWindowResponse::Deny
        })
        // A reload starts a page with none of the old one's subscriptions or
        // frame channel (Electron kept them across a reload, which could leave
        // demand stuck on).
        .on_page_load(move |win, payload| {
            if matches!(payload.event(), PageLoadEvent::Started) {
                forget_webview(&page_app, win.label());
            }
        })
}

fn open_in_browser(url: &Url) {
    let target = url.as_str().to_string();
    let host = url.host_str().unwrap_or_default().to_string();
    // ShellExecute can take a moment; never block the UI thread on it.
    std::thread::spawn(move || {
        if let Err(e) = open::that_detached(&target) {
            log::warn!("[bus] could not open a {host} link in the browser: {e}");
        }
    });
}

/// Track a window's lifetime: when it is destroyed, drop its subscriptions
/// (so viz demand can't stick on) and, for a pop-out, broadcast `window:list`.
fn watch(app: &AppHandle, win: &WebviewWindow) {
    let app = app.clone();
    let label = win.label().to_string();
    win.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            forget_webview(&app, &label);
            if with_hub(&app, |h| h.windows.remove_label(&label)).flatten().is_some() {
                broadcast_window_list(&app);
            }
        }
    });
}

/// Drop everything a webview held: viz subscription, frame channel, and a drag
/// it started. Broadcasts only what changed.
fn forget_webview(app: &AppHandle, label: &str) {
    let Some((demand_changed, demand, drag_ended, sink)) = with_hub(app, |h| {
        let demand_changed = h.viz.drop_webview(label);
        let sink = h.sinks.drop_webview(label);
        let drag_ended = h.drag.drop_webview(label);
        (demand_changed, h.viz.active(), drag_ended, sink)
    }) else {
        return;
    };
    drop(sink); // closes the JS channel; outside the lock
    if demand_changed {
        broadcast(app, "viz:demand", demand);
    }
    if drag_ended {
        broadcast(app, "dnd:active", Value::Null);
    }
}

// ─── Player bus ─────────────────────────────────────────────────────────────

/// `player:publish`: cache the engine's full snapshot and fan it out.
#[tauri::command]
pub fn player_publish(app: AppHandle, snapshot: Option<Value>) {
    let snapshot = snapshot.unwrap_or(Value::Null);
    broadcast(&app, "player:snapshot", &snapshot);
    with_hub(&app, |h| h.player.publish(snapshot));
}

/// `player:progress`: merge the small patch into the cache and fan out only
/// the patch (the big playlist stays off this ~4x/sec path).
#[tauri::command]
pub fn player_progress(app: AppHandle, patch: Option<Value>) {
    let patch = patch.unwrap_or(Value::Null);
    if with_hub(&app, |h| h.player.merge_progress(&patch)).unwrap_or(true) {
        broadcast(&app, "player:progress", &patch);
    }
}

/// `player:command`: fan out; the engine-side hook applies it.
#[tauri::command]
pub fn player_command(app: AppHandle, cmd: Option<Value>) {
    broadcast(&app, "player:command", cmd.unwrap_or(Value::Null));
}

/// `player:request-snapshot`: the cached snapshot, or null.
#[tauri::command]
pub async fn player_request_snapshot(app: AppHandle) -> Value {
    with_hub(&app, |h| h.player.snapshot()).unwrap_or(Value::Null)
}

// ─── Visualizer stream ──────────────────────────────────────────────────────

/// `viz:subscribe` from the calling webview.
#[tauri::command]
pub fn viz_subscribe(app: AppHandle, webview: Webview) {
    let label = webview.label();
    if let Some((true, active)) = with_hub(&app, |h| (h.viz.subscribe(label), h.viz.active())) {
        broadcast(&app, "viz:demand", active);
    }
}

/// `viz:unsubscribe` from the calling webview.
#[tauri::command]
pub fn viz_unsubscribe(app: AppHandle, webview: Webview) {
    let label = webview.label();
    if let Some((true, active)) = with_hub(&app, |h| (h.viz.unsubscribe(label), h.viz.active())) {
        broadcast(&app, "viz:demand", active);
    }
}

/// Register the calling webview's frame channel (its first `onVizFrame`).
#[tauri::command]
pub fn viz_listen(app: AppHandle, webview: Webview, channel: FrameSink) {
    let id = channel.id();
    let replaced = with_hub(&app, |h| h.sinks.listen(webview.label(), id, channel));
    drop(replaced);
}

/// Drop the calling webview's frame channel `id` (its last `onVizFrame` went).
#[tauri::command]
pub fn viz_unlisten(app: AppHandle, webview: Webview, id: u32) {
    let removed = with_hub(&app, |h| h.sinks.unlisten(webview.label(), id));
    drop(removed);
}

/// `viz:frame`: the engine's packed frame as a raw request body, fanned out as
/// raw bytes to every webview listening. Also accepts a JSON byte array.
#[tauri::command]
pub fn viz_frame(app: AppHandle, request: Request<'_>) {
    let Some(frame) = frame_bytes(request.body()) else {
        return;
    };
    let sinks = with_hub(&app, |h| h.sinks.all()).unwrap_or_default();
    for sink in sinks {
        // A webview that just closed fails here; it is dropped on Destroyed.
        let _ = sink.send(InvokeResponseBody::Raw(frame.clone()));
    }
}

fn frame_bytes(body: &InvokeBody) -> Option<Vec<u8>> {
    // Uint8Array semantics for a JSON array: integers wrap modulo 256.
    let from_json = |a: &[Value]| -> Vec<u8> {
        a.iter().map(|v| v.as_i64().map(|n| n as u8).unwrap_or(0)).collect()
    };
    match body {
        InvokeBody::Raw(bytes) => Some(bytes.clone()),
        InvokeBody::Json(Value::Array(a)) => Some(from_json(a)),
        InvokeBody::Json(Value::Object(o)) => match o.get("frame") {
            Some(Value::Array(a)) => Some(from_json(a)),
            _ => None,
        },
        InvokeBody::Json(_) => None,
    }
}

// ─── Cross-window drag session ──────────────────────────────────────────────

/// `dnd:begin`: hold the dragged track id and tell every window.
#[tauri::command]
pub fn dnd_begin(app: AppHandle, webview: Webview, track_id: Option<Value>) {
    let track_id = track_id.unwrap_or(Value::Null);
    let label = webview.label();
    let active = with_hub(&app, |h| h.drag.begin(track_id, label)).unwrap_or(Value::Null);
    broadcast(&app, "dnd:active", active);
}

/// `dnd:end`.
#[tauri::command]
pub fn dnd_end(app: AppHandle) {
    with_hub(&app, |h| h.drag.end());
    broadcast(&app, "dnd:active", Value::Null);
}

/// `dnd:request`: the active drag's track id, or null.
#[tauri::command]
pub async fn dnd_request(app: AppHandle) -> Value {
    with_hub(&app, |h| h.drag.current()).unwrap_or(Value::Null)
}

// ─── Popped-out windows ─────────────────────────────────────────────────────

/// `window:open`: open `id` in its own window, or focus it if already open.
/// Async on purpose: building a webview from a synchronous command deadlocks
/// on Windows.
#[tauri::command]
pub async fn window_open(app: AppHandle, id: String) -> Result<(), String> {
    let bus = app.try_state::<Bus>().ok_or("window_open: bus not initialised")?;
    let slot = bus.hub().windows.open(&id);
    let label = match slot {
        OpenSlot::Existing(label) => {
            // Not there yet means it is still being built; that shows it.
            if let Some(w) = app.get_webview_window(&label) {
                if w.is_minimized().unwrap_or(false) {
                    let _ = w.unminimize();
                }
                let _ = w.set_focus();
            }
            return Ok(());
        }
        OpenSlot::New(label) => label,
    };
    let config = popout_config(&bus.main_config, &id, &label);
    let built = WebviewWindowBuilder::from_config(&app, &config)
        .and_then(|b| hooks(b, &app, bus.dev_origin.clone()).build());
    match built {
        Ok(win) => {
            watch(&app, &win);
            broadcast_window_list(&app);
            Ok(())
        }
        Err(e) => {
            bus.hub().windows.cancel(&label);
            Err(format!("Could not open window {id}: {e}"))
        }
    }
}

/// `window:close`.
#[tauri::command]
pub async fn window_close(app: AppHandle, id: String) {
    close_child(&app, &id);
}

/// `window:request-list`: ids currently popped out, in opening order.
#[tauri::command]
pub async fn window_request_list(app: AppHandle) -> Vec<String> {
    with_hub(&app, |h| h.windows.ids()).unwrap_or_default()
}

/// `window:dock`: tell the desktop to re-open `id` in-document, then close the
/// standalone window. Its Destroyed event broadcasts the new `window:list`.
#[tauri::command]
pub async fn window_dock(app: AppHandle, id: String) {
    if app.get_webview_window(MAIN_LABEL).is_some() {
        if let Err(e) = app.emit_to(MAIN_LABEL, "window:dock", &id) {
            log::warn!("[bus] window:dock failed: {e}");
        }
    }
    close_child(&app, &id);
}

fn close_child(app: &AppHandle, id: &str) {
    if let Some(label) = with_hub(app, |h| h.windows.label_of(id)).flatten() {
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frame_bytes_accepts_raw_and_json_bodies() {
        let raw: Vec<u8> = (0..=255).collect();
        assert_eq!(frame_bytes(&InvokeBody::Raw(raw.clone())), Some(raw));
        assert_eq!(frame_bytes(&InvokeBody::Json(json!([1, 2, 255, 256, -1]))), Some(vec![1, 2, 255, 0, 255]));
        assert_eq!(frame_bytes(&InvokeBody::Json(json!({ "frame": [9, 8] }))), Some(vec![9, 8]));
        assert_eq!(frame_bytes(&InvokeBody::Json(json!({ "frame": "x" }))), None);
        assert_eq!(frame_bytes(&InvokeBody::Json(json!(null))), None);
    }
}
