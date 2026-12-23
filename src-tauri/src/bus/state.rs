//! Pure state machines behind the bus: no Tauri types, so every rule here is
//! unit-tested directly. `bus.rs` only wires them to commands and events.
//!
//! Each struct mirrors one piece of module-level state in electron/main.cjs:
//! `playerSnapshot`, `vizSubscribers`, `dragSession` and `childWindows`. The
//! methods return whether the caller should broadcast, matching exactly when
//! main.cjs called `broadcast(...)`.

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// JavaScript truthiness of a JSON value (`if (x)` in main.cjs).
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

// ─── Player bus ─────────────────────────────────────────────────────────────

/// The fields a progress patch overwrites in the cached snapshot.
const PROGRESS_FIELDS: [&str; 4] = ["progress", "duration", "currentIndex", "isPlaying"];

/// `playerSnapshot` in main.cjs: the latest full snapshot, with progress
/// patches merged in so a window opening late still gets coherent state.
/// Snapshots and progress stay two separate channels; only the cache merges.
#[derive(Debug, Default)]
pub struct PlayerBus {
    snapshot: Value, // Null until the engine first publishes
}

impl PlayerBus {
    /// `player:publish`: replace the cache wholesale.
    pub fn publish(&mut self, snapshot: Value) {
        self.snapshot = snapshot;
    }

    /// `player:progress`: merge the patch into the cache. Returns whether to
    /// broadcast the patch. main.cjs read `patch.progress` etc. only when a
    /// snapshot was cached, so a null/absent patch threw there (no broadcast)
    /// and went straight through when nothing was cached yet.
    pub fn merge_progress(&mut self, patch: &Value) -> bool {
        if !truthy(&self.snapshot) {
            return true;
        }
        if patch.is_null() {
            return false; // `null.progress` threw in main.cjs
        }
        // `{ ...playerSnapshot, progress: patch.progress, … }`. A non-object
        // truthy cache spreads to nothing useful, so it becomes a fresh object.
        let mut merged = match std::mem::take(&mut self.snapshot) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        for key in PROGRESS_FIELDS {
            match patch.get(key) {
                Some(v) => {
                    merged.insert(key.to_string(), v.clone());
                }
                // JS stored `undefined`; reading the key back gives undefined,
                // which is what an absent key gives too.
                None => {
                    merged.remove(key);
                }
            }
        }
        self.snapshot = Value::Object(merged);
        true
    }

    /// `player:request-snapshot`: the cached snapshot, or null.
    pub fn snapshot(&self) -> Value {
        self.snapshot.clone()
    }
}

// ─── Visualizer demand ──────────────────────────────────────────────────────

/// `vizSubscribers` in main.cjs: the set of windows (here: webview labels)
/// currently watching. A set, not a count, exactly as Electron: subscribing
/// twice from one window counts once and one unsubscribe clears it.
#[derive(Debug, Default)]
pub struct VizDemand {
    subscribers: HashSet<String>,
}

impl VizDemand {
    /// `viz:subscribe`. main.cjs broadcast demand on every subscribe, changed
    /// or not, so this always asks for a broadcast.
    pub fn subscribe(&mut self, webview: &str) -> bool {
        self.subscribers.insert(webview.to_string());
        true
    }

    /// `viz:unsubscribe`. Broadcast only if the window was subscribed.
    pub fn unsubscribe(&mut self, webview: &str) -> bool {
        self.subscribers.remove(webview)
    }

    /// The window was destroyed (or its page reloaded) without unsubscribing.
    /// Dropping it here is what keeps demand from sticking on forever.
    pub fn drop_webview(&mut self, webview: &str) -> bool {
        self.subscribers.remove(webview)
    }

    /// The `viz:demand` payload: does ANY window want frames?
    pub fn active(&self) -> bool {
        !self.subscribers.is_empty()
    }
}

/// Where frames go: one sink (a Tauri channel in production) per webview that
/// has an `onVizFrame` listener. Electron broadcast frames to every window;
/// windows without a listener simply ignored them, so sending only to windows
/// that listen is the same observable behaviour.
#[derive(Debug)]
pub struct VizSinks<S> {
    sinks: HashMap<String, (u32, S)>,
}

impl<S> Default for VizSinks<S> {
    fn default() -> Self {
        Self { sinks: HashMap::new() }
    }
}

impl<S: Clone> VizSinks<S> {
    /// Register (or replace) the sink for a webview. Returns the replaced one.
    pub fn listen(&mut self, webview: &str, id: u32, sink: S) -> Option<S> {
        self.sinks.insert(webview.to_string(), (id, sink)).map(|(_, s)| s)
    }

