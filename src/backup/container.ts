// Writing and reading the .brutalbackup container (layout in format.ts).
//
// Pure apart from Blob/TextEncoder, which Node also has, so the whole round
// trip is tested under `npx tsx`. The writer emits to a Sink (a file stream in
// the app, an in-memory Blob in tests and in the <a download> fallback). The
// reader works on any Blob (a File in the app) and only ever slices it: the
// scan reads frame headers + JSON and skips blob bytes, and restore hands
// IndexedDB lazy slices of the file instead of loading blobs into memory.

import {
  BlobCollector, BlobMeta, BackupFormatError, decodeValue, encodeValue, evaluateKeyPath, isValidKey,
} from './codec';
import {
  BackupEnd, BackupHeader, DbSchema, FILE_HEADER_BYTES, FORMAT_VERSION, FRAME_HEADER_BYTES, FRAME_LIMITS,
  FrameKind, MAX_FRAME_JSON_BYTES, MIME_TYPE, Shell, StoreSchema, crc32, decodeFileHeader, decodeFrameHeader,
  encodeFileHeader, encodeFrameHeader,
} from './format';

// ─── sinks ────────────────────────────────────────────────────────────────────

export interface Sink {
  write(chunk: Uint8Array | Blob): Promise<void>;
  close(): Promise<void>;
  abort(): Promise<void>;
}

/**
 * Collects the backup as one Blob made of parts. Small byte chunks are folded
 * into Blobs every few MB so the JS heap stays flat; Blob parts (IndexedDB
 * values) are only referenced, never copied into JS memory.
 */
export class BlobSink implements Sink {
  private parts: Blob[] = [];
  private pending: Uint8Array[] = [];
  private pendingBytes = 0;
  result: Blob | null = null;

  constructor(private foldAt = 8 * 1024 * 1024) {}

  private fold() {
    if (this.pending.length === 0) return;
    this.parts.push(new Blob(this.pending as BlobPart[]));
    this.pending = [];
    this.pendingBytes = 0;
  }

  async write(chunk: Uint8Array | Blob) {
    if (chunk instanceof Uint8Array) {
      this.pending.push(chunk);
      this.pendingBytes += chunk.byteLength;
      if (this.pendingBytes >= this.foldAt) this.fold();
    } else {
      this.fold();
      this.parts.push(chunk);
    }
  }

  async close() {
    this.fold();
    this.result = new Blob(this.parts, { type: MIME_TYPE });
    this.parts = [];
  }

  async abort() {
    this.parts = [];
    this.pending = [];
    this.result = null;
  }
}

/** Coalesces small writes before they reach a slow sink (each write to a file stream is an IPC hop). */
export class BufferedSink implements Sink {
  private buf: Uint8Array[] = [];
  private bytes = 0;

  constructor(private inner: Sink, private flushAt = 1024 * 1024) {}

  private async flush() {
    if (this.bytes === 0) return;
    const out = new Uint8Array(this.bytes);
    let o = 0;
    for (const b of this.buf) {
      out.set(b, o);
      o += b.byteLength;
    }
    this.buf = [];
    this.bytes = 0;
    await this.inner.write(out);
  }

  async write(chunk: Uint8Array | Blob) {
    if (chunk instanceof Uint8Array) {
      this.buf.push(chunk);
      this.bytes += chunk.byteLength;
      if (this.bytes >= this.flushAt) await this.flush();
    } else {
      await this.flush();
      await this.inner.write(chunk);
    }
  }

  async close() {
    await this.flush();
    await this.inner.close();
  }

  async abort() {
    this.buf = [];
    this.bytes = 0;
    await this.inner.abort();
  }
}

// ─── writer ───────────────────────────────────────────────────────────────────

interface PendingFrame {
  store: StoreSchema;
  rows: string[];
  jsonBytes: number;
  collector: BlobCollector;
  blobBytes: number;
}

const encoder = new TextEncoder();

export class BackupWriter {
  private db: DbSchema | null = null;
  private pending: PendingFrame | null = null;
  private tallies: BackupEnd = { databases: 0, rows: 0, blobs: 0, blobBytes: 0, keys: 0 };

  constructor(private sink: Sink, private limits = FRAME_LIMITS) {}

  private async frame(kind: FrameKind, json: string, blobs: Blob[] = [], blobLength = 0) {
    const bytes = encoder.encode(json);
    await this.sink.write(encodeFrameHeader({ kind, crc: crc32(bytes), jsonLength: bytes.length, blobLength }));
    await this.sink.write(bytes);
    for (const b of blobs) await this.sink.write(b);
  }

