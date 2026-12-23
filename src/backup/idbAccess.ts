// IndexedDB implementation of DatabaseAccess (backupJob.ts).
//
// Rules this file keeps:
// - Export never creates or upgrades anything: databases are opened with no
//   version, and if one turns out not to exist the creating upgrade is aborted
//   on the spot (an aborted creation leaves no database behind).
// - Import never creates a database at the wrong version: each known database
//   is first opened by its OWNING module (dbService, videoDb, wallpaperStore),
//   which runs that module's own upgrade at its own version. thumbCache exports
//   no side-effect-free opener, so its open is mirrored here: same name, same
//   version 1, same single store. If thumbCache ever moves past v1 the mirror
//   gets a VersionError and is skipped, and the test in backup.test.ts flags it.
// - Our connections close themselves on `versionchange`, so a backup can never
//   block an app upgrade.
// Raw IndexedDB rather than `idb`: an aborted upgrade inside idb leaves an
// unhandled rejection behind, and these few calls don't need the wrapper.

import { countMeanings } from '../services/dbService';
import { getAllVideos } from '../services/videoDb';
import { listWallpaperImageIds } from '../services/wallpaperStore';
import type { DatabaseAccess, DbConnection } from './backupJob';
import type { Row } from './container';
import type { DbSchema, IndexSchema, StoreSchema } from './format';
import { KNOWN_DATABASES } from './registry';

const THUMBS_DB = 'brutal-thumbs';
const THUMBS_STORE = 'thumbs';

function request<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

function transactionDone(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error ?? new DOMException('Transaction aborted', 'AbortError'));
  });
}

function ensureThumbs(): Promise<void> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(THUMBS_DB, 1);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(THUMBS_STORE)) db.createObjectStore(THUMBS_STORE);
    };
    req.onsuccess = () => {
      req.result.close();
      resolve();
    };
    req.onerror = (ev) => {
      if (req.error?.name === 'VersionError') {
        ev.preventDefault();
        resolve(); // thumbCache is on a newer version: it owns the schema now.
      } else {
        reject(req.error);
      }
    };
  });
}

/** Owning-module openers: each brings its database to the owner's version. */
const OWNER_OPEN: Record<string, () => Promise<unknown>> = {
  'brutal-player-db': () => countMeanings(),
  'brutal-player-videos-db': () => getAllVideos(),
  'brutal-player-wallpaper': () => listWallpaperImageIds(),
  [THUMBS_DB]: ensureThumbs,
};

function openExistingDb(name: string): Promise<IDBDatabase | null> {
  return new Promise((resolve, reject) => {
    let creating = false;
    const req = indexedDB.open(name);
    req.onupgradeneeded = () => {
      creating = true;
      req.transaction?.abort();
    };
    req.onsuccess = () => {
      const db = req.result;
      db.onversionchange = () => db.close();
      resolve(db);
    };
    req.onerror = (ev) => {
      if (creating) {
        ev.preventDefault();
        resolve(null);
      } else {
        reject(req.error);
      }
    };
  });
}

const normKeyPath = (kp: string | string[] | null): string | string[] | null =>
  kp === null || typeof kp === 'string' ? kp : Array.from(kp);

function schemaOf(db: IDBDatabase): DbSchema {
  const names = Array.from(db.objectStoreNames);
  if (names.length === 0) return { name: db.name, version: db.version, stores: [] };
  const tx = db.transaction(names, 'readonly');
  const stores: StoreSchema[] = names.map((name) => {
    const os = tx.objectStore(name);
    const indexes: IndexSchema[] = Array.from(os.indexNames).map((ixName) => {
      const ix = os.index(ixName);
      return { name: ixName, keyPath: normKeyPath(ix.keyPath) as string | string[], unique: ix.unique, multiEntry: ix.multiEntry };
    });
    return { name, keyPath: normKeyPath(os.keyPath), autoIncrement: os.autoIncrement, indexes };
  });
  return { name: db.name, version: db.version, stores };
}

function connection(db: IDBDatabase): DbConnection {
  return {
    schema: schemaOf(db),
    count: (store) => request(db.transaction(store, 'readonly').objectStore(store).count()),
    async readPage(store, after, limit) {
      const os = db.transaction(store, 'readonly').objectStore(store);
      const range = after ? IDBKeyRange.lowerBound(after.key as IDBValidKey, true) : null;
      const [keys, values] = await Promise.all([request(os.getAllKeys(range, limit)), request(os.getAll(range, limit))]);
      return keys.map((key, i) => ({ key, value: values[i] }));
    },
    async clearAll() {
      const names = Array.from(db.objectStoreNames);
      if (names.length === 0) return;
      const tx = db.transaction(names, 'readwrite');
      const done = transactionDone(tx);
      for (const n of names) tx.objectStore(n).clear();
      await done;
    },
    async put(store: string, rows: Row[]) {
      if (rows.length === 0) return;
      const tx = db.transaction(store, 'readwrite');
      const done = transactionDone(tx);
      const os = tx.objectStore(store);
      for (const r of rows) {
        if (r.key === undefined) os.put(r.value);
        else os.put(r.value, r.key as IDBValidKey);
      }
      await done;
    },
    close: () => db.close(),
  };
}

export const idbAccess: DatabaseAccess = {
  async listForExport() {
    const known = KNOWN_DATABASES.map((d) => d.name);
    let others: string[] = [];
    if (typeof indexedDB.databases === 'function') {
      const all = (await indexedDB.databases()).map((d) => d.name).filter((n): n is string => !!n);
      others = all.filter((n) => !known.includes(n)).sort();
    }
    return [...known, ...others]; // openExisting skips the ones that don't exist
  },
  async openExisting(name) {
    const db = await openExistingDb(name);
    return db ? connection(db) : null;
  },
  async openForRestore(name) {
    const owner = OWNER_OPEN[name];
    if (owner) await owner();
    return this.openExisting(name);
  },
  knownNames: () => KNOWN_DATABASES.map((d) => d.name),
  async storageQuota() {
    try {
      const est = await navigator.storage?.estimate?.();
      return typeof est?.quota === 'number' ? est.quota : null;
    } catch {
      return null;
    }
  },
};

/** How many tracks the library holds, without creating the database. 0 when it doesn't exist yet. */
export async function countStoredTracks(): Promise<number> {
  const db = await openExistingDb('brutal-player-db');
  if (!db) return 0;
  try {
    if (!db.objectStoreNames.contains('tracks')) return 0;
    return await request(db.transaction('tracks', 'readonly').objectStore('tracks').count());
  } finally {
    db.close();
  }
}
