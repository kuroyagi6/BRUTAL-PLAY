// Stored tracks carry `local-media:///C:/Music/x.flac` URLs (persisted in
// IndexedDB by the Electron build, and always rebuilt from the raw native path,
// never percent-encoded). WebView2 can't load custom schemes directly, so Tauri
// serves the scheme at http://local-media.localhost/… (src-tauri/src/media/).
// Every place that hands a local-media URL to the platform (an <audio>/<video>
// src, a fetch, an <img>) passes it through playableUrl(). Identity in Electron
// and in the browser. Owned by the media agent.
//
// Self-contained on purpose (no @tauri-apps import): playbackSource.ts uses it
// and its test runs under plain node.

type TauriInternals = { convertFileSrc?: (filePath: string, protocol?: string) => string };

function tauriInternals(): TauriInternals | null {
  if (typeof window === 'undefined') return null;
  return ((window as any).__TAURI_INTERNALS__ as TauriInternals | undefined) ?? null;
}

export function playableUrl(url: string): string {
  if (!url || !url.startsWith('local-media:')) return url;
  const internals = tauriInternals();
  if (!internals) return url;

  // What Electron's `new URL(url).pathname` covered: everything after the
  // (always empty) authority. Taken raw rather than URL-parsed, so a `#`, `?`
  // or `%` in a file name is part of the path instead of cutting it short.
  const path = url.replace(/^local-media:(\/\/[^/]*)?/, '');
  // One leading slash goes; Rust's decoder puts it back, so it sees exactly
  // the pathname Electron decoded (`/C:/Music/x.flac`, `///server/share/x`).
  const rest = path.startsWith('/') ? path.slice(1) : path;
  try {
    // A lone surrogate would make encodeURIComponent throw.
    const safe: string = (rest as any).toWellFormed?.() ?? rest;
    // Tauri's own helper: encodeURIComponent(path) on the right base for this
    // platform and scheme (http vs https://local-media.localhost on Windows).
    if (typeof internals.convertFileSrc === 'function') {
      return internals.convertFileSrc(safe, 'local-media');
    }
    return `http://local-media.localhost/${encodeURIComponent(safe)}`;
  } catch {
    return url;
  }
}
