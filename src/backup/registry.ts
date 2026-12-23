// The app's IndexedDB databases, as their owning modules define them.
//
// Export doesn't depend on this list (it backs up every database the origin
// holds, store by store), but import does: these are the databases it makes
// sure exist, at the owner's version and through the owner's upgrade logic,
// before writing; and they are the ones a restore replaces even when a backup
// has nothing for them. `npx tsx src/backup/backup.test.ts` fails if a module
// opens a database missing here or at another version, so this can't drift.
//
// minRestoreVersion: every upgrade in these modules so far only ADDS stores and
// indexes (old rows stay valid and readers handle legacy shapes), so a backup
// from any older version restores into the current schema. If an upgrade ever
// rewrites rows, raise this to that version: restoring older rows would skip
// the migration.

export interface KnownDatabase {
  name: string;
  version: number;
  owner: string;
  minRestoreVersion: number;
}

export const KNOWN_DATABASES: KnownDatabase[] = [
  { name: 'brutal-player-db', version: 6, owner: 'src/services/dbService.ts', minRestoreVersion: 1 },
  { name: 'brutal-player-videos-db', version: 1, owner: 'src/services/videoDb.ts', minRestoreVersion: 1 },
  { name: 'brutal-thumbs', version: 1, owner: 'src/services/thumbCache.ts', minRestoreVersion: 1 },
  { name: 'brutal-player-wallpaper', version: 1, owner: 'src/services/wallpaperStore.ts', minRestoreVersion: 1 },
];

/** Human labels for the import summary. Unknown stores show as db/store. */
export const STORE_LABELS: Record<string, string> = {
  'brutal-player-db/tracks': 'TRACKS',
  'brutal-player-db/playlists': 'PLAYLISTS',
  'brutal-player-db/covers': 'COVERS',
  'brutal-player-db/wires': 'WIRE_GRAPHS',
  'brutal-player-db/artists': 'ARTIST_PROFILES',
  'brutal-player-db/meanings': 'LYRIC_MEANINGS',
  'brutal-player-videos-db/videos': 'VIDEOS',
  'brutal-thumbs/thumbs': 'THUMBNAILS',
  'brutal-player-wallpaper/images': 'WALLPAPERS',
};

export const knownDatabase = (name: string) => KNOWN_DATABASES.find((d) => d.name === name);
