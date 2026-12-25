// Which localStorage keys a backup carries, and how they are put back.
//
// Every BRUTAL setting lives under the `brutal-` prefix (App's RESET_ALL_SETTINGS
// relies on the same rule), so the backup takes exactly those keys and nothing
// else the origin may hold. Pure over a Storage-shaped object so it is tested
// with a Map-backed fake.

export const SETTINGS_PREFIX = 'brutal-';

/**
 * Secrets: left out unless the user ticks the box on export: the Genius Client
 * Access Token (useGenius.ts GENIUS_TOKEN_KEY) and the YouTube Data API key
 * (youtube/ytApi.ts YT_API_KEY) are the credentials the renderer keeps; Google Drive tokens live in the backend, not in here.
 */
export const SECRET_KEYS = ['brutal-geniusToken', 'brutal-youtubeApiKey'];

/** Per-install state that must never travel: the "import your backup" hint flag. */
export const HINT_DONE_KEY = 'brutal-backupHintDone';
export const LOCAL_ONLY_KEYS = [HINT_DONE_KEY];

export interface StorageLike {
  readonly length: number;
  key(index: number): string | null;
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

const isSetting = (k: string) => k.startsWith(SETTINGS_PREFIX) && !LOCAL_ONLY_KEYS.includes(k);

function settingKeys(storage: StorageLike): string[] {
  const keys: string[] = [];
  for (let i = 0; i < storage.length; i++) {
    const k = storage.key(i);
    if (k !== null && isSetting(k)) keys.push(k);
  }
  return keys.sort();
}

export function collectSettings(
  storage: StorageLike,
  opts: { includeSecrets: boolean },
): { items: [string, string][]; omitted: string[] } {
  const items: [string, string][] = [];
  const omitted: string[] = [];
  for (const k of settingKeys(storage)) {
    const v = storage.getItem(k);
    if (v === null) continue;
    if (!opts.includeSecrets && SECRET_KEYS.includes(k)) omitted.push(k);
    else items.push([k, v]);
  }
  return { items, omitted };
}

/**
 * Replace BRUTAL's settings with the backup's: every `brutal-` key is removed
 * and the backup's are written, except keys the backup deliberately omitted
 * (kept as they are here) and local-only keys (never touched). All or nothing:
 * if a write fails (quota), the previous settings are put back and it throws.
 */
export function restoreSettings(storage: StorageLike, items: [string, string][], omittedKeys: string[]): number {
  const keep = (k: string) => omittedKeys.includes(k);
  const incoming = items.filter(([k]) => isSetting(k) && !keep(k));
  const before = new Map<string, string>();
  for (const k of settingKeys(storage)) {
    const v = storage.getItem(k);
    if (v !== null) before.set(k, v);
  }
  try {
    for (const k of before.keys()) if (!keep(k)) storage.removeItem(k);
    for (const [k, v] of incoming) storage.setItem(k, v);
  } catch (e) {
    for (const k of settingKeys(storage)) if (!keep(k)) storage.removeItem(k);
    for (const [k, v] of before) {
      try {
        storage.setItem(k, v);
      } catch {
        /* best effort: these values fitted before */
      }
    }
    throw e;
  }
  return incoming.length;
}
