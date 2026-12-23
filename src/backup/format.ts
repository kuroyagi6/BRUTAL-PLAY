// The .brutalbackup container: layout, frame headers, CRC, shared types.
//
// Layout (all integers little-endian):
//
//   file header   16 bytes   "BRUTALBK" · u32 format version · u32 reserved (0)
//   frame*        each:      20-byte frame header · JSON (UTF-8) · blob bytes
//
//   frame header  u8 kind · 3 reserved bytes · u32 CRC-32 of the JSON
//                 · u32 JSON length · u32 blob-section length (low) · (high)
//
// Frame kinds, in the order they must appear:
//   H  header (exactly one, first)   { app, format, createdAt, shell, omittedKeys }
//   D  database (then its R frames)  DbSchema
//   R  rows of one store             { store, rows: [{k?, v}], blobs: BlobMeta[] }
//                                    + the blobs' bytes, back to back, in order
//   L  localStorage (at most one)    { items: [key, value][] }
//   E  end (exactly one, last)       { databases, rows, blobs, blobBytes, keys }
//
// A frame never holds more than a few MB of JSON and its blobs are separate
// bytes, so neither side ever has the whole backup in memory: export streams
// frames out, import walks frame headers and slices blobs lazily out of the file.
// Bump FORMAT_VERSION on any incompatible change; readers refuse newer formats.

export const MAGIC = 'BRUTALBK';
export const FORMAT_VERSION = 1;
export const FILE_HEADER_BYTES = 16;
export const FRAME_HEADER_BYTES = 20;
export const FILE_EXTENSION = '.brutalbackup';
export const MIME_TYPE = 'application/x-brutal-backup';

/** Writer limits per R frame. Import writes one IndexedDB transaction per frame. */
export const FRAME_LIMITS = {
  rows: 500,
  jsonBytes: 4 * 1024 * 1024,
  blobBytes: 64 * 1024 * 1024,
};
/** A reader refuses a frame whose JSON claims more than this (corrupt/hostile file). */
export const MAX_FRAME_JSON_BYTES = 256 * 1024 * 1024;

export type FrameKind = 'H' | 'D' | 'R' | 'L' | 'E';
const KINDS: FrameKind[] = ['H', 'D', 'R', 'L', 'E'];

export interface IndexSchema {
  name: string;
  keyPath: string | string[];
  unique: boolean;
  multiEntry: boolean;
}

export interface StoreSchema {
  name: string;
  /** null = out-of-line keys (the key is written next to each row). */
  keyPath: string | string[] | null;
  autoIncrement: boolean;
  indexes: IndexSchema[];
}

export interface DbSchema {
  name: string;
  version: number;
  stores: StoreSchema[];
}

export type Shell = 'electron' | 'tauri' | 'browser';

export interface BackupHeader {
  app: 'BRUTAL';
  format: number;
  createdAt: string;
  shell: Shell;
  /** localStorage keys deliberately left out (e.g. a secret). Import leaves them alone. */
  omittedKeys: string[];
}

export interface BackupEnd {
  databases: number;
  rows: number;
  blobs: number;
  blobBytes: number;
  keys: number;
}

// ─── CRC-32 (IEEE) ────────────────────────────────────────────────────────────

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

export function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

// ─── headers ──────────────────────────────────────────────────────────────────

export function encodeFileHeader(version = FORMAT_VERSION): Uint8Array {
  const b = new Uint8Array(FILE_HEADER_BYTES);
  for (let i = 0; i < MAGIC.length; i++) b[i] = MAGIC.charCodeAt(i);
  new DataView(b.buffer).setUint32(8, version, true);
  return b;
}

/** Returns the format version, or throws when the bytes aren't a BRUTAL backup. */
export function decodeFileHeader(b: Uint8Array): number {
  if (b.length < FILE_HEADER_BYTES) throw new Error('Not a BRUTAL backup (file too short)');
  for (let i = 0; i < MAGIC.length; i++) {
    if (b[i] !== MAGIC.charCodeAt(i)) throw new Error('Not a BRUTAL backup file');
  }
  return new DataView(b.buffer, b.byteOffset, b.byteLength).getUint32(8, true);
}

export interface FrameHeader {
  kind: FrameKind;
  crc: number;
  jsonLength: number;
  blobLength: number;
}

export function encodeFrameHeader(h: FrameHeader): Uint8Array {
  const b = new Uint8Array(FRAME_HEADER_BYTES);
  const v = new DataView(b.buffer);
  b[0] = h.kind.charCodeAt(0);
  v.setUint32(4, h.crc >>> 0, true);
  v.setUint32(8, h.jsonLength, true);
  v.setUint32(12, h.blobLength % 0x100000000, true);
  v.setUint32(16, Math.floor(h.blobLength / 0x100000000), true);
  return b;
}

export function decodeFrameHeader(b: Uint8Array): FrameHeader {
  if (b.length < FRAME_HEADER_BYTES) throw new Error('Backup file is truncated');
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const kind = String.fromCharCode(b[0]) as FrameKind;
  if (!KINDS.includes(kind) || b[1] || b[2] || b[3]) throw new Error('Backup file is corrupt (bad frame)');
  const hi = v.getUint32(16, true);
  if (hi >= 0x200000) throw new Error('Backup file is corrupt (bad frame length)');
  return {
    kind,
    crc: v.getUint32(4, true),
    jsonLength: v.getUint32(8, true),
    blobLength: hi * 0x100000000 + v.getUint32(12, true),
  };
}
