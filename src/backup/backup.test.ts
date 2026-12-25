// Run with: npx tsx src/backup/backup.test.ts
//
// Covers the pure layers (value codec, container writer/reader, settings keys)
// and the full export → inspect → restore flow against an in-memory fake of
// DatabaseAccess. The IndexedDB adapter itself (idbAccess.ts) needs a real
// IndexedDB (or the fake-indexeddb dev dependency) and is checked in the app.
// The last block is a tripwire over the source tree: every database the app
// opens must be in the registry at the same version, and every localStorage key
// must carry the `brutal-` prefix the backup relies on.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BackupFormatError, decodeValue, encodeValue, evaluateKeyPath, isValidKey, type BlobCollector } from './codec';
import { BackupWriter, BlobSink, BufferedSink, readRowsFrame, scanBackup, type Row, type Sink } from './container';
import {
  FILE_HEADER_BYTES, FORMAT_VERSION, FRAME_HEADER_BYTES, crc32, decodeFrameHeader, encodeFileHeader, encodeFrameHeader,
  type DbSchema, type StoreSchema,
} from './format';
import { exportBackup, inspectBackup, restoreBackup, type DatabaseAccess, type DbConnection } from './backupJob';
import { KNOWN_DATABASES } from './registry';
import { HINT_DONE_KEY, SECRET_KEYS, collectSettings, restoreSettings, type StorageLike } from './settingsKeys';

