// The BACKUP section of Settings: export everything to one file, import it
// back. Self-contained: SettingsView only renders <BackupSection />, and this
// section renders its own wrapper so it sits in the column flow like the others.
import React from 'react';
import { Archive, DownloadCloud, KeyRound, UploadCloud } from 'lucide-react';
import { FILE_EXTENSION } from './format';
import { BackupStatus } from './BackupStatus';
import { useBackup } from './useBackup';

export function BackupSection() {
  const backup = useBackup();
  const { busy, state, startExport, startImport } = backup;
  const [includeToken, setIncludeToken] = React.useState<boolean>(false);
  const locked = busy || state.kind === 'confirm';

  return (
    <div className="pt-4 border-t-2 border-brutal-white/10">
      <p className="font-mono text-[10px] text-brutal-white/30 uppercase mb-3 tracking-widest">BACKUP // РЕЗЕРВ</p>
      <div className="space-y-3">
        <div className="grid grid-cols-2 gap-2">
          <button
            onClick={() => startExport(includeToken)}
            disabled={locked}
            className="p-3 border-2 border-brutal-white/20 hover:border-brutal-neon disabled:opacity-40 disabled:hover:border-brutal-white/20 flex items-center gap-3 font-mono text-xs uppercase transition-colors"
          >
            <DownloadCloud size={16} />
            EXPORT
          </button>
          <button
            onClick={startImport}
            disabled={locked}
            className="p-3 border-2 border-brutal-white/20 hover:border-brutal-neon disabled:opacity-40 disabled:hover:border-brutal-white/20 flex items-center gap-3 font-mono text-xs uppercase transition-colors"
          >
            <UploadCloud size={16} />
            IMPORT
          </button>
        </div>

        <button
          onClick={() => setIncludeToken(!includeToken)}
          disabled={locked}
          className={`w-full p-2 border-2 flex items-center justify-between font-mono text-[10px] uppercase transition-colors disabled:opacity-40 ${
            includeToken ? 'border-brutal-neon text-brutal-neon' : 'border-brutal-white/20 hover:border-brutal-neon'
          }`}
        >
          <span className="flex items-center gap-2">
            <KeyRound size={12} />
            INCLUDE_GENIUS_TOKEN_IN_EXPORT
          </span>
          <span className="font-display">{includeToken ? 'ON' : 'OFF'}</span>
        </button>

        <BackupStatus backup={backup} />

        <p className="font-mono text-[10px] text-brutal-white/40 uppercase flex items-start gap-2">
          <Archive size={12} className="shrink-0 mt-px" />
          <span>
            ONE {FILE_EXTENSION} FILE: LIBRARY, PLAYLISTS, WIRES, COVERS, VIDEOS, THUMBNAILS, WALLPAPERS, SETTINGS.
            AUDIO/VIDEO FILES ON DISK ARE NOT COPIED. IMPORT REPLACES WHAT IS HERE.
          </span>
        </p>
      </div>
    </div>
  );
}
