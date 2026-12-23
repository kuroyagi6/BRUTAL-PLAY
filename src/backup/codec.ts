// Tagged-JSON encoding for IndexedDB values (the structured-clone subset).
//
// JSON alone loses what IndexedDB keeps: `undefined` properties, NaN/Infinity/-0,
// Dates, Maps/Sets, binary, and above all Blobs/Files (covers, thumbnails,
// wallpapers, uploaded audio). Anything JSON can't say is written as an object
// with the reserved key `$$`. A real object that happens to own a `$$` key is
// escaped as { $$: 'o', v: … }, so decoding is unambiguous.
//
// Blobs never enter the JSON. The encoder collects them (in order) and leaves an
// index; the container writes their bytes after the JSON and the decoder asks a
// resolver for blob #i, which on import is a lazy slice of the backup file. So a
// 200 MB FLAC upload costs no JS heap in either direction.
//
// Pure: no DOM, no IndexedDB. Runs under `npx tsx` (Node has Blob and File).
// Known deviation from structured clone: two references to the same object are
// written twice (cycles throw). Nothing the app stores shares references.

export const TAG = '$$';

export class BackupFormatError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'BackupFormatError';
  }
}

/** What the container needs to know about a blob to rebuild it on import. */
export interface BlobMeta {
  size: number;
  type: string;
  /** Present only for File values (uploaded audio keeps its File identity). */
  name?: string;
  lastModified?: number;
}

/** Collects blobs met while encoding one frame. Null when blobs aren't allowed (keys). */
export interface BlobCollector {
  blobs: Blob[];
  metas: BlobMeta[];
}

const hasFile = typeof File !== 'undefined';

const TYPED_ARRAYS: Record<string, { new (buf: ArrayBuffer): ArrayBufferView; BYTES_PER_ELEMENT: number }> = {
  Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
  Float32Array, Float64Array, BigInt64Array, BigUint64Array,
};

// ─── base64 (chunked, so a large buffer can't blow the argument stack) ───────

export function bytesToBase64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000) as unknown as number[]);
  }
  return btoa(s);
}

