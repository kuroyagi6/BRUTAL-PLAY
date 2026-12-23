// Export, inspect and restore, written against two small interfaces (database
// access and a Storage) so the whole flow is tested in Node with in-memory
// fakes. idbAccess.ts is the IndexedDB implementation used by the app.
//
// IMPORT REPLACES. After a restore, the app's databases and `brutal-` settings
// are what the backup holds, nothing more: every store of every known database
// (and of any other database in the backup) is cleared and then refilled. That
// makes the result exactly the exported state and makes import idempotent: if
// it stops partway (disk full, app closed), running it again with the same file
// finishes the job. Nothing is written until the whole file has been validated.

import { BackupWriter, Row, ScanResult, Sink, readRowsFrame, scanBackup } from './container';
import type { BackupEnd, DbSchema, Shell } from './format';
import { STORE_LABELS, knownDatabase } from './registry';
import { StorageLike, collectSettings, restoreSettings } from './settingsKeys';

export interface DbConnection {
  readonly schema: DbSchema;
  count(store: string): Promise<number>;
  /** Up to `limit` rows in key order, strictly after `after` (from the start when null). */
  readPage(store: string, after: { key: unknown } | null, limit: number): Promise<{ key: unknown; value: unknown }[]>;
  /** Empty every store (one transaction). */
  clearAll(): Promise<void>;
  /** Write rows into one store (one transaction). `key` only for out-of-line stores. */
  put(store: string, rows: Row[]): Promise<void>;
  close(): void;
}

export interface DatabaseAccess {
  /** Names of every database to export (those that exist). */
  listForExport(): Promise<string[]>;
  /** Open an existing database without changing it; null when it doesn't exist. */
  openExisting(name: string): Promise<DbConnection | null>;
  /**
   * For import: a known database is first created/upgraded by its owning module
   * (so it is never created at the wrong version), then opened. Unknown names
   * open only if they already exist; null otherwise.
   */
  openForRestore(name: string): Promise<DbConnection | null>;
  knownNames(): string[];
  /** Total storage quota in bytes, when the platform can tell. */
  storageQuota?(): Promise<number | null>;
}

export interface Progress {
  phase: 'export' | 'scan' | 'restore';
  done: number;
  total: number;
}

const PAGE_SIZE = 200;

/** Stream every database, store and BRUTAL setting into `sink`. */
export async function exportBackup(opts: {
  access: DatabaseAccess;
  storage: StorageLike;
  sink: Sink;
  includeSecrets: boolean;
  shell: Shell;
  now?: Date;
  onProgress?: (p: Progress) => void;
  pageSize?: number;
}): Promise<BackupEnd> {
  const { access, storage, sink, onProgress } = opts;
  const pageSize = opts.pageSize ?? PAGE_SIZE;
  const conns: DbConnection[] = [];
  try {
    for (const name of await access.listForExport()) {
      const c = await access.openExisting(name);
      if (c) conns.push(c);
    }
    let total = 0;
    for (const c of conns) for (const s of c.schema.stores) total += await c.count(s.name);
    let done = 0;
    onProgress?.({ phase: 'export', done, total });

    const settings = collectSettings(storage, { includeSecrets: opts.includeSecrets });
    const writer = new BackupWriter(sink);
    await writer.begin({
      createdAt: (opts.now ?? new Date()).toISOString(),
      shell: opts.shell,
      omittedKeys: settings.omitted,
    });
    for (const c of conns) {
      await writer.database(c.schema);
      for (const s of c.schema.stores) {
        const inline = s.keyPath !== null;
        let after: { key: unknown } | null = null;
        for (;;) {
          const page = await c.readPage(s.name, after, pageSize);
          if (page.length === 0) break;
          for (const row of page) await writer.addRow(s.name, inline ? undefined : row.key, row.value);
          after = { key: page[page.length - 1].key };
          done += page.length;
          onProgress?.({ phase: 'export', done, total: Math.max(total, done) });
          if (page.length < pageSize) break;
        }
        await writer.flush();
      }
    }
    await writer.settings(settings.items);
    const totals = await writer.end();
    await sink.close();
    return totals;
  } catch (e) {
    await sink.abort().catch(() => {});
    throw e;
  } finally {
    for (const c of conns) c.close();
  }
}

