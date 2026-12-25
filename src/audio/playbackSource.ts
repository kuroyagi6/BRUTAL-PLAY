// How a Track becomes something an <audio> element can play.
//
// Two strategies, selected by PlaybackMode:
//
//   'stream' (default) — hand the element the local-media:// URL and let the
//     media loader fetch byte ranges on demand, like a real media player.
//     Constant memory, near-instant start: a 72 MB FLAC was ready in ~90 ms.
//     The protocol handler (src-tauri/src/media/protocol.rs) answers each
//     range with at most 2 MB and strong validators, which seeking relies on.
//
//   'buffer' — read the whole native file over IPC and hand the element an
//     in-memory blob: URL. Seeks are instant, but nothing plays until the
//     whole file has been read and copied (~0.5–0.7 s for a 50–72 MB FLAC),
//     and it costs RAM proportional to file size. Kept as the fallback the
//     "Stream from disk" switch turns back on.
//
// Kept as a pure function (deps injected) so both strategies are testable
// without an <audio> element, an Electron main process, or the DOM.
import type { Track } from '../types';
import { playableUrl } from '../platform/mediaUrl';

export type PlaybackMode = 'buffer' | 'stream';

export interface PlayableSource {
  src: string;
  /** True when `src` is a blob: URL this function minted — the caller owns revoking it. */
  isObjectUrl: boolean;
}

export interface SourceDeps {
  /** The `read-audio-file` IPC bridge. Absent in a browser (non-Electron) context. */
  readAudioFile?: (nativePath: string) => Promise<ArrayBuffer>;
  createObjectURL?: (blob: Blob) => string;
}

/** A native, on-disk track served through the local-media:// protocol. */
export function isNativeTrack(track: Track): boolean {
  return track.url.startsWith('local-media:') && !!track.nativePath;
}

/**
 * Resolve the playable src for a track.
 *
 * Uploaded tracks already carry a usable blob: URL from IndexedDB and are
 * returned untouched in both modes. Native tracks fall back to streaming
 * whenever buffering isn't possible (no IPC bridge), because a src that plays
 * without seeking beats no src at all.
 */
export async function resolvePlayableSource(
  track: Track,
  mode: PlaybackMode,
  deps: SourceDeps = {}
): Promise<PlayableSource> {
  const { readAudioFile, createObjectURL = URL.createObjectURL.bind(URL) } = deps;

  if (mode === 'buffer' && isNativeTrack(track) && readAudioFile) {
    const data = await readAudioFile(track.nativePath!);
    return { src: createObjectURL(new Blob([data])), isObjectUrl: true };
  }

  return { src: playableUrl(track.url), isObjectUrl: false };
}
