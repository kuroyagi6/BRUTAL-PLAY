//! Port of electron/folderWatcher.cjs `createFolderWatcher`: one recursive
//! watcher per root, keyed case-insensitively without trailing slashes. Each
//! change restarts that root's 1.5 s quiet timer; when it fires, the root's
//! full audio list goes to `on_files`. A watcher error closes the root (a
//! later set_folders re-opens it).
//!
//! The timer is one sleeping thread per burst, not one per event: events only
//! bump a timestamp, so a large copy can't flood the process with timers.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::walk;

pub const DEBOUNCE: Duration = Duration::from_millis(1500);

pub type OnFiles = Arc<dyn Fn(&str, Vec<String>) + Send + Sync>;

/// `p.replace(/[\\/]+$/, '').toLowerCase()`
pub fn key(p: &str) -> String {
    p.trim_end_matches(['\\', '/']).to_lowercase()
}

struct Timer {
    last: Mutex<Instant>,
    armed: AtomicBool,
    cancelled: AtomicBool,
}

impl Timer {
    fn last(&self) -> Instant {
        *self.last.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Entry {
    root: String,
    generation: u64,
    timer: Arc<Timer>,
    watcher: RecommendedWatcher,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<String, Entry>,
    next_generation: u64,
}

#[derive(Clone)]
pub struct FolderWatcher {
    inner: Arc<Mutex<Inner>>,
    on_files: OnFiles,
    debounce: Duration,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FolderWatcher {
    pub fn new(on_files: OnFiles) -> Self {
        Self::with_debounce(on_files, DEBOUNCE)
    }

    pub fn with_debounce(on_files: OnFiles, debounce: Duration) -> Self {
        FolderWatcher { inner: Arc::new(Mutex::new(Inner::default())), on_files, debounce }
    }

    /// setFolders: keep string, non-empty roots; close what's no longer
    /// wanted; open what's new. Returns nothing, like the JS.
    pub fn set_folders(&self, roots: &[String]) {
        let mut wanted: Vec<(String, String)> = Vec::new();
        for r in roots {
            if r.is_empty() {
                continue;
            }
            let k = key(r);
            // Map#set: a later duplicate key replaces the value in place.
            match wanted.iter_mut().find(|(wk, _)| *wk == k) {
                Some(slot) => slot.1 = r.clone(),
                None => wanted.push((k, r.clone())),
            }
        }
        let mut dropped = Vec::new();
        {
            let mut g = lock(&self.inner);
            let stale: Vec<String> =
                g.entries.keys().filter(|k| !wanted.iter().any(|(wk, _)| wk == *k)).cloned().collect();
            for k in stale {
                if let Some(e) = g.entries.remove(&k) {
                    e.timer.cancelled.store(true, Ordering::SeqCst);
                    dropped.push(e.watcher);
                }
            }
        }
        drop(dropped);
        for (k, root) in wanted {
            if lock(&self.inner).entries.contains_key(&k) {
                continue;
            }
            let generation = {
                let mut g = lock(&self.inner);
                g.next_generation += 1;
                g.next_generation
            };
            if let Some(entry) = self.open(&root, generation) {
                lock(&self.inner).entries.insert(k, entry);
            }
        }
    }

    pub fn close_all(&self) {
        let entries: Vec<Entry> = lock(&self.inner).entries.drain().map(|(_, e)| e).collect();
        for e in &entries {
            e.timer.cancelled.store(true, Ordering::SeqCst);
        }
        drop(entries);
    }

    /// The roots currently watched.
    #[cfg(test)]
    pub fn roots(&self) -> Vec<String> {
        lock(&self.inner).entries.values().map(|e| e.root.clone()).collect()
    }

    fn open(&self, root: &str, generation: u64) -> Option<Entry> {
        let timer = Arc::new(Timer {
            last: Mutex::new(Instant::now()),
            armed: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });
        let t = timer.clone();
        let this = self.clone();
        let root_s = root.to_string();
        let handler = move |res: notify::Result<notify::Event>| match res {
            Ok(ev) => {
                if matches!(ev.kind, EventKind::Access(_)) {
                    return; // fs.watch doesn't report reads
                }
                this.schedule_scan(&root_s, &t);
            }
            Err(_) => {
                // 'error' → close(root). Never drop a watcher on its own
                // callback thread: hand the close to another thread.
                let this = this.clone();
                let k = key(&root_s);
                std::thread::spawn(move || this.close_if(&k, generation));
            }
        };
        let mut watcher = match notify::recommended_watcher(handler) {
            Ok(w) => w,
            Err(e) => {
                log::warn!("Could not watch folder {root}: {e}");
                return None;
            }
        };
        if let Err(e) = watcher.watch(Path::new(root), RecursiveMode::Recursive) {
            log::warn!("Could not watch folder {root}: {e}");
            return None;
        }
        Some(Entry { root: root.to_string(), generation, timer, watcher })
    }

    fn close_if(&self, k: &str, generation: u64) {
        let removed = {
            let mut g = lock(&self.inner);
            if g.entries.get(k).is_some_and(|e| e.generation == generation) {
                g.entries.remove(k)
            } else {
                None
            }
        };
        if let Some(e) = removed {
            e.timer.cancelled.store(true, Ordering::SeqCst);
            log::info!("[library] watcher error, stopped watching {}", e.root);
            drop(e);
        }
    }

    /// scheduleScan: restart the quiet timer; one thread waits out a burst.
    fn schedule_scan(&self, root: &str, t: &Arc<Timer>) {
        *t.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        if t.armed.swap(true, Ordering::SeqCst) {
            return;
        }
        let t = t.clone();
        let root = root.to_string();
        let on_files = self.on_files.clone();
        let debounce = self.debounce;
        std::thread::spawn(move || {
            loop {
                if t.cancelled.load(Ordering::SeqCst) {
                    return;
                }
                let due = t.last() + debounce;
                let now = Instant::now();
                if now < due {
                    std::thread::sleep(due - now);
                    continue;
                }
                t.armed.store(false, Ordering::SeqCst);
                // An event that slipped in after the check restarts the wait.
                if t.last() + debounce > Instant::now() && !t.armed.swap(true, Ordering::SeqCst) {
                    continue;
                }
                break;
            }
            if t.cancelled.load(Ordering::SeqCst) {
                return;
            }
            // The root may be gone (drive unplugged): the walk just finds nothing.
            let files = walk::collect_audio_files(std::slice::from_ref(&root));
            if !t.cancelled.load(Ordering::SeqCst) {
                on_files(&root, files);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn key_strips_trailing_separators_and_case() {
        assert_eq!(key("C:\\Music\\\\"), "c:\\music");
        assert_eq!(key("C:/Music/"), "c:/music");
        assert_eq!(key("\\"), "");
    }

    fn watcher(debounce_ms: u64) -> (FolderWatcher, mpsc::Receiver<(String, Vec<String>)>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let on: OnFiles = Arc::new(move |root: &str, files: Vec<String>| {
            let _ = tx.lock().unwrap().send((root.to_string(), files));
        });
        (FolderWatcher::with_debounce(on, Duration::from_millis(debounce_ms)), rx)
    }

    #[test]
    fn burst_of_changes_scans_once_after_quiet() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_string_lossy().into_owned();
        let (w, rx) = watcher(400);
        w.set_folders(std::slice::from_ref(&root));
        assert_eq!(w.roots(), vec![root.clone()]);
        for i in 0..20 {
            std::fs::write(tmp.path().join(format!("t{i}.mp3")), b"x").unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        let (r, files) = rx.recv_timeout(Duration::from_secs(10)).expect("one scan");
        assert_eq!(r, root);
        assert_eq!(files.len(), 20);
        // No second scan for the same burst.
        assert!(rx.recv_timeout(Duration::from_millis(1200)).is_err());
        w.close_all();
        assert!(w.roots().is_empty());
    }

    #[test]
    fn set_folders_replaces_the_set_and_close_cancels_pending_scans() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let ra = a.path().to_string_lossy().into_owned();
        let rb = b.path().to_string_lossy().into_owned();
        let (w, rx) = watcher(300);
        w.set_folders(&[ra.clone(), format!("{}\\", ra.to_uppercase()), String::new()]);
        assert_eq!(w.roots().len(), 1, "same key is one watcher");
        std::fs::write(a.path().join("x.mp3"), b"x").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        // Replacing the set closes `a` before its timer fires.
        w.set_folders(std::slice::from_ref(&rb));
        assert_eq!(w.roots(), vec![rb.clone()]);
        assert!(rx.recv_timeout(Duration::from_millis(900)).is_err());
        std::fs::write(b.path().join("y.flac"), b"x").unwrap();
        let (r, files) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(r, rb);
        assert_eq!(files.len(), 1);
        w.close_all();
    }

    #[test]
    fn missing_root_is_skipped() {
        let (w, _rx) = watcher(100);
        w.set_folders(&["Z:\\no\\such\\folder".to_string()]);
        assert!(w.roots().is_empty());
    }
}