let pass = 0;
let fail = 0;
function check(name: string, ok: boolean, detail = '') {
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}${ok || !detail ? '' : `  ${detail}`}`);
  ok ? pass++ : fail++;
}
async function rejects(name: string, fn: () => Promise<unknown>, match: RegExp) {
  try {
    await fn();
    check(name, false, 'did not throw');
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    check(name, match.test(msg), `threw "${msg}"`);
  }
}
function throwsSync(name: string, fn: () => unknown, match: RegExp) {
  try {
    fn();
    check(name, false, 'did not throw');
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    check(name, match.test(msg), `threw "${msg}"`);
  }
}

// ─── deep equality that understands structured-clone types ───────────────────

async function same(a: unknown, b: unknown, path = '$'): Promise<string | null> {
  if (typeof a !== typeof b) return `${path}: type ${typeof a} vs ${typeof b}`;
  if (typeof a !== 'object' || a === null || b === null) {
    return Object.is(a, b) ? null : `${path}: ${String(a)} vs ${String(b)}`;
  }
  if (a instanceof Blob) {
    if (!(b instanceof Blob)) return `${path}: blob vs non-blob`;
    if ((a instanceof File) !== (b instanceof File)) return `${path}: File-ness differs`;
    if (a instanceof File && b instanceof File && (a.name !== b.name || a.lastModified !== b.lastModified)) {
      return `${path}: file name/lastModified differ`;
    }
    if (a.type !== b.type || a.size !== b.size) return `${path}: blob type/size ${a.type}/${a.size} vs ${b.type}/${b.size}`;
    const [x, y] = [new Uint8Array(await a.arrayBuffer()), new Uint8Array(await b.arrayBuffer())];
    return x.every((v, i) => v === y[i]) ? null : `${path}: blob bytes differ`;
  }
  if (a instanceof Date) return b instanceof Date && Object.is(a.getTime(), b.getTime()) ? null : `${path}: date`;
  if (a instanceof RegExp) return b instanceof RegExp && a.source === b.source && a.flags === b.flags ? null : `${path}: regexp`;
  if (a instanceof ArrayBuffer || ArrayBuffer.isView(a)) {
    if (a.constructor !== (b as object).constructor) return `${path}: binary type`;
    const bytes = (v: ArrayBuffer | ArrayBufferView) =>
      v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    const [x, y] = [bytes(a), bytes(b as ArrayBuffer)];
    return x.length === y.length && x.every((v, i) => v === y[i]) ? null : `${path}: binary bytes`;
  }
  if (a instanceof Map) {
    if (!(b instanceof Map) || a.size !== b.size) return `${path}: map`;
    const [ea, eb] = [[...a], [...b]];
    for (let i = 0; i < ea.length; i++) {
      const d = (await same(ea[i][0], eb[i][0], `${path}<k${i}>`)) ?? (await same(ea[i][1], eb[i][1], `${path}<${i}>`));
      if (d) return d;
    }
    return null;
  }
  if (a instanceof Set) {
    if (!(b instanceof Set)) return `${path}: set`;
    return same([...a], [...b], `${path}<set>`);
  }
  if (Array.isArray(a) !== Array.isArray(b)) return `${path}: array vs object`;
  const ka = Object.keys(a as object);
  const kb = Object.keys(b as object);
  if (ka.length !== kb.length || ka.some((k) => !kb.includes(k))) return `${path}: keys [${ka}] vs [${kb}]`;
  for (const k of ka) {
    const d = await same((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k], `${path}.${k}`);
    if (d) return d;
  }
  return null;
}

const bytes = (n: number, seed: number) => {
  const u = new Uint8Array(n);
  for (let i = 0; i < n; i++) u[i] = (i * 31 + seed) & 0xff;
  return u;
};

// ─── 1. value codec ───────────────────────────────────────────────────────────

{
  const cover = new Blob([bytes(3000, 1)], { type: 'image/jpeg' });
  const upload = new File([bytes(5000, 2)], 'song.flac', { type: 'audio/flac', lastModified: 1700000000000 });
  const weird = {
    id: 't1', undef: undefined, nul: null, t: true, s: 'текст ♪', n: 42.5, nan: NaN, inf: Infinity, ninf: -Infinity,
    negz: -0, big: 12345678901234567890n, when: new Date(1_700_000_000_000), bad: new Date(NaN), re: /a+b/gi,
    map: new Map<unknown, unknown>([['k', 1], [2, { deep: [1, undefined, 3] }]]), set: new Set(['x', 'y']),
    ab: bytes(17, 3).buffer, u8: bytes(9, 4), f32: new Float32Array([1.5, -2.25]), dv: new DataView(bytes(4, 5).buffer),
    tagged: { $$: 'b', i: 0, note: 'a real object that owns the reserved key' },
    nested: [[], {}, [cover]], blob: cover, file: upload, holes: [1, , 3],
  };
  const collector: BlobCollector = { blobs: [], metas: [] };
  const enc = encodeValue(weird, collector);
  const viaJson = JSON.parse(JSON.stringify(enc));
  check('codec: blobs collected in order', collector.blobs.length === 3 && collector.blobs[0] === cover && collector.blobs[2] === upload);
  check('codec: File meta keeps name + lastModified', collector.metas[2].name === 'song.flac' && collector.metas[2].lastModified === 1700000000000);
  check('codec: Blob meta has no name', collector.metas[0].name === undefined && collector.metas[0].type === 'image/jpeg');
  const dec = decodeValue(viaJson, (i) => collector.blobs[i]);
  const expected = { ...weird, holes: [1, undefined, 3] };
  const diff = await same(expected, dec);
  check('codec: structured-clone value survives JSON exactly', diff === null, diff ?? '');
  check('codec: undefined property is kept as a property', Object.prototype.hasOwnProperty.call(dec, 'undef'));
  check('codec: -0 stays -0', Object.is((dec as { negz: number }).negz, -0));

  throwsSync('codec: function refused', () => encodeValue({ f: () => 1 }, null), /function/);
  throwsSync('codec: symbol refused', () => encodeValue(Symbol('x'), null), /symbol/);
  const cyc: Record<string, unknown> = {};
  cyc.self = cyc;
  throwsSync('codec: cycle refused', () => encodeValue(cyc, null), /circular/);
  throwsSync('codec: blob in a key refused', () => encodeValue(['a', cover], null), /Blob is not allowed/);
  throwsSync('codec: unknown tag refused', () => decodeValue({ $$: 'zz' }, null), /Bad tag/);
  throwsSync('codec: blob ref where none allowed', () => decodeValue({ $$: 'b', i: 0 }, null), /blob/);
  throwsSync('codec: bad typed array length', () => decodeValue({ $$: 'ta', c: 'Float64Array', v: 'AAAA' }, null), /typed array/);
  throwsSync('codec: bad base64', () => decodeValue({ $$: 'ab', v: '!!!' }, null), /base64/);
  check('codec: decode errors are BackupFormatError', (() => {
    try { decodeValue({ $$: 'n', v: 'nope' }, null); return false; } catch (e) { return e instanceof BackupFormatError; }
  })());
  // 100 KB of binary: base64 is chunked, no argument-stack blow-up.
  const bigBin = bytes(100_000, 7);
  const back = decodeValue(JSON.parse(JSON.stringify(encodeValue(bigBin, null))), null) as Uint8Array;
  check('codec: large binary round-trips', back.length === bigBin.length && back.every((v, i) => v === bigBin[i]));
}

// ─── 2. keys ──────────────────────────────────────────────────────────────────

check('key: string/number/date/array/binary valid',
  ['a', 1, new Date(5), ['a', [2]], new Uint8Array(2), new ArrayBuffer(1)].every((k) => isValidKey(k)));
check('key: NaN / bad date / object / undefined / bool invalid',
  [NaN, new Date(NaN), {}, undefined, true, null, [undefined]].every((k) => !isValidKey(k)));
check('keyPath: simple', evaluateKeyPath({ id: 'x' }, 'id') === 'x');
check('keyPath: dotted', evaluateKeyPath({ a: { b: 3 } }, 'a.b') === 3);
check('keyPath: array', JSON.stringify(evaluateKeyPath({ a: 1, b: 'z' }, ['a', 'b'])) === '[1,"z"]');
check('keyPath: missing → undefined', evaluateKeyPath({ a: 1 }, 'b') === undefined);

// ─── 3. container round trip ─────────────────────────────────────────────────

const TRACKS: StoreSchema = { name: 'tracks', keyPath: 'id', autoIncrement: false, indexes: [{ name: 'coverHash', keyPath: 'coverHash', unique: false, multiEntry: false }] };
const COVERS: StoreSchema = { name: 'covers', keyPath: null, autoIncrement: false, indexes: [] };
const LIB: DbSchema = { name: 'brutal-player-db', version: 6, stores: [TRACKS, COVERS] };

async function writeSample(limits?: { rows: number; jsonBytes: number; blobBytes: number }, rowsN = 10) {
  const sink = new BlobSink(1024); // tiny fold threshold: exercises folding
  const w = new BackupWriter(sink, limits);
  await w.begin({ createdAt: '2026-12-23T10:00:00.000Z', shell: 'electron', omittedKeys: [] });
  await w.database(LIB);
  const tracks: unknown[] = [];
  for (let i = 0; i < rowsN; i++) {
    const t = { id: `t${i}`, name: `Song ${i}`, coverHash: `h${i % 3}`, blob: i % 4 === 0 ? new File([bytes(700 + i, i)], `s${i}.mp3`, { type: 'audio/mpeg', lastModified: i }) : undefined };
    tracks.push(t);
    await w.addRow('tracks', undefined, t);
  }
  const covers = [0, 1, 2].map((i) => ({ key: `h${i}`, value: new Blob([bytes(1500 + i * 10, 40 + i)], { type: 'image/png' }) }));
  for (const c of covers) await w.addRow('covers', c.key, c.value);
  await w.settings([['brutal-volume', '0.8']]);
  const totals = await w.end();
  await sink.close();
  return { file: sink.result!, tracks, covers, totals };
}

{
  const { file, tracks, covers, totals } = await writeSample();
  const scan = await scanBackup(file);
  check('container: header read back', scan.header.shell === 'electron' && scan.header.format === FORMAT_VERSION);
  check('container: totals match', scan.totals.rows === 13 && totals.rows === 13 && scan.totals.blobs === 6 && scan.totals.keys === 1);
  check('container: per-store counts', scan.databases[0].rows.tracks === 10 && scan.databases[0].rows.covers === 3);
  check('container: settings read back', JSON.stringify(scan.settings) === '[["brutal-volume","0.8"]]');
  const db = scan.databases[0];
  const got: Row[] = [];
  for (const ref of db.frames) got.push(...(await readRowsFrame(file, db.schema, ref)));
  const d1 = await same(tracks, got.slice(0, 10).map((r) => r.value));
  check('container: inline-key rows + File blobs round-trip', d1 === null, d1 ?? '');
  const d2 = await same(covers, got.slice(10).map((r) => ({ key: r.key, value: r.value })));
  check('container: out-of-line keys + Blob values round-trip', d2 === null, d2 ?? '');
  check('container: inline rows carry no key', got.slice(0, 10).every((r) => !('key' in r)));
}

{
  // Frame limits: rows, JSON bytes, blob bytes each force a new frame.
  const byRows = await scanBackup((await writeSample({ rows: 3, jsonBytes: 1e9, blobBytes: 1e12 })).file);
  check('limits: rows cap splits frames (10 tracks → 4 frames + 1 covers)', byRows.databases[0].frames.length === 5);
  check('limits: every frame within the row cap', byRows.databases[0].frames.every((f) => f.rows <= 3));
  const byBlob = await scanBackup((await writeSample({ rows: 1000, jsonBytes: 1e9, blobBytes: 1000 })).file);
  check('limits: blob-byte cap splits frames', byBlob.databases[0].frames.filter((f) => f.store === 'covers').length === 3);
  const byJson = await scanBackup((await writeSample({ rows: 1000, jsonBytes: 200, blobBytes: 1e12 })).file);
  check('limits: JSON-byte cap bounds frame size', byJson.databases[0].frames.every((f) => f.jsonLength < 200 + 400));
  // A store switch always flushes: no frame mixes stores.
  check('limits: frames never mix stores', byRows.databases[0].frames.every((f) => f.store === 'tracks' || f.store === 'covers'));
}

{
  // BufferedSink coalesces small writes but passes Blobs through in order.
  const parts: (Uint8Array | Blob)[] = [];
  const inner: Sink = { write: async (c) => void parts.push(c), close: async () => {}, abort: async () => {} };
  const b = new BufferedSink(inner, 10);
  await b.write(new Uint8Array([1, 2, 3]));
  await b.write(new Uint8Array([4, 5]));
  await b.write(new Blob([new Uint8Array([9])]));
  await b.write(new Uint8Array([6]));
  await b.close();
  check('sink: buffered writes coalesce and keep order',
    parts.length === 3 && (parts[0] as Uint8Array).join() === '1,2,3,4,5' && parts[1] instanceof Blob && (parts[2] as Uint8Array).join() === '6');
}

// ─── 4. corrupt / foreign / future files are refused before anything is written ──

{
  const { file } = await writeSample();
  const raw = new Uint8Array(await file.arrayBuffer());
  const mk = (u: Uint8Array) => new Blob([u]);
  await rejects('reject: truncated by one byte', () => scanBackup(mk(raw.slice(0, raw.length - 1))), /truncated/);
  await rejects('reject: cut mid-file', () => scanBackup(mk(raw.slice(0, Math.floor(raw.length / 2)))), /truncated|corrupt/);
  await rejects('reject: not a backup', () => scanBackup(mk(new TextEncoder().encode('hello world, definitely not a backup'))), /Not a BRUTAL backup/);
  await rejects('reject: empty file', () => scanBackup(mk(new Uint8Array(0))), /too short/);
  const flipped = raw.slice();
  flipped[FILE_HEADER_BYTES + FRAME_HEADER_BYTES + 5] ^= 0x20; // inside the header frame's JSON
  await rejects('reject: flipped byte → checksum', () => scanBackup(mk(flipped)), /checksum/);
  const future = raw.slice();
  future.set(encodeFileHeader(FORMAT_VERSION + 1).subarray(0, FILE_HEADER_BYTES), 0);
  await rejects('reject: newer format version', () => scanBackup(mk(future)), /newer BRUTAL/);
  const trailing = new Uint8Array(raw.length + 3);
  trailing.set(raw);
  await rejects('reject: data after end marker', () => scanBackup(mk(trailing)), /after the end/);

  // Hand-built frames for structural errors.
  const frame = (kind: 'H' | 'D' | 'R' | 'L' | 'E', obj: unknown, blob = new Uint8Array(0)) => {
    const j = new TextEncoder().encode(JSON.stringify(obj));
    return [encodeFrameHeader({ kind, crc: crc32(j), jsonLength: j.length, blobLength: blob.length }), j, blob];
  };
  const H = frame('H', { app: 'BRUTAL', format: 1, createdAt: 'x', shell: 'tauri', omittedKeys: [] });
  const build = (...frames: Uint8Array[][]) => new Blob([encodeFileHeader(), ...frames.flat()] as BlobPart[]);
  const E = (t: object) => frame('E', { databases: 0, rows: 0, blobs: 0, blobBytes: 0, keys: 0, ...t });
  check('build: minimal valid file scans', (await scanBackup(build(H, E({})))).totals.rows === 0);
  await rejects('reject: no end marker', () => scanBackup(build(H)), /truncated/);
  await rejects('reject: missing header', () => scanBackup(build(E({}))), /missing header/);
  await rejects('reject: rows before a database', () => scanBackup(build(H, frame('R', { store: 'tracks', rows: [], blobs: [] }), E({}))), /frame order/);
  const D = frame('D', LIB);
  await rejects('reject: rows for unknown store', () => scanBackup(build(H, D, frame('R', { store: 'nope', rows: [], blobs: [] }), E({ databases: 1 }))), /unknown store/);
  await rejects('reject: inline row without a key', () => scanBackup(build(H, D, frame('R', { store: 'tracks', rows: [{ v: { name: 'x' } }], blobs: [] }), E({ databases: 1, rows: 1 }))), /invalid inline key/);
  await rejects('reject: out-of-line row without a key', () => scanBackup(build(H, D, frame('R', { store: 'covers', rows: [{ v: 1 }], blobs: [] }), E({ databases: 1, rows: 1 }))), /missing key/);
  await rejects('reject: blob sizes disagree with section', () => scanBackup(build(H, D, frame('R', { store: 'covers', rows: [{ k: 'a', v: { $$: 'b', i: 0 } }], blobs: [{ size: 5, type: '' }] }, new Uint8Array(4)), E({ databases: 1, rows: 1, blobs: 1, blobBytes: 5 }))), /blob sizes/);
  await rejects('reject: blob referenced twice', () => scanBackup(build(H, D, frame('R', { store: 'covers', rows: [{ k: 'a', v: [{ $$: 'b', i: 0 }, { $$: 'b', i: 0 }] }], blobs: [{ size: 1, type: '' }] }, new Uint8Array(1)), E({ databases: 1, rows: 1, blobs: 1, blobBytes: 1 }))), /bad blob reference/);
  await rejects('reject: unreferenced blob', () => scanBackup(build(H, D, frame('R', { store: 'covers', rows: [{ k: 'a', v: 1 }], blobs: [{ size: 1, type: '' }] }, new Uint8Array(1)), E({ databases: 1, rows: 1, blobs: 1, blobBytes: 1 }))), /unreferenced blob/);
  await rejects('reject: totals disagree', () => scanBackup(build(H, E({ rows: 9 }))), /totals/);
  await rejects('reject: same database twice', () => scanBackup(build(H, D, D, E({ databases: 2 }))), /twice/);
  await rejects('reject: bad settings', () => scanBackup(build(H, frame('L', { items: [['a', 1]] }), E({}))), /bad settings/);
  check('frame header: blob length above 4 GB round-trips',
    decodeFrameHeader(encodeFrameHeader({ kind: 'R', crc: 1, jsonLength: 2, blobLength: 6_000_000_000 })).blobLength === 6_000_000_000);

  // The file changing between scan and restore is caught too.
  const scan = await scanBackup(file);
  const changed = raw.slice();
  const ref = scan.databases[0].frames[0];
  changed[ref.jsonOffset + 3] ^= 1;
  await rejects('reject: file changed after the scan', () => readRowsFrame(mk(changed), scan.databases[0].schema, ref), /changed/);
}

// ─── 5. settings keys ─────────────────────────────────────────────────────────

const canon = (o: Record<string, string>) => JSON.stringify(Object.keys(o).sort().map((k) => [k, o[k]]));

class FakeStorage implements StorageLike {
  m = new Map<string, string>();
  failOn: string | null = null;
  constructor(init: Record<string, string> = {}) {
    for (const [k, v] of Object.entries(init)) this.m.set(k, v);
  }
  get length() { return this.m.size; }
  key(i: number) { return [...this.m.keys()][i] ?? null; }
  getItem(k: string) { return this.m.get(k) ?? null; }
  setItem(k: string, v: string) {
    if (k === this.failOn) throw new Error('QuotaExceededError');
    this.m.set(k, v);
  }
  removeItem(k: string) { this.m.delete(k); }
  dump() { return canon(Object.fromEntries(this.m)); }
}

{
  const src = new FakeStorage({
    'brutal-volume': '0.5', 'brutal-eq': '[1,2]', 'brutal-geniusToken': 'SECRET', [HINT_DONE_KEY]: '1', 'other-lib': 'x',
  });
  const plain = collectSettings(src, { includeSecrets: false });
  check('settings: only brutal- keys, sorted', JSON.stringify(plain.items.map(([k]) => k)) === '["brutal-eq","brutal-volume"]');
  check('settings: token omitted by default and listed', JSON.stringify(plain.omitted) === '["brutal-geniusToken"]');
  check('settings: secret list is the Genius token + YouTube key', JSON.stringify(SECRET_KEYS) === '["brutal-geniusToken","brutal-youtubeApiKey"]');
  const withToken = collectSettings(src, { includeSecrets: true });
  check('settings: token included when asked', withToken.items.some(([k, v]) => k === 'brutal-geniusToken' && v === 'SECRET') && withToken.omitted.length === 0);
  check('settings: hint flag never exported', !withToken.items.some(([k]) => k === HINT_DONE_KEY));

  const dst = new FakeStorage({ 'brutal-volume': '1', 'brutal-zoom': '1.25', 'brutal-geniusToken': 'MINE', [HINT_DONE_KEY]: '1', 'other-lib': 'y' });
  restoreSettings(dst, plain.items, plain.omitted);
  check('settings: restore replaces brutal- keys, keeps omitted + local-only + foreign',
    dst.dump() === canon({ 'brutal-eq': '[1,2]', 'brutal-geniusToken': 'MINE', 'brutal-volume': '0.5', [HINT_DONE_KEY]: '1', 'other-lib': 'y' }));
  const dst2 = new FakeStorage({ 'brutal-geniusToken': 'MINE' });
  restoreSettings(dst2, withToken.items, withToken.omitted);
  check('settings: token restored when the backup carries it', dst2.getItem('brutal-geniusToken') === 'SECRET');
  const dst3 = new FakeStorage({ 'brutal-volume': '1', 'brutal-theme': '"dark"' });
  dst3.failOn = 'brutal-eq'; // a key the target didn't have: the realistic quota failure
  throwsSync('settings: write failure throws', () => restoreSettings(dst3, plain.items, []), /Quota/);
  check('settings: write failure rolls back', dst3.dump() === canon({ 'brutal-theme': '"dark"', 'brutal-volume': '1' }));
}

// ─── 6. export → inspect → restore against a fake database layer ─────────────

const keyRank = (k: unknown) => (typeof k === 'number' ? 0 : k instanceof Date ? 1 : typeof k === 'string' ? 2 : 3);
const cmpKeys = (a: unknown, b: unknown) =>
  keyRank(a) - keyRank(b) || (String(a) < String(b) ? -1 : String(a) > String(b) ? 1 : 0) ||
  (typeof a === 'number' && typeof b === 'number' ? a - b : 0);

interface FakeStore { schema: StoreSchema; rows: { key: unknown; value: unknown }[] }
interface FakeDb { name: string; version: number; stores: Map<string, FakeStore> }

class FakeAccess implements DatabaseAccess {
  dbs = new Map<string, FakeDb>();
  owners = new Map<string, DbSchema>();
  putCalls = 0;
  failOnPut = -1;
  opened = 0;
  constructor(owners: DbSchema[]) {
    for (const s of owners) this.owners.set(s.name, s);
  }
  create(schema: DbSchema) {
    const db: FakeDb = { name: schema.name, version: schema.version, stores: new Map() };
    for (const s of schema.stores) db.stores.set(s.name, { schema: structuredClone(s), rows: [] });
    this.dbs.set(schema.name, db);
    return db;
  }
  seed(name: string, store: string, value: unknown, key?: unknown) {
    const st = this.dbs.get(name)!.stores.get(store)!;
    const k = st.schema.keyPath === null ? key : evaluateKeyPath(value, st.schema.keyPath);
    st.rows = st.rows.filter((r) => cmpKeys(r.key, k) !== 0);
    st.rows.push({ key: k, value });
    st.rows.sort((a, b) => cmpKeys(a.key, b.key));
  }
  async listForExport() { return [...this.dbs.keys()]; }
  async openExisting(name: string): Promise<DbConnection | null> {
    const db = this.dbs.get(name);
    if (!db) return null;
    this.opened++;
    const self = this;
    return {
      schema: { name: db.name, version: db.version, stores: [...db.stores.values()].map((s) => structuredClone(s.schema)) },
      async count(store) { return db.stores.get(store)!.rows.length; },
      async readPage(store, after, limit) {
        const rows = db.stores.get(store)!.rows.filter((r) => !after || cmpKeys(r.key, after.key) > 0);
        return rows.slice(0, limit).map((r) => ({ ...r }));
      },
      async clearAll() { for (const s of db.stores.values()) s.rows = []; },
      async put(store, rows) {
        if (self.putCalls++ === self.failOnPut) throw new Error('QuotaExceededError');
        for (const r of rows) self.seed(name, store, r.value, r.key);
      },
      close() { self.opened--; },
    };
  }
  async openForRestore(name: string) {
    const owner = this.owners.get(name);
    if (owner && !this.dbs.has(name)) this.create(owner);
    return this.openExisting(name);
  }
  knownNames() { return [...this.owners.keys()]; }
  async storageQuota() { return null; }
}

const APP_SCHEMAS: DbSchema[] = [
  {
    name: 'brutal-player-db', version: 6, stores: [
      TRACKS,
      { name: 'playlists', keyPath: 'id', autoIncrement: false, indexes: [] },
      COVERS,
      { name: 'wires', keyPath: null, autoIncrement: false, indexes: [] },
      { name: 'artists', keyPath: 'key', autoIncrement: false, indexes: [] },
      { name: 'meanings', keyPath: 'key', autoIncrement: false, indexes: [] },
    ],
  },
  { name: 'brutal-player-videos-db', version: 1, stores: [{ name: 'videos', keyPath: 'id', autoIncrement: false, indexes: [] }] },
  { name: 'brutal-thumbs', version: 1, stores: [{ name: 'thumbs', keyPath: null, autoIncrement: false, indexes: [] }] },
  { name: 'brutal-player-wallpaper', version: 1, stores: [{ name: 'images', keyPath: null, autoIncrement: false, indexes: [] }] },
];

function populatedSource() {
  const a = new FakeAccess(APP_SCHEMAS);
  for (const s of APP_SCHEMAS) a.create(s);
  for (let i = 0; i < 23; i++) {
    a.seed('brutal-player-db', 'tracks', {
      id: `track-${String(i).padStart(3, '0')}`, name: `Song ${i}`, artist: 'A', album: 'B', nativePath: `C:\\Music\\${i}.flac`,
      size: 0, coverHash: `h${i % 4}`, coverBlob: undefined, duration: 180.5 + i, explicit: i % 5 === 0 ? true : undefined,
      lyrics: i === 3 ? 'line one\nline two' : undefined,
      // Browser uploads keep the audio itself in the row.
      blob: i === 7 ? new File([bytes(40_000, 9)], 'upload.mp3', { type: 'audio/mpeg', lastModified: 123 }) : undefined,
    });
  }
  for (let i = 0; i < 4; i++) a.seed('brutal-player-db', 'covers', new Blob([bytes(2000 + i, i)], { type: 'image/jpeg' }), `h${i}`);
  a.seed('brutal-player-db', 'playlists', { id: 'p1', name: 'Mix', trackIds: ['track-001', 'track-002'], createdAt: 1 });
  a.seed('brutal-player-db', 'wires', [{ from: { kind: 'folder', id: 'C:\\Music' }, to: { kind: 'playlist', id: 'p1' }, type: 'continuous' }], 'graph');
  a.seed('brutal-player-db', 'artists', { key: 'a', name: 'A', image: 'https://x/y.jpg', fetchedAt: 5 });
  a.seed('brutal-player-db', 'meanings', { key: 'a|song 1', referents: [{ fragment: 'x', body: 'y' }], fetchedAt: 6 });
  a.seed('brutal-player-videos-db', 'videos', { id: 'v1', name: 'clip', nativePath: 'C:\\V\\clip.mp4', duration: 12, width: 1920, height: 1080, size: 1e9 });
  for (let i = 0; i < 5; i++) a.seed('brutal-thumbs', 'thumbs', new Blob([bytes(300 + i, 70 + i)], { type: 'image/webp' }), `track-00${i}`);
  a.seed('brutal-player-wallpaper', 'images', new Blob([bytes(9000, 99)], { type: 'image/png' }), 'wp_abc');
  a.seed('brutal-player-wallpaper', 'images', new Blob([bytes(100, 98)], { type: 'image/png' }), 'custom');
  return a;
}

async function dbsEqual(x: FakeAccess, y: FakeAccess, names: string[]): Promise<string | null> {
  for (const n of names) {
    const [a, b] = [x.dbs.get(n), y.dbs.get(n)];
    if (!a || !b) return `${n}: missing`;
    for (const [sn, st] of a.stores) {
      const d = await same(st.rows, b.stores.get(sn)?.rows ?? [], `${n}/${sn}`);
      if (d) return d;
    }
  }
  return null;
}

async function exportFrom(access: FakeAccess, storage: StorageLike, pageSize = 4, includeSecrets = false) {
  const sink = new BlobSink();
  const progress: number[] = [];
  const totals = await exportBackup({
    access, storage, sink, includeSecrets, shell: 'electron', now: new Date('2026-12-23T00:00:00Z'), pageSize,
    onProgress: (p) => progress.push(p.done),
  });
  return { file: sink.result!, totals, progress };
}

{
  const source = populatedSource();
  const srcStorage = new FakeStorage({ 'brutal-volume': '0.3', 'brutal-wallpaper': '{"kind":"image","imageId":"wp_abc"}', 'brutal-geniusToken': 'T' });
  const { file, totals, progress } = await exportFrom(source, srcStorage);
  check('job: export counts every row', totals.rows === 23 + 4 + 1 + 1 + 1 + 1 + 1 + 5 + 2, `rows=${totals.rows}`);
  check('job: export progress reaches the total', progress[progress.length - 1] === totals.rows);
  check('job: export closes its connections', source.opened === 0);

  // Target: the Tauri profile, but not empty, to prove replace semantics.
  const target = new FakeAccess(APP_SCHEMAS);
  target.create(APP_SCHEMAS[0]);
  target.seed('brutal-player-db', 'tracks', { id: 'zzz-stale', name: 'old' });
  target.seed('brutal-player-db', 'playlists', { id: 'stale', name: 'old' });
  const dstStorage = new FakeStorage({ 'brutal-volume': '1', 'brutal-stale': 'x', 'brutal-geniusToken': 'KEEP' });

  const plan = await inspectBackup(file, target);
  check('job: inspect writes no rows', target.dbs.get('brutal-player-db')!.stores.get('tracks')!.rows.length === 1);
  check('job: inspect summary lists tracks', plan.summary.some((s) => s.label === 'TRACKS' && s.count === 23));
  check('job: inspect summary lists thumbnails + wallpapers',
    plan.summary.some((s) => s.label === 'THUMBNAILS' && s.count === 5) && plan.summary.some((s) => s.label === 'WALLPAPERS' && s.count === 2));
  check('job: inspect closes its connections', target.opened === 0);

  const result = await restoreBackup(plan, target, dstStorage);
  const names = APP_SCHEMAS.map((s) => s.name);
  const diff = await dbsEqual(source, target, names);
  check('job: every database restored exactly (stale rows gone)', diff === null, diff ?? '');
  check('job: restore reports rows + keys', result.rows === totals.rows && result.keys === 2);
  check('job: settings replaced, omitted token kept',
    dstStorage.dump() === canon({ 'brutal-geniusToken': 'KEEP', 'brutal-volume': '0.3', 'brutal-wallpaper': '{"kind":"image","imageId":"wp_abc"}' }));
  check('job: restore closes its connections', target.opened === 0);
  const upload = (target.dbs.get('brutal-player-db')!.stores.get('tracks')!.rows.find((r) => r.key === 'track-007')!.value as { blob: File }).blob;
  check('job: uploaded audio comes back as a File', upload instanceof File && upload.name === 'upload.mp3' && upload.size === 40_000);

  // Idempotent: a second run over the restored target changes nothing.
  await restoreBackup(await inspectBackup(file, target), target, dstStorage);
  check('job: import is idempotent', (await dbsEqual(source, target, names)) === null);

  // A failure partway explains itself, and simply running it again finishes the job.
  const flaky = new FakeAccess(APP_SCHEMAS);
  flaky.failOnPut = 2;
  const flakyPlan = await inspectBackup(file, flaky);
  await rejects('job: partial failure says to run IMPORT again', () => restoreBackup(flakyPlan, flaky, new FakeStorage()), /run IMPORT again/);
  check('job: partial failure leaves connections closed', flaky.opened === 0);
  flaky.failOnPut = -1;
  await restoreBackup(flakyPlan, flaky, new FakeStorage());
  check('job: re-run after a failure restores everything', (await dbsEqual(source, flaky, names)) === null);

  // Export with the token, page size 1 (every row its own page).
  const { file: withToken } = await exportFrom(source, srcStorage, 1, true);
  const tokStorage = new FakeStorage({ 'brutal-geniusToken': 'OLD' });
  const fresh = new FakeAccess(APP_SCHEMAS);
  await restoreBackup(await inspectBackup(withToken, fresh), fresh, tokStorage);
  check('job: page size 1 still restores everything', (await dbsEqual(source, fresh, names)) === null);
  check('job: token travels when included', tokStorage.getItem('brutal-geniusToken') === 'T');
}

{
  // Known databases missing from the backup are cleared (the backup is the whole state).
  const source = new FakeAccess(APP_SCHEMAS);
  source.create(APP_SCHEMAS[0]); // only the library exists at the source
  source.seed('brutal-player-db', 'tracks', { id: 'a', name: 'x' });
  const { file } = await exportFrom(source, new FakeStorage());
  const target = populatedSource();
  await restoreBackup(await inspectBackup(file, target), target, new FakeStorage());
  check('job: known DB absent from backup is emptied',
    target.dbs.get('brutal-thumbs')!.stores.get('thumbs')!.rows.length === 0 &&
    target.dbs.get('brutal-player-wallpaper')!.stores.get('images')!.rows.length === 0);
  check('job: library holds exactly the backup', target.dbs.get('brutal-player-db')!.stores.get('tracks')!.rows.length === 1);
}

{
  // Version and schema checks happen at inspect time.
  const newer = new FakeAccess([]);
  newer.create({ ...APP_SCHEMAS[0], version: 7 });
  newer.seed('brutal-player-db', 'tracks', { id: 'a' });
  const { file: newerFile } = await exportFrom(newer, new FakeStorage());
  await rejects('job: backup from a newer DB version refused', () => inspectBackup(newerFile, new FakeAccess(APP_SCHEMAS)), /newer than this app/);

  const older = new FakeAccess([]);
  older.create({ name: 'brutal-player-db', version: 5, stores: APP_SCHEMAS[0].stores.filter((s) => s.name !== 'meanings') });
  older.seed('brutal-player-db', 'tracks', { id: 'a' });
  const { file: olderFile } = await exportFrom(older, new FakeStorage());
  const t = new FakeAccess(APP_SCHEMAS);
  await restoreBackup(await inspectBackup(olderFile, t), t, new FakeStorage());
  check('job: backup from an older DB version restores into the current one',
    t.dbs.get('brutal-player-db')!.version === 6 && t.dbs.get('brutal-player-db')!.stores.get('tracks')!.rows.length === 1);

  const odd = new FakeAccess([]);
  odd.create({ name: 'brutal-player-db', version: 6, stores: [{ name: 'tracks', keyPath: 'uid', autoIncrement: false, indexes: [] }] });
  odd.seed('brutal-player-db', 'tracks', { uid: 'a' });
  const { file: oddFile } = await exportFrom(odd, new FakeStorage());
  await rejects('job: store with a different key path refused', () => inspectBackup(oddFile, new FakeAccess(APP_SCHEMAS)), /laid out differently/);

  const extra = new FakeAccess([]);
  extra.create({ name: 'some-future-db', version: 1, stores: [{ name: 's', keyPath: null, autoIncrement: false, indexes: [] }] });
  extra.seed('some-future-db', 's', 'v', 'k');
  const { file: extraFile } = await exportFrom(extra, new FakeStorage());
  const t2 = new FakeAccess(APP_SCHEMAS);
  const plan2 = await inspectBackup(extraFile, t2);
  check('job: unknown DB that does not exist here is skipped, not created', plan2.skipped.join() === 'some-future-db' && !t2.dbs.has('some-future-db'));
  const t3 = new FakeAccess(APP_SCHEMAS);
  t3.create({ name: 'some-future-db', version: 1, stores: [{ name: 's', keyPath: null, autoIncrement: false, indexes: [] }] });
  await restoreBackup(await inspectBackup(extraFile, t3), t3, new FakeStorage());
  check('job: unknown DB that exists here is restored', t3.dbs.get('some-future-db')!.stores.get('s')!.rows.length === 1);

  const quota: FakeAccess = populatedSource();
  const { file: qFile } = await exportFrom(quota, new FakeStorage());
  const tiny = new FakeAccess(APP_SCHEMAS);
  tiny.storageQuota = async () => 10;
  await rejects('job: refuses a backup bigger than the storage quota', () => inspectBackup(qFile, tiny), /not enough storage/);
}

// ─── 7. tripwire over the source tree ─────────────────────────────────────────

{
  const srcDir = join(fileURLToPath(new URL('.', import.meta.url)), '..');
  const files: string[] = [];
  const walk = (d: string) => {
    for (const n of readdirSync(d)) {
      const p = join(d, n);
      if (statSync(p).isDirectory()) walk(p);
      else if (/\.(ts|tsx)$/.test(n) && !/\.test\.ts$/.test(n)) files.push(p);
    }
  };
  walk(srcDir);
  const consts = (text: string) => {
    const m = new Map<string, string>();
    for (const [, k, s, n] of text.matchAll(/const\s+([A-Za-z_]\w*)\s*=\s*(?:'([^']*)'|(\d+))/g)) m.set(k, s ?? n);
    return m;
  };
  const found: { name: string; version: number; file: string }[] = [];
  for (const f of files) {
    if (f.includes(`${join('src', 'backup')}`)) continue;
    const text = readFileSync(f, 'utf8');
    const c = consts(text);
    for (const [, a, b] of text.matchAll(/openDB\(\s*([A-Za-z_]\w*|'[^']+')\s*,\s*([A-Za-z_]\w*|\d+)/g)) {
      const name = a.startsWith("'") ? a.slice(1, -1) : c.get(a) ?? `?${a}`;
      const version = Number(/^\d+$/.test(b) ? b : c.get(b));
      found.push({ name, version, file: f });
    }
    check(`tripwire: no raw indexedDB.open outside backup (${f.split(/[\\/]/).slice(-2).join('/')})`, !/indexedDB\.open\(/.test(text));
  }
  check('tripwire: found the four app databases', found.length === 4, JSON.stringify(found.map((x) => x.name)));
  for (const f of found) {
    const k = KNOWN_DATABASES.find((d) => d.name === f.name);
    check(`tripwire: ${f.name} v${f.version} is in the registry at that version`, !!k && k.version === f.version, k ? `registry v${k.version}` : 'missing');
  }
  const thumb = readFileSync(join(srcDir, 'services', 'thumbCache.ts'), 'utf8');
  check('tripwire: thumbs mirror matches thumbCache (name, v1, store)',
    /DB_NAME = 'brutal-thumbs'/.test(thumb) && /openDB\(DB_NAME, 1,/.test(thumb) && /const STORE = 'thumbs'/.test(thumb));
  const genius = readFileSync(join(srcDir, 'hooks', 'useGenius.ts'), 'utf8');
  check('tripwire: secret key matches GENIUS_TOKEN_KEY', genius.includes(`GENIUS_TOKEN_KEY = '${SECRET_KEYS[0]}'`));

  // Every persisted localStorage key must be under the brutal- prefix.
  const keys = new Set<string>();
  for (const f of files) {
    if (f.includes(`${join('src', 'backup')}`)) continue;
    const text = readFileSync(f, 'utf8');
    for (const [, k] of text.matchAll(/(?:usePersistentState(?:<[^>]*>)?|makeFlagHook|localStorage\.(?:get|set|remove)Item)\(\s*'([^']+)'/g)) keys.add(k);
    if (text.includes('localStorage')) for (const [, k] of text.matchAll(/const\s+\w*KEY\w*\s*=\s*'([^']+)'/g)) keys.add(k);
  }
  const strays = [...keys].filter((k) => !k.startsWith('brutal-'));
  check(`tripwire: all ${keys.size} localStorage keys carry the brutal- prefix`, keys.size > 30 && strays.length === 0, strays.join(', '));
}

console.log(`\n${pass} passed, ${fail} failed`);
if (fail > 0) process.exit(1);
