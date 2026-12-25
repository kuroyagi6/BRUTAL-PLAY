// The BACKUP section of Settings: export everything to one file, import it
// back. Self-contained: SettingsView only renders <BackupSection />, and this
// section renders its own rows so it matches the Settings page around it.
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
    <div>
      <div className="flex items-center gap-2 px-5 pt-5 pb-2 text-[11px] uppercase tracking-[0.15em] text-brutal-white/50">
        <span className="w-2.5 h-[3px] shrink-0 bg-brutal-neon" aria-hidden />
        BACKUP
      </div>
      <div className="flex items-center gap-4 py-3 px-5 border-b border-brutal-white/15">
        <div className="flex-1 min-w-0">
          <p className="text-xs font-medium uppercase tracking-[0.06em] flex items-center gap-2">
            <Archive size={12} className="shrink-0" /> EVERYTHING IN ONE FILE
          </p>
          <p className="mt-0.5 text-xs text-brutal-white/50 leading-snug">
            One {FILE_EXTENSION} file with your library, playlists, wires, covers, videos, thumbnails, wallpapers and
            settings. Audio and video files on disk are not copied. Importing replaces what is here.
          </p>
        </div>
        <button type="button" onClick={() => startExport(includeToken)} disabled={locked} className="set-btn">
          <DownloadCloud size={12} /> EXPORT
        </button>
        <button type="button" onClick={startImport} disabled={locked} className="set-btn">
          <UploadCloud size={12} /> IMPORT
        </button>
      </div>
      <div className="flex items-center gap-4 py-3 pr-5 pl-9 border-b border-brutal-white/15">
        <div className="flex-1 min-w-0">
          <p className="text-xs font-medium uppercase tracking-[0.06em] flex items-center gap-2">
            <KeyRound size={12} className="shrink-0" /> INCLUDE KEYS (GENIUS, YOUTUBE)
          </p>
          <p className="mt-0.5 text-xs text-brutal-white/50 leading-snug">Off keeps your Genius token and YouTube key out of the exported file.</p>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={includeToken}
          aria-label="Include Genius token and YouTube key in export"
          onClick={() => setIncludeToken(!includeToken)}
          disabled={locked}
          className="set-stamp disabled:opacity-40"
        >
          {includeToken ? 'ON' : 'OFF'}
        </button>
      </div>
      <div className="px-5 pt-3 empty:hidden">
        <BackupStatus backup={backup} />
      </div>
    </div>
  );
}