    /// Remove a webview's sink, but only if it is still the sink `id`. Two
    /// invokes can arrive out of order, so a stale unlisten must not remove a
    /// newer listen from the same page.
    pub fn unlisten(&mut self, webview: &str, id: u32) -> Option<S> {
        match self.sinks.get(webview) {
            Some((cur, _)) if *cur == id => self.sinks.remove(webview).map(|(_, s)| s),
            _ => None,
        }
    }

    pub fn drop_webview(&mut self, webview: &str) -> Option<S> {
        self.sinks.remove(webview).map(|(_, s)| s)
    }

    /// A snapshot of every sink, so frames are sent outside the lock.
    pub fn all(&self) -> Vec<S> {
        self.sinks.values().map(|(_, s)| s.clone()).collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sinks.len()
    }
}

// ─── Cross-window drag session ──────────────────────────────────────────────

/// `dragSession` in main.cjs, plus the webview that started it.
#[derive(Debug, Default)]
pub struct DragSession {
    track_id: Value, // Null when nothing is dragging
    source: Option<String>,
}

impl DragSession {
    /// `dnd:begin`: `{ trackId: trackId || null }`. Returns the payload to
    /// broadcast as `dnd:active` (always broadcast).
    pub fn begin(&mut self, track_id: Value, source: &str) -> Value {
        self.track_id = if truthy(&track_id) { track_id } else { Value::Null };
        self.source = Some(source.to_string());
        self.track_id.clone()
    }

    /// `dnd:end` from any window. Always broadcasts `dnd:active` null.
    pub fn end(&mut self) {
        self.track_id = Value::Null;
        self.source = None;
    }

    /// `dnd:request`.
    pub fn current(&self) -> Value {
        self.track_id.clone()
    }

    /// The window that started the drag went away, so its `dragend` (and our
    /// `dnd:end`) will never come. End the session rather than leave every
    /// drop zone accepting a phantom track. Returns whether to broadcast.
    /// (Electron left it stuck; this only differs when a window dies mid-drag.)
    pub fn drop_webview(&mut self, webview: &str) -> bool {
        if self.source.as_deref() == Some(webview) {
            let was_active = !self.track_id.is_null();
            self.end();
            return was_active;
        }
        false
    }
}

// ─── Popped-out windows ─────────────────────────────────────────────────────

/// Result of asking to open a window id.
#[derive(Debug, PartialEq, Eq)]
pub enum OpenSlot {
    /// Not open: create a window with this label.
    New(String),
    /// Already open (or still being created): focus this label.
    Existing(String),
}

/// `childWindows` in main.cjs: id → window, in insertion order (a JS Map),
/// because `window:list` sends `Array.from(childWindows.keys())`.
///
/// Window ids such as `folder:C:\Music` are not valid Tauri labels, so each id
/// gets a sanitised label. A counter makes every label unique for the app's
/// lifetime, so re-opening an id can never collide with a window Tauri is still
/// tearing down.
#[derive(Debug, Default)]
pub struct WindowRegistry {
    entries: Vec<(String, String)>, // (id, label)
    next: u64,
}

/// Longest slice of the id kept in a label (labels are for logs/devtools only).
const LABEL_ID_CHARS: usize = 40;

/// A valid, unique Tauri label for a window id: `pop-<n>-<sanitised id>`.
/// Only ASCII alphanumerics, `-` and `_` survive; everything else becomes `_`.
pub fn label_for(id: &str, n: u64) -> String {
    let tail: String = id
        .chars()
        .take(LABEL_ID_CHARS)
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if tail.is_empty() {
        format!("pop-{n}")
    } else {
        format!("pop-{n}-{tail}")
    }
}

impl WindowRegistry {
    /// Reserve a label for `id`, or report the one already open. Reserving
    /// before the window is built means two quick opens of the same id create
    /// one window, as Electron's synchronous Map check did.
    pub fn open(&mut self, id: &str) -> OpenSlot {
        if let Some((_, label)) = self.entries.iter().find(|(i, _)| i == id) {
            return OpenSlot::Existing(label.clone());
        }
        self.next += 1;
        let label = label_for(id, self.next);
        self.entries.push((id.to_string(), label.clone()));
        OpenSlot::New(label)
    }

    /// Building the window failed: release the reservation.
    pub fn cancel(&mut self, label: &str) {
        self.entries.retain(|(_, l)| l != label);
    }

    /// The window with this label was destroyed. Returns its id if it was ours
    /// (the caller then broadcasts `window:list`).
    pub fn remove_label(&mut self, label: &str) -> Option<String> {
        let pos = self.entries.iter().position(|(_, l)| l == label)?;
        Some(self.entries.remove(pos).0)
    }

