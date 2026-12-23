// [net] slice of electronAPI — owned by the net agent.
// Rust side: src-tauri/src/net.rs (ports electron/httpGet.cjs + icyMetadata.cjs).
//
// httpGetJson resolves to the parsed JSON body: Rust validates the server's JSON
// and hands its text to the webview as a JSON response, so key order and number
// precision match Electron's res.json(). Rejections carry the Electron messages
// ("Invalid URL", "Host not allowed: …", "Missing token for …", "HTTP 404", …),
// which lyricsFetch and useGenius match on.
// stationMetadata resolves to { title, name, homepage, favicon } or null.
import { call } from './core';

export const net = {
  httpGetJson: (url: string, opts?: { bearer?: string }) => call<unknown>('http_get_json', { url, opts: opts ?? null }),
  stationMetadata: (url: string) => call<unknown>('station_metadata', { url }),
};
