// [net] slice of electronAPI — owned by the net agent.
// Rust side: src-tauri/src/net.rs
import { call } from './core';

export const net = {
  httpGetJson: (url: string, opts?: { bearer?: string }) => call<unknown>('http_get_json', { url, opts: opts ?? null }),
  stationMetadata: (url: string) => call<unknown>('station_metadata', { url }),
};
