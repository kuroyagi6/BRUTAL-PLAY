// The full `window.electronAPI` surface (electron/preload.cjs), rebuilt on Tauri.
// Each slice is owned by one module/agent; this file only composes them.
import { media } from './media';
import { library } from './library';
import { net } from './net';
import { drive } from './drive';
import { remote } from './remote';
import { bus } from './bus';
import { update } from './update';
import { tags } from './tags';

export function buildTauriBridge() {
  return { ...media, ...library, ...net, ...drive, ...remote, ...bus, ...update, ...tags };
}