  async begin(h: { createdAt: string; shell: Shell; omittedKeys: string[] }) {
    const header: BackupHeader = { app: 'BRUTAL', format: FORMAT_VERSION, ...h };
    await this.sink.write(encodeFileHeader());
    await this.frame('H', JSON.stringify(header));
  }

  async database(schema: DbSchema) {
    await this.flush();
    this.db = schema;
    this.tallies.databases++;
    await this.frame('D', JSON.stringify(schema));
  }

  /** Queue one row of the current database. Pass `key` for out-of-line stores only. */
  async addRow(storeName: string, key: unknown, value: unknown) {
    if (!this.db) throw new Error('addRow before database()');
    if (this.pending && this.pending.store.name !== storeName) await this.flush();
    if (!this.pending) {
      const store = this.db.stores.find((s) => s.name === storeName);
      if (!store) throw new Error(`Unknown store ${storeName} in ${this.db.name}`);
      this.pending = { store, rows: [], jsonBytes: 0, collector: { blobs: [], metas: [] }, blobBytes: 0 };
    }
    const p = this.pending;
    const firstBlob = p.collector.blobs.length;
    const path = `${this.db.name}/${storeName}`;
    const row: Record<string, unknown> = { v: encodeValue(value, p.collector, path) };
    if (p.store.keyPath === null) row.k = encodeValue(key, null, `${path}<key>`);
    const json = JSON.stringify(row);
    p.rows.push(json);
    p.jsonBytes += json.length;
    for (let i = firstBlob; i < p.collector.metas.length; i++) p.blobBytes += p.collector.metas[i].size;
    if (
      p.rows.length >= this.limits.rows ||
      p.jsonBytes >= this.limits.jsonBytes ||
      p.blobBytes >= this.limits.blobBytes
    ) {
      await this.flush();
    }
  }

  async flush() {
    const p = this.pending;
    this.pending = null;
    if (!p || p.rows.length === 0) return;
    const json = `{"store":${JSON.stringify(p.store.name)},"rows":[${p.rows.join(',')}],"blobs":${JSON.stringify(p.collector.metas)}}`;
    this.tallies.rows += p.rows.length;
    this.tallies.blobs += p.collector.blobs.length;
    this.tallies.blobBytes += p.blobBytes;
    await this.frame('R', json, p.collector.blobs, p.blobBytes);
  }

  async settings(items: [string, string][]) {
    await this.flush();
    this.db = null;
    this.tallies.keys = items.length;
    await this.frame('L', JSON.stringify({ items }));
  }

  async end(): Promise<BackupEnd> {
    await this.flush();
    await this.frame('E', JSON.stringify(this.tallies));
    return { ...this.tallies };
  }
}

// ─── reader ───────────────────────────────────────────────────────────────────

export interface RowsFrameRef {
  store: string;
  rows: number;
  jsonOffset: number;
  jsonLength: number;
  crc: number;
  blobOffset: number;
  blobLength: number;
}

export interface ScannedDb {
  schema: DbSchema;
  frames: RowsFrameRef[];
  /** Row count per store name (stores with no rows are absent). */
  rows: Record<string, number>;
  blobBytes: number;
}

export interface ScanResult {
  header: BackupHeader;
  databases: ScannedDb[];
  settings: [string, string][];
  totals: BackupEnd;
  fileBytes: number;
}

export interface Row {
  key?: unknown;
  value: unknown;
}

const decoder = new TextDecoder('utf-8', { fatal: true });

async function readBytes(source: Blob, start: number, end: number): Promise<Uint8Array> {
  return new Uint8Array(await source.slice(start, end).arrayBuffer());
}

function parseJson(bytes: Uint8Array): unknown {
  try {
    return JSON.parse(decoder.decode(bytes));
  } catch {
    throw new BackupFormatError('Backup file is corrupt (unreadable frame)');
  }
}

const isObj = (x: unknown): x is Record<string, unknown> => !!x && typeof x === 'object' && !Array.isArray(x);
const isStr = (x: unknown): x is string => typeof x === 'string';
const isKeyPath = (x: unknown): x is string | string[] => isStr(x) || (Array.isArray(x) && x.length > 0 && x.every(isStr));
const isCount = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 0;

function checkSchema(x: unknown): DbSchema {
  const bad = () => new BackupFormatError('Backup file is corrupt (bad database description)');
  if (!isObj(x) || !isStr(x.name) || !x.name || !isCount(x.version) || x.version < 1 || !Array.isArray(x.stores)) throw bad();
  const names = new Set<string>();
  for (const s of x.stores) {
    if (!isObj(s) || !isStr(s.name) || names.has(s.name) || typeof s.autoIncrement !== 'boolean') throw bad();
    if (s.keyPath !== null && !isKeyPath(s.keyPath)) throw bad();
    if (!Array.isArray(s.indexes)) throw bad();
    for (const ix of s.indexes) {
      if (!isObj(ix) || !isStr(ix.name) || !isKeyPath(ix.keyPath) || typeof ix.unique !== 'boolean' || typeof ix.multiEntry !== 'boolean') throw bad();
    }
    names.add(s.name);
  }
  return x as unknown as DbSchema;
}

