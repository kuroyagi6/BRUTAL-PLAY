// One-time first-run hint, Tauri only: the Tauri webview has its own storage,
// so someone coming from the Electron build starts with an empty library. When
// the library is empty, point them at export (old app) → import (here).
//
// Shows at most until it is acted on: dismissing it, importing a backup, or the
// library getting music any other way sets HINT_DONE_KEY and it never returns.
// Renders nothing in Electron or a browser, so it is safe to mount anywhere
// inside <PlayerProvider>.
import React from 'react';
import { Archive, UploadCloud, X } from 'lucide-react';
import { usePlayer } from '../player/PlayerContext';
import { BackupStatus } from './BackupStatus';
import { currentShell } from './filePicker';
import { countStoredTracks } from './idbAccess';
import { HINT_DONE_KEY } from './settingsKeys';
import { useBackup } from './useBackup';

const readDone = () => {
  try {
    return window.localStorage.getItem(HINT_DONE_KEY) === '1';
  } catch {
    return true;
  }
};

export function BackupHint() {
  const isTauri = currentShell() === 'tauri';
  const { playlist } = usePlayer();
  const backup = useBackup();
  const [done, setDone] = React.useState<boolean>(readDone);
  // Counted in the database itself, so the hint can't flash while the
  // library is still loading.
  const [libraryEmpty, setLibraryEmpty] = React.useState<boolean | null>(null);

  React.useEffect(() => {
    if (!isTauri || done) return;
    let cancelled = false;
    countStoredTracks()
      .then((n) => !cancelled && setLibraryEmpty(n === 0))
      .catch(() => !cancelled && setLibraryEmpty(false));
    return () => {
      cancelled = true;
    };
  }, [isTauri, done]);

  const finish = React.useCallback(() => {
    try {
      window.localStorage.setItem(HINT_DONE_KEY, '1');
    } catch {
      /* cosmetic */
    }
    setDone(true);
  }, []);

  // Music arrived another way (folder import): nothing left to point at.
  React.useEffect(() => {
    if (libraryEmpty && playlist.length > 0 && backup.state.kind === 'idle') finish();
  }, [libraryEmpty, playlist.length, backup.state.kind, finish]);

  if (!isTauri || done || libraryEmpty !== true) return null;

  return (
    <div className="fixed top-6 right-6 z-[9998] w-[380px] max-w-[calc(100vw-3rem)] bg-brutal-black border-4 border-brutal-neon p-4 space-y-3 shadow-[8px_8px_0px_0px_var(--brutal-shadow-color)]">
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-2 font-mono text-xs uppercase tracking-widest text-brutal-neon">
          <Archive size={14} />
          COMING_FROM_THE_OLD_APP?
        </div>
        {!backup.busy && (
          <button onClick={finish} title="DISMISS" className="text-brutal-white/50 hover:text-brutal-neon">
            <X size={16} />
          </button>
        )}
      </div>
      <p className="font-mono text-[10px] uppercase text-brutal-white/60 leading-relaxed">
        THIS VERSION KEEPS ITS OWN STORAGE, SO YOUR LIBRARY DIDN'T COME ALONG. IN THE OLD APP: SETTINGS → BACKUP →
        EXPORT. THEN IMPORT THAT FILE HERE (ALSO IN SETTINGS → BACKUP).
      </p>
      {backup.state.kind === 'idle' ? (
        <div className="grid grid-cols-2 gap-2">
          <button
            onClick={backup.startImport}
            className="p-2 border-2 border-brutal-neon bg-brutal-neon text-brutal-black flex items-center justify-center gap-2 font-mono text-xs uppercase"
          >
            <UploadCloud size={14} />
            IMPORT_BACKUP
          </button>
          <button
            onClick={finish}
            className="p-2 border-2 border-brutal-white/20 hover:border-brutal-neon font-mono text-xs uppercase transition-colors"
          >
            DISMISS
          </button>
        </div>
      ) : (
        <BackupStatus backup={backup} />
      )}
    </div>
  );
}