    pub fn label_of(&self, id: &str) -> Option<String> {
        self.entries.iter().find(|(i, _)| i == id).map(|(_, l)| l.clone())
    }

    /// The `window:list` payload, in the order the windows were opened.
    pub fn ids(&self) -> Vec<String> {
        self.entries.iter().map(|(i, _)| i.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Tauri's own rule (tauri-runtime `is_label_valid`); it panics on others.
    fn tauri_label_ok(label: &str) -> bool {
        label.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '/' | ':' | '_'))
    }

    #[test]
    fn truthiness_matches_js() {
        for v in [json!(null), json!(false), json!(0), json!(0.0), json!("")] {
            assert!(!truthy(&v), "{v} should be falsy");
        }
        for v in [json!(true), json!(1), json!(-0.5), json!("0"), json!([]), json!({})] {
            assert!(truthy(&v), "{v} should be truthy");
        }
    }

    #[test]
    fn snapshot_starts_null_and_publish_replaces_it() {
        let mut bus = PlayerBus::default();
        assert_eq!(bus.snapshot(), Value::Null);
        bus.publish(json!({ "playlist": [1, 2], "progress": 3 }));
        assert_eq!(bus.snapshot(), json!({ "playlist": [1, 2], "progress": 3 }));
        bus.publish(json!({ "playlist": [] }));
        assert_eq!(bus.snapshot(), json!({ "playlist": [] }));
    }

    // Expected values below were produced by running main.cjs's merge in node
    // on the same inputs (undefined keys dropped, as JSON shows them).
    #[test]
    fn progress_merge_matches_main_cjs() {
        let full = json!({"progress":1,"duration":2,"currentIndex":0,"isPlaying":true});

        // No snapshot cached yet: nothing to merge, still broadcast.
        let mut bus = PlayerBus::default();
        assert!(bus.merge_progress(&full));
        assert_eq!(bus.snapshot(), Value::Null);

        // Merges the four fields, keeps everything else, ignores extras.
        let mut bus = PlayerBus::default();
        bus.publish(json!({"playlist":[1],"progress":0,"duration":0,"currentIndex":-1,"isPlaying":false,"volume":1}));
        assert!(bus.merge_progress(
            &json!({"progress":12.5,"duration":200,"currentIndex":3,"isPlaying":true,"extra":9})
        ));
        assert_eq!(
            bus.snapshot(),
            json!({"playlist":[1],"progress":12.5,"duration":200,"currentIndex":3,"isPlaying":true,"volume":1})
        );

        // Fields missing from the patch become undefined (absent).
        let mut bus = PlayerBus::default();
        bus.publish(json!({"progress":5,"volume":1}));
        assert!(bus.merge_progress(&json!({"progress":7})));
        assert_eq!(bus.snapshot(), json!({"progress":7,"volume":1}));

        // A null patch threw in main.cjs: cache untouched, no broadcast.
        let mut bus = PlayerBus::default();
        bus.publish(json!({"progress":5}));
        assert!(!bus.merge_progress(&Value::Null));
        assert_eq!(bus.snapshot(), json!({"progress":5}));

        // Falsy caches are not merged into.
        for falsy in [json!(false), json!(0), json!("")] {
            let mut bus = PlayerBus::default();
            bus.publish(falsy.clone());
            assert!(bus.merge_progress(&json!({"progress":1})));
            assert_eq!(bus.snapshot(), falsy);
        }
    }

    #[test]
    fn progress_merge_keeps_publish_authoritative() {
        let mut bus = PlayerBus::default();
        bus.publish(json!({"progress":1,"playlist":["a"]}));
        bus.merge_progress(&json!({"progress":9,"duration":10,"currentIndex":0,"isPlaying":true}));
        // A later publish replaces the merged cache entirely.
        bus.publish(json!({"progress":2,"playlist":["b"]}));
        assert_eq!(bus.snapshot(), json!({"progress":2,"playlist":["b"]}));
    }

    #[test]
    fn viz_demand_is_a_set_of_windows() {
        let mut d = VizDemand::default();
        assert!(!d.active());
        assert!(d.subscribe("pop-1-player"));
        assert!(d.active());
        // Re-subscribing still broadcasts (main.cjs did) but counts once.
        assert!(d.subscribe("pop-1-player"));
        assert!(d.unsubscribe("pop-1-player"));
        assert!(!d.active());
        // Unsubscribing when not subscribed: no broadcast.
        assert!(!d.unsubscribe("pop-1-player"));
        assert!(!d.unsubscribe("never"));
    }

