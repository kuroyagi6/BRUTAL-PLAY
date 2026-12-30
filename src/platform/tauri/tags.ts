// [tags] slice of electronAPI: the tag editor's file side.
// Rust side: src-tauri/src/tags.rs (lofty). readTags resolves to every editable
// tag plus the front cover (base64); writeTags applies a three-way edit
// (missing = keep, null/"" = remove, value = set) and rejects with a plain reason.
import { call } from './core';

export const tags = {
  readTags: (path: string, withCover = false) => call<unknown>('read_tags', { path, withCover }),
  writeTags: (path: string, edit: Record<string, unknown>) => call<void>('write_tags', { path, edit }),
  /** A found cover's bytes (Apple/Deezer image CDNs only). */
  fetchCover: (url: string) => call<ArrayBuffer>('fetch_cover', { url }),
};
