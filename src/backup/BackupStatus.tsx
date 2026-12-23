// Progress / confirm / result readout for a backup flow. Rendered by both the
// Settings section and the first-run hint so the two always behave the same.
import React from 'react';
import { AlertTriangle, Check, RefreshCw } from 'lucide-react';
import { formatSize } from '../utils/format';
import type { BackupApi } from './useBackup';

const SHELL_LABEL: Record<string, string> = { electron: 'ELECTRON', tauri: 'TAURI', browser: 'BROWSER' };

function Bar({ done, total }: { done: number; total: number }) {
  const pct = total > 0 ? Math.min(100, (done / total) * 100) : 0;
  return (
    <div className="h-1 bg-brutal-white/10 mt-1">
      <div className="h-full bg-brutal-neon transition-[width] duration-200" style={{ width: `${pct}%` }} />
    </div>
  );
}

export function BackupStatus({ backup }: { backup: BackupApi }) {
  const { state, confirmImport, reset } = backup;
  const line = 'font-mono text-[10px] uppercase';

  switch (state.kind) {
    case 'idle':
      return null;

    case 'exporting':
    case 'checking':
    case 'restoring': {
      const label =
        state.kind === 'exporting' ? 'EXPORTING' : state.kind === 'checking' ? 'CHECKING_FILE' : 'RESTORING // DO_NOT_CLOSE';
      const count = state.kind === 'checking'
        ? `${formatSize(state.done)} / ${formatSize(state.total)}`
        : `${state.done}/${state.total || '…'}`;
      return (
        <div className={`${line} text-brutal-neon`}>
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2">
              <RefreshCw size={12} className="animate-spin" />
              {label}
            </span>
            <span className="tabular-nums">{count}</span>
          </div>
          <Bar done={state.done} total={state.total} />
        </div>
      );
    }

    case 'exported':
      return (
        <div className={`${line} text-brutal-neon flex items-start justify-between gap-2`}>
          <span className="flex items-start gap-2 min-w-0">
            <Check size={12} className="shrink-0 mt-px" />
            <span className="break-all">
              SAVED // {state.name} // {state.rows}_ROWS + {formatSize(state.blobBytes)}_OF_MEDIA
            </span>
          </span>
          <button onClick={reset} className="shrink-0 text-brutal-white/50 hover:text-brutal-neon">OK</button>
        </div>
      );

    case 'confirm': {
      const { plan, fileName } = state;
      const h = plan.scan.header;
      const created = new Date(h.createdAt);
      return (
        <div className="border-2 border-brutal-neon p-3 space-y-2">
          <p className={`${line} text-brutal-white/60 break-all`}>
            {fileName} // {SHELL_LABEL[h.shell] ?? h.shell} //{' '}
            {Number.isNaN(created.getTime()) ? h.createdAt : created.toLocaleString()}
          </p>
          <div className="grid grid-cols-2 gap-x-4 gap-y-0.5">
            {plan.summary.map((s) => (
              <div key={s.label} className={`${line} flex justify-between`}>
                <span className="text-brutal-white/60">{s.label}</span>
                <span className="tabular-nums">{s.count}</span>
              </div>
            ))}
            <div className={`${line} flex justify-between`}>
              <span className="text-brutal-white/60">MEDIA</span>
              <span className="tabular-nums">{formatSize(plan.scan.totals.blobBytes)}</span>
            </div>
          </div>
          {h.omittedKeys.length > 0 && (
            <p className={`${line} text-brutal-white/40`}>GENIUS_TOKEN_NOT_IN_FILE // YOURS HERE IS KEPT</p>
          )}
          {plan.skipped.length > 0 && (
            <p className={`${line} text-brutal-white/40`}>NOT_RESTORED (UNKNOWN HERE): {plan.skipped.join(', ')}</p>
          )}
          <p className={`${line} text-red-500 flex items-start gap-2`}>
            <AlertTriangle size={12} className="shrink-0 mt-px" />
            REPLACES THIS APP'S LIBRARY, PLAYLISTS, WIRES, VIDEOS, WALLPAPERS AND SETTINGS. THE WINDOW RELOADS AFTER.
          </p>
          <div className="grid grid-cols-2 gap-2">
            <button
              onClick={confirmImport}
              className="p-2 border-2 border-brutal-neon bg-brutal-neon text-brutal-black font-mono text-xs uppercase"
            >
              RESTORE
            </button>
            <button
              onClick={reset}
              className="p-2 border-2 border-brutal-white/20 hover:border-brutal-neon font-mono text-xs uppercase transition-colors"
            >
              CANCEL
            </button>
          </div>
        </div>
      );
    }

    case 'restored':
      return (
        <p className={`${line} text-brutal-neon flex items-center gap-2`}>
          <Check size={12} />
          RESTORED // {state.rows}_ROWS, {state.keys}_SETTINGS // RELOADING…
        </p>
      );

    case 'error':
      return (
        <div className={`${line} text-red-500 flex items-start justify-between gap-2`}>
          <span className="flex items-start gap-2 normal-case">
            <AlertTriangle size={12} className="shrink-0 mt-px" />
            {state.message}
          </span>
          <button onClick={reset} className="shrink-0 uppercase text-brutal-white/50 hover:text-brutal-neon">OK</button>
        </div>
      );
  }
}