function checkMetas(x: unknown): BlobMeta[] {
  const bad = () => new BackupFormatError('Backup file is corrupt (bad blob table)');
  if (!Array.isArray(x)) throw bad();
  for (const m of x) {
    if (!isObj(m) || !isCount(m.size) || !isStr(m.type)) throw bad();
    if (m.name !== undefined && (!isStr(m.name) || typeof m.lastModified !== 'number')) throw bad();
  }
  return x as BlobMeta[];
}

/**
 * Decode one R frame's rows against its store. Validates keys exactly as
 * put() would, so a bad row is caught by the scan instead of aborting a
 * transaction halfway through a restore.
 */
function decodeRows(
  json: unknown,
  db: DbSchema,
  makeBlob: (index: number, meta: BlobMeta, kind: 'b' | 'f') => unknown,
): { store: StoreSchema; rows: Row[]; metas: BlobMeta[] } {
  const bad = (why: string) => new BackupFormatError(`Backup file is corrupt (${why})`);
  if (!isObj(json) || !isStr(json.store) || !Array.isArray(json.rows)) throw bad('bad rows frame');
  const store = db.stores.find((s) => s.name === json.store);
  if (!store) throw bad(`rows for unknown store ${json.store}`);
  const metas = checkMetas(json.blobs);
  const used = new Uint8Array(metas.length);
  const resolve = (i: number, kind: 'b' | 'f') => {
    if (i >= metas.length || used[i]) throw bad('bad blob reference');
    if ((kind === 'f') !== (metas[i].name !== undefined)) throw bad('blob kind mismatch');
    used[i] = 1;
    return makeBlob(i, metas[i], kind);
  };
  const rows: Row[] = json.rows.map((r: unknown, n: number) => {
    if (!isObj(r) || !('v' in r)) throw bad('bad row');
    const path = `${db.name}/${store.name}#${n}`;
    const value = decodeValue(r.v, resolve, path);
    if (store.keyPath === null) {
      if (!('k' in r)) throw bad(`missing key in ${path}`);
      const key = decodeValue(r.k, null, `${path}<key>`);
      if (!isValidKey(key)) throw bad(`invalid key in ${path}`);
      return { key, value };
    }
    if ('k' in r) throw bad(`unexpected key in ${path}`);
    const inline = evaluateKeyPath(value, store.keyPath);
    const generated = inline === undefined && store.autoIncrement && !Array.isArray(store.keyPath);
    if (!generated && !isValidKey(inline)) throw bad(`invalid inline key in ${path}`);
    return { value };
  });
  if (used.some((u) => !u)) throw bad('unreferenced blob');
  return { store, rows, metas };
}

/**
 * Validate a whole backup without writing anything: structure, CRCs, frame
 * order, schemas, every row and key, blob accounting, and the end marker's
 * totals. Reads frame headers and JSON only; blob bytes are skipped.
 * Throws a readable Error on the first problem.
 */