    #[test]
    fn viz_demand_cannot_stick_on_when_a_window_dies() {
        let mut d = VizDemand::default();
        d.subscribe("pop-1-player");
        d.subscribe("pop-2-player");
        assert!(d.drop_webview("pop-1-player"));
        assert!(d.active(), "the other window still watches");
        assert!(d.drop_webview("pop-2-player"));
        assert!(!d.active());
        assert!(!d.drop_webview("pop-2-player"), "second drop is a no-op");
        assert!(!d.drop_webview("main"));
    }

    #[test]
    fn viz_sinks_replace_and_ignore_stale_unlisten() {
        let mut s: VizSinks<&str> = VizSinks::default();
        assert_eq!(s.listen("pop-1", 10, "a"), None);
        assert_eq!(s.listen("pop-2", 20, "b"), None);
        let mut all = s.all();
        all.sort();
        assert_eq!(all, vec!["a", "b"]);
        // The page reloaded and registered a new channel: replaces the old one.
        assert_eq!(s.listen("pop-1", 11, "a2"), Some("a"));
        // The old page's unlisten lands late: must not remove the new channel.
        assert_eq!(s.unlisten("pop-1", 10), None);
        assert_eq!(s.len(), 2);
        assert_eq!(s.unlisten("pop-1", 11), Some("a2"));
        assert_eq!(s.drop_webview("pop-2"), Some("b"));
        assert_eq!(s.drop_webview("pop-2"), None);
        assert!(s.all().is_empty());
    }

    #[test]
    fn drag_session_mirrors_main_cjs() {
        let mut d = DragSession::default();
        assert_eq!(d.current(), Value::Null);
        assert_eq!(d.begin(json!("track-1"), "main"), json!("track-1"));
        assert_eq!(d.current(), json!("track-1"));
        // `trackId || null`
        assert_eq!(d.begin(json!(""), "main"), Value::Null);
        assert_eq!(d.begin(Value::Null, "main"), Value::Null);
        assert_eq!(d.begin(json!(42), "main"), json!(42));
        d.end();
        assert_eq!(d.current(), Value::Null);
    }

    #[test]
    fn drag_session_ends_when_its_source_window_dies() {
        let mut d = DragSession::default();
        d.begin(json!("t"), "pop-3-folder");
        assert!(!d.drop_webview("main"), "another window closing changes nothing");
        assert_eq!(d.current(), json!("t"));
        assert!(d.drop_webview("pop-3-folder"));
        assert_eq!(d.current(), Value::Null);
        assert!(!d.drop_webview("pop-3-folder"), "already ended: no broadcast");
    }

    #[test]
    fn labels_are_valid_unique_and_readable() {
        assert_eq!(label_for("queue", 1), "pop-1-queue");
        assert_eq!(label_for("folder:C:\\Music\\Björk", 2), "pop-2-folder_C__Music_Bj_rk");
        assert_eq!(label_for("", 3), "pop-3");
        let long = "x".repeat(500);
        assert_eq!(label_for(&long, 4).len(), "pop-4-".len() + LABEL_ID_CHARS);
        for id in ["folder:C:\\x y\\z", "日本 音楽/x?y=z#h", "playlist:abc-123", "", "main", "a\u{0}b"] {
            let l = label_for(id, 7);
            assert!(tauri_label_ok(&l), "{l:?} must be a valid Tauri label");
            assert_ne!(l, "main");
        }
    }

    #[test]
    fn registry_dedupes_keeps_order_and_releases() {
        let mut r = WindowRegistry::default();
        let OpenSlot::New(q) = r.open("queue") else { panic!("new") };
        let OpenSlot::New(f) = r.open("folder:C:\\Music") else { panic!("new") };
        let OpenSlot::New(p) = r.open("player") else { panic!("new") };
        assert_eq!(r.open("folder:C:\\Music"), OpenSlot::Existing(f.clone()));
        assert_eq!(r.ids(), vec!["queue", "folder:C:\\Music", "player"]);
        assert_eq!(r.label_of("player"), Some(p.clone()));

        assert_eq!(r.remove_label(&f), Some("folder:C:\\Music".to_string()));
        assert_eq!(r.remove_label(&f), None, "a label is only removed once");
        assert_eq!(r.remove_label("main"), None, "the desktop is not a child");
        assert_eq!(r.ids(), vec!["queue", "player"]);

        // Re-opening gets a fresh label, never the one being torn down.
        let OpenSlot::New(f2) = r.open("folder:C:\\Music") else { panic!("new") };
        assert_ne!(f2, f);
        assert_eq!(r.ids(), vec!["queue", "player", "folder:C:\\Music"]);

        // A failed build releases the reservation.
        r.cancel(&q);
        assert_eq!(r.ids(), vec!["player", "folder:C:\\Music"]);
        assert!(matches!(r.open("queue"), OpenSlot::New(_)));
    }
}
