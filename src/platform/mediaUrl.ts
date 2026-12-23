// Stored tracks carry `local-media:///C:/Music/x.flac` URLs (persisted in
// IndexedDB by the Electron build). WebView2 can't load custom schemes
// directly, so Tauri serves the scheme at http://local-media.localhost/…
// Every place that hands a local-media URL to the platform (an <audio>/<video>
// src, a fetch, an <img>) should pass it through playableUrl(). Identity in
// Electron and in the browser. Owned by the media agent.
import { isTauri } from './tauri/core';

export function playableUrl(url: string): string {
  if (!url || !url.startsWith('local-media:') || !isTauri()) return url;
  return 'http://local-media.localhost/' + url.replace(/^local-media:\/*/, '');
}