export async function scanBackup(
  source: Blob,
  onProgress?: (done: number, total: number) => void,
): Promise<ScanResult> {
  const size = source.size;
  const version = decodeFileHeader(await readBytes(source, 0, FILE_HEADER_BYTES));
  if (version > FORMAT_VERSION) {
    throw new Error(`This backup was made by a newer BRUTAL (format ${version}). Update the app, then import it.`);
  }
  if (version < 1) throw new BackupFormatError('Backup file is corrupt (bad format version)');

  let header: BackupHeader | null = null;
  let end: BackupEnd | null = null;
  let settings: [string, string][] | null = null;
  const databases: ScannedDb[] = [];
  let current: ScannedDb | null = null;
  const tallies: BackupEnd = { databases: 0, rows: 0, blobs: 0, blobBytes: 0, keys: 0 };
  let offset = FILE_HEADER_BYTES;
  const truncated = () => new BackupFormatError('Backup file is truncated (it may not have finished saving)');

  while (!end) {
    if (offset + FRAME_HEADER_BYTES > size) throw truncated();
    const fh = decodeFrameHeader(await readBytes(source, offset, offset + FRAME_HEADER_BYTES));
    if (fh.jsonLength > MAX_FRAME_JSON_BYTES) throw new BackupFormatError('Backup file is corrupt (frame too large)');
    const jsonOffset = offset + FRAME_HEADER_BYTES;
    const blobOffset = jsonOffset + fh.jsonLength;
    const next = blobOffset + fh.blobLength;
    if (next > size) throw truncated();
    const bytes = await readBytes(source, jsonOffset, blobOffset);
    if (crc32(bytes) !== fh.crc) throw new BackupFormatError('Backup file is corrupt (checksum mismatch)');
    const json = parseJson(bytes);
    if (fh.kind !== 'R' && fh.blobLength !== 0) throw new BackupFormatError('Backup file is corrupt (unexpected data)');
    if (!header && fh.kind !== 'H') throw new BackupFormatError('Backup file is corrupt (missing header)');

    switch (fh.kind) {
      case 'H': {
        if (header) throw new BackupFormatError('Backup file is corrupt (two headers)');
        const h = json as Record<string, unknown>;
        if (!isObj(h) || h.app !== 'BRUTAL' || h.format !== version || !isStr(h.createdAt)
          || !['electron', 'tauri', 'browser'].includes(h.shell as string)
          || !Array.isArray(h.omittedKeys) || !h.omittedKeys.every(isStr)) {
          throw new BackupFormatError('Backup file is corrupt (bad header)');
        }
        header = h as unknown as BackupHeader;
        break;
      }
      case 'D': {
        if (settings) throw new BackupFormatError('Backup file is corrupt (frame order)');
        const schema = checkSchema(json);
        if (databases.some((d) => d.schema.name === schema.name)) {
          throw new BackupFormatError(`Backup file is corrupt (database ${schema.name} twice)`);
        }
        current = { schema, frames: [], rows: {}, blobBytes: 0 };
        databases.push(current);
        tallies.databases++;
        break;
      }
      case 'R': {
        if (!current || settings) throw new BackupFormatError('Backup file is corrupt (frame order)');
        const { store, rows, metas } = decodeRows(json, current.schema, (_i, m) => ({ size: m.size, type: m.type }));
        const blobBytes = metas.reduce((a, m) => a + m.size, 0);
        if (blobBytes !== fh.blobLength) throw new BackupFormatError('Backup file is corrupt (blob sizes)');
        current.frames.push({
          store: store.name, rows: rows.length, jsonOffset, jsonLength: fh.jsonLength, crc: fh.crc,
          blobOffset, blobLength: fh.blobLength,
        });
        current.rows[store.name] = (current.rows[store.name] ?? 0) + rows.length;
        current.blobBytes += blobBytes;
        tallies.rows += rows.length;
        tallies.blobs += metas.length;
        tallies.blobBytes += blobBytes;
        break;
      }
      case 'L': {
        if (settings) throw new BackupFormatError('Backup file is corrupt (two settings frames)');
        const items = isObj(json) ? json.items : null;
        if (!Array.isArray(items) || !items.every((e) => Array.isArray(e) && e.length === 2 && isStr(e[0]) && isStr(e[1]))) {
          throw new BackupFormatError('Backup file is corrupt (bad settings)');
        }
        settings = items as [string, string][];
        tallies.keys = settings.length;
        current = null;
        break;
      }
      case 'E': {
        const e = json as Record<string, unknown>;
        const keys: (keyof BackupEnd)[] = ['databases', 'rows', 'blobs', 'blobBytes', 'keys'];
        if (!isObj(e) || keys.some((k) => e[k] !== tallies[k])) {
          throw new BackupFormatError('Backup file is corrupt (totals do not match)');
        }
        end = { ...tallies };
        break;
      }
    }
    offset = next;
    onProgress?.(offset, size);
  }
  if (offset !== size) throw new BackupFormatError('Backup file is corrupt (data after the end marker)');
  return { header: header!, databases, settings: settings ?? [], totals: end, fileBytes: size };
}

/**
 * Read one scanned R frame back for restore. Blobs come back as lazy slices of
 * the backup file (Files where the original was a File), so IndexedDB copies
 * them straight from disk. The CRC is re-checked in case the file changed
 * after the scan.
 */
export async function readRowsFrame(source: Blob, db: DbSchema, ref: RowsFrameRef): Promise<Row[]> {
  const bytes = await readBytes(source, ref.jsonOffset, ref.jsonOffset + ref.jsonLength);
  if (crc32(bytes) !== ref.crc) throw new Error('The backup file changed while it was being imported');
  const json = parseJson(bytes) as { blobs?: unknown };
  const metas = checkMetas(json.blobs);
  const starts: number[] = [];
  let at = ref.blobOffset;
  for (const m of metas) {
    starts.push(at);
    at += m.size;
  }
  const { rows } = decodeRows(json, db, (i, m, kind) => {
    const slice = source.slice(starts[i], starts[i] + m.size, m.type);
    return kind === 'f' ? new File([slice], m.name!, { type: m.type, lastModified: m.lastModified }) : slice;
  });
  return rows;
}