export function base64ToBytes(b64: string): Uint8Array {
  let bin: string;
  try {
    bin = atob(b64);
  } catch {
    throw new BackupFormatError('Bad base64 in backup');
  }
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

// ─── numbers ──────────────────────────────────────────────────────────────────

function encodeNumber(n: number): unknown {
  if (Number.isNaN(n)) return { [TAG]: 'n', v: 'NaN' };
  if (n === Infinity) return { [TAG]: 'n', v: 'Infinity' };
  if (n === -Infinity) return { [TAG]: 'n', v: '-Infinity' };
  if (Object.is(n, -0)) return { [TAG]: 'n', v: '-0' };
  return n;
}

const SPECIAL_NUMBERS: Record<string, number> = { NaN: NaN, Infinity: Infinity, '-Infinity': -Infinity, '-0': -0 };

// ─── encode ───────────────────────────────────────────────────────────────────

/**
 * Turn a structured-clone value into JSON-safe data. `blobs` receives every Blob
 * and File in encounter order; pass null where blobs are illegal (IDB keys).
 */
export function encodeValue(value: unknown, blobs: BlobCollector | null, path = '$'): unknown {
  return enc(value, blobs, path, new Set());
}

function enc(value: unknown, blobs: BlobCollector | null, path: string, stack: Set<object>): unknown {
  switch (typeof value) {
    case 'undefined':
      return { [TAG]: 'u' };
    case 'boolean':
    case 'string':
      return value;
    case 'number':
      return encodeNumber(value);
    case 'bigint':
      return { [TAG]: 'bi', v: value.toString() };
    case 'symbol':
    case 'function':
      throw new Error(`Cannot back up a ${typeof value} at ${path}`);
  }
  if (value === null) return null;
  const obj = value as object;
  if (stack.has(obj)) throw new Error(`Cannot back up a circular reference at ${path}`);

  if (typeof Blob !== 'undefined' && obj instanceof Blob) {
    if (!blobs) throw new Error(`A Blob is not allowed at ${path}`);
    const isFile = hasFile && obj instanceof File;
    const meta: BlobMeta = { size: obj.size, type: obj.type };
    if (isFile) {
      meta.name = (obj as File).name;
      meta.lastModified = (obj as File).lastModified;
    }
    blobs.blobs.push(obj);
    blobs.metas.push(meta);
    return { [TAG]: isFile ? 'f' : 'b', i: blobs.blobs.length - 1 };
  }
  if (obj instanceof Date) return { [TAG]: 'd', v: encodeNumber(obj.getTime()) };
  if (obj instanceof RegExp) return { [TAG]: 're', s: obj.source, f: obj.flags };
  if (obj instanceof ArrayBuffer) return { [TAG]: 'ab', v: bytesToBase64(new Uint8Array(obj)) };
  if (ArrayBuffer.isView(obj)) {
    const bytes = new Uint8Array(obj.buffer, obj.byteOffset, obj.byteLength);
    const c = obj instanceof DataView ? 'DataView' : obj.constructor.name;
    if (c !== 'DataView' && !TYPED_ARRAYS[c]) throw new Error(`Cannot back up a ${c} at ${path}`);
    return { [TAG]: 'ta', c, v: bytesToBase64(bytes) };
  }

  stack.add(obj);
  try {
    if (Array.isArray(obj)) {
      const out = new Array(obj.length);
      for (let i = 0; i < obj.length; i++) out[i] = enc(obj[i], blobs, `${path}[${i}]`, stack);
      return out;
    }
    if (obj instanceof Map) {
      const entries: unknown[] = [];
      let i = 0;
      for (const [k, v] of obj) {
        entries.push([enc(k, blobs, `${path}<key ${i}>`, stack), enc(v, blobs, `${path}<${i}>`, stack)]);
        i++;
      }
      return { [TAG]: 'm', v: entries };
    }
    if (obj instanceof Set) {
      const items: unknown[] = [];
      let i = 0;
      for (const v of obj) items.push(enc(v, blobs, `${path}<${i++}>`, stack));
      return { [TAG]: 's', v: items };
    }
    if (obj instanceof Boolean || obj instanceof Number || obj instanceof String || obj instanceof Error) {
      throw new Error(`Cannot back up a ${obj.constructor.name} object at ${path}`);
    }
    // Plain object (IndexedDB hands back plain objects for anything else).
    const out: Record<string, unknown> = {};
    for (const k of Object.keys(obj)) {
      out[k] = enc((obj as Record<string, unknown>)[k], blobs, `${path}.${k}`, stack);
    }
    return Object.prototype.hasOwnProperty.call(out, TAG) ? { [TAG]: 'o', v: out } : out;
  } finally {
    stack.delete(obj);
  }
}

// ─── decode ───────────────────────────────────────────────────────────────────

/** Hands back blob #i of the current frame (a slice of the backup file on import). */
export type BlobResolver = (index: number, kind: 'b' | 'f') => unknown;

export function decodeValue(data: unknown, resolve: BlobResolver | null, path = '$'): unknown {
  if (data === null || typeof data === 'boolean' || typeof data === 'string') return data;
  if (typeof data === 'number') {
    if (!Number.isFinite(data)) throw new BackupFormatError(`Bad number at ${path}`);
    return data;
  }
  if (Array.isArray(data)) return data.map((v, i) => decodeValue(v, resolve, `${path}[${i}]`));
  if (typeof data !== 'object') throw new BackupFormatError(`Unexpected ${typeof data} at ${path}`);

  const o = data as Record<string, unknown>;
  if (!Object.prototype.hasOwnProperty.call(o, TAG)) {
    const out: Record<string, unknown> = {};
    for (const k of Object.keys(o)) out[k] = decodeValue(o[k], resolve, `${path}.${k}`);
    return out;
  }

  const bad = (what: string) => new BackupFormatError(`Bad ${what} at ${path}`);
  switch (o[TAG]) {
    case 'u':
      return undefined;
    case 'n': {
      const v = o.v;
      if (typeof v !== 'string' || !(v in SPECIAL_NUMBERS)) throw bad('special number');
      return SPECIAL_NUMBERS[v];
    }
    case 'bi':
      if (typeof o.v !== 'string' || !/^-?\d+$/.test(o.v)) throw bad('bigint');
      return BigInt(o.v);
    case 'd': {
      const t = decodeValue(o.v, null, `${path}.v`);
      if (typeof t !== 'number') throw bad('date');
      return new Date(t);
    }
    case 're':
      if (typeof o.s !== 'string' || typeof o.f !== 'string') throw bad('regexp');
      try {
        return new RegExp(o.s, o.f);
      } catch {
        throw bad('regexp');
      }
    case 'ab':
      if (typeof o.v !== 'string') throw bad('binary');
      return base64ToBytes(o.v).buffer;
    case 'ta': {
      if (typeof o.v !== 'string' || typeof o.c !== 'string') throw bad('typed array');
      const buf = base64ToBytes(o.v).buffer as ArrayBuffer;
      if (o.c === 'DataView') return new DataView(buf);
      const C = TYPED_ARRAYS[o.c];
      if (!C || buf.byteLength % C.BYTES_PER_ELEMENT !== 0) throw bad('typed array');
      return new C(buf);
    }
    case 'm': {
      if (!Array.isArray(o.v)) throw bad('map');
      const m = new Map();
      o.v.forEach((e, i) => {
        if (!Array.isArray(e) || e.length !== 2) throw bad('map entry');
        m.set(decodeValue(e[0], resolve, `${path}<key ${i}>`), decodeValue(e[1], resolve, `${path}<${i}>`));
      });
      return m;
    }
    case 's': {
      if (!Array.isArray(o.v)) throw bad('set');
      return new Set(o.v.map((v, i) => decodeValue(v, resolve, `${path}<${i}>`)));
    }
    case 'b':
    case 'f': {
      if (!resolve) throw bad('blob (not allowed here)');
      if (typeof o.i !== 'number' || !Number.isInteger(o.i) || o.i < 0) throw bad('blob index');
      return resolve(o.i, o[TAG] as 'b' | 'f');
    }
    case 'o': {
      if (!o.v || typeof o.v !== 'object' || Array.isArray(o.v)) throw bad('escaped object');
      const inner = o.v as Record<string, unknown>;
      const out: Record<string, unknown> = {};
      for (const k of Object.keys(inner)) out[k] = decodeValue(inner[k], resolve, `${path}.${k}`);
      return out;
    }
    default:
      throw bad(`tag ${JSON.stringify(o[TAG])}`);
  }
}

// ─── IndexedDB keys ───────────────────────────────────────────────────────────

/** True when `k` is a valid IndexedDB key (what put() would accept). */
export function isValidKey(k: unknown, depth = 0): boolean {
  if (typeof k === 'number') return !Number.isNaN(k);
  if (typeof k === 'string') return true;
  if (k instanceof Date) return !Number.isNaN(k.getTime());
  if (k instanceof ArrayBuffer || ArrayBuffer.isView(k)) return true;
  if (Array.isArray(k)) return depth < 32 && k.every((x) => isValidKey(x, depth + 1));
  return false;
}

/** Evaluate an inline key path the way IndexedDB does; undefined when it doesn't resolve. */
export function evaluateKeyPath(value: unknown, keyPath: string | string[]): unknown {
  if (Array.isArray(keyPath)) {
    const parts = keyPath.map((p) => evaluateKeyPath(value, p));
    return parts.some((p) => p === undefined) ? undefined : parts;
  }
  if (keyPath === '') return value;
  let cur: unknown = value;
  for (const seg of keyPath.split('.')) {
    if (cur === null || typeof cur !== 'object') return undefined;
    if (typeof Blob !== 'undefined' && cur instanceof Blob) {
      if (seg === 'size' || seg === 'type') cur = (cur as Blob)[seg];
      else return undefined;
      continue;
    }
    if (!Object.prototype.hasOwnProperty.call(cur, seg)) {
      if (Array.isArray(cur) && seg === 'length') {
        cur = cur.length;
        continue;
      }
      return undefined;
    }
    cur = (cur as Record<string, unknown>)[seg];
  }
  return cur;
}