export interface RestorePlan {
  source: Blob;
  scan: ScanResult;
  /** Databases in the backup that this app doesn't have; not restored. */
  skipped: string[];
  /** What the confirm screen lists. */
  summary: { label: string; count: number }[];
}

const sameKeyPath = (a: string | string[] | null, b: string | string[] | null) => JSON.stringify(a) === JSON.stringify(b);

/**
 * Validate a backup file and check it against this app's databases. Writes
 * nothing (beyond letting each owning module create its database, which the
 * app does at startup anyway). Throws a readable Error when the file can't be
 * restored here.
 */
export async function inspectBackup(
  source: Blob,
  access: DatabaseAccess,
  onProgress?: (p: Progress) => void,
): Promise<RestorePlan> {
  const scan = await scanBackup(source, (done, total) => onProgress?.({ phase: 'scan', done, total }));
  const skipped: string[] = [];
  for (const db of scan.databases) {
    const name = db.schema.name;
    const known = knownDatabase(name);
    const conn = await access.openForRestore(name);
    if (!conn) {
      if (known) throw new Error(`Could not open the ${name} database`);
      skipped.push(name);
      continue;
    }
    try {
      const target = conn.schema;
      if (db.schema.version > target.version) {
        throw new Error(`This backup's ${name} is version ${db.schema.version}, newer than this app's ${target.version}. Update BRUTAL first.`);
      }
      if (known && db.schema.version < known.minRestoreVersion) {
        throw new Error(`This backup's ${name} (version ${db.schema.version}) is too old to restore here.`);
      }
      for (const s of db.schema.stores) {
        if (!db.rows[s.name]) continue;
        const t = target.stores.find((x) => x.name === s.name);
        if (!t) throw new Error(`This app's ${name} has no "${s.name}" store, so the backup can't be restored.`);
        if (!sameKeyPath(t.keyPath, s.keyPath) || t.autoIncrement !== s.autoIncrement) {
          throw new Error(`The "${s.name}" store in ${name} is laid out differently here, so the backup can't be restored.`);
        }
      }
    } finally {
      conn.close();
    }
  }

  const quota = (await access.storageQuota?.()) ?? null;
  if (quota !== null && scan.totals.blobBytes > quota) {
    throw new Error('There is not enough storage space for this backup.');
  }

  const summary: { label: string; count: number }[] = [];
  for (const db of scan.databases) {
    if (skipped.includes(db.schema.name)) continue;
    for (const s of db.schema.stores) {
      const n = db.rows[s.name] ?? 0;
      if (n > 0) summary.push({ label: STORE_LABELS[`${db.schema.name}/${s.name}`] ?? `${db.schema.name}/${s.name}`, count: n });
    }
  }
  summary.push({ label: 'SETTINGS', count: scan.settings.length });
  return { source, scan, skipped, summary };
}

/** Replace this app's data with the backup's (see the note at the top). */
export async function restoreBackup(
  plan: RestorePlan,
  access: DatabaseAccess,
  storage: StorageLike,
  onProgress?: (p: Progress) => void,
): Promise<{ rows: number; keys: number }> {
  const names = [...new Set([...access.knownNames(), ...plan.scan.databases.map((d) => d.schema.name)])]
    .filter((n) => !plan.skipped.includes(n));
  const total = plan.scan.totals.rows;
  let done = 0;
  onProgress?.({ phase: 'restore', done, total });
  try {
    for (const name of names) {
      const conn = await access.openForRestore(name);
      if (!conn) continue;
      try {
        await conn.clearAll();
        const db = plan.scan.databases.find((d) => d.schema.name === name);
        for (const ref of db?.frames ?? []) {
          const rows = await readRowsFrame(plan.source, db!.schema, ref);
          await conn.put(ref.store, rows);
          done += rows.length;
          onProgress?.({ phase: 'restore', done, total });
        }
      } finally {
        conn.close();
      }
    }
    const keys = restoreSettings(storage, plan.scan.settings, plan.scan.header.omittedKeys);
    return { rows: done, keys };
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    throw new Error(`Import stopped partway (${msg}). Your library is incomplete: run IMPORT again with the same file.`);
  }
}
