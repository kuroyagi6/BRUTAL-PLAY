// The backup flow as one small state machine, shared by the Settings section
// and the first-run hint:
//   EXPORT  pick a file → stream everything into it → done
//   IMPORT  pick a file → validate it fully (nothing written) → confirm screen
//           → replace data → reload the window so every layer re-reads it
import React from 'react';
import { exportBackup, inspectBackup, restoreBackup, type Progress, type RestorePlan } from './backupJob';
import { backupFileName, currentShell, pickOpenFile, pickSaveTarget } from './filePicker';
import { idbAccess } from './idbAccess';
import { HINT_DONE_KEY } from './settingsKeys';

export type BackupState =
  | { kind: 'idle' }
  | { kind: 'exporting'; done: number; total: number }
  | { kind: 'exported'; name: string; rows: number; blobBytes: number }
  | { kind: 'checking'; done: number; total: number }
  | { kind: 'confirm'; plan: RestorePlan; fileName: string }
  | { kind: 'restoring'; done: number; total: number }
  | { kind: 'restored'; rows: number; keys: number }
  | { kind: 'error'; message: string };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function useBackup() {
  const [state, setState] = React.useState<BackupState>({ kind: 'idle' });
  const busyRef = React.useRef(false);
  const lastTick = React.useRef(0);

  // Progress arrives per page of rows; repaint at most ~10x a second.
  const progress = React.useCallback((p: Progress) => {
    const now = Date.now();
    if (p.done !== 0 && p.done < p.total && now - lastTick.current < 100) return;
    lastTick.current = now;
    const kind = p.phase === 'export' ? 'exporting' : p.phase === 'scan' ? 'checking' : 'restoring';
    setState({ kind, done: p.done, total: p.total });
  }, []);

  const run = async (job: () => Promise<void>) => {
    if (busyRef.current) return;
    busyRef.current = true;
    try {
      await job();
    } catch (e) {
      console.error('[backup]', e);
      setState({ kind: 'error', message: message(e) });
    } finally {
      busyRef.current = false;
    }
  };

  /** Call from a click handler: the save picker needs the gesture. */
  const startExport = (includeSecrets: boolean) =>
    run(async () => {
      const target = await pickSaveTarget(backupFileName());
      if (!target) return;
      setState({ kind: 'exporting', done: 0, total: 0 });
      const totals = await exportBackup({
        access: idbAccess,
        storage: window.localStorage,
        sink: target.sink,
        includeSecrets,
        shell: currentShell(),
        onProgress: progress,
      });
      target.finish();
      setState({ kind: 'exported', name: target.name, rows: totals.rows, blobBytes: totals.blobBytes });
    });

  /** Call from a click handler: the open picker needs the gesture. */
  const startImport = () =>
    run(async () => {
      const file = await pickOpenFile();
      if (!file) return;
      setState({ kind: 'checking', done: 0, total: file.size });
      const plan = await inspectBackup(file, idbAccess, progress);
      setState({ kind: 'confirm', plan, fileName: file.name });
    });

  const confirmImport = () =>
    run(async () => {
      if (state.kind !== 'confirm') return;
      const { plan } = state;
      setState({ kind: 'restoring', done: 0, total: plan.scan.totals.rows });
      const result = await restoreBackup(plan, idbAccess, window.localStorage, progress);
      try {
        window.localStorage.setItem(HINT_DONE_KEY, '1');
      } catch {
        /* the hint flag is cosmetic */
      }
      setState({ kind: 'restored', ...result });
      // Every layer (library, playlists, wires, wallpaper, settings hooks) read
      // its data at startup; a reload makes them all read the restored data.
      setTimeout(() => window.location.reload(), 700);
    });

  const reset = () => {
    if (!busyRef.current) setState({ kind: 'idle' });
  };

  const busy = state.kind === 'exporting' || state.kind === 'checking' || state.kind === 'restoring' || state.kind === 'restored';
  return { state, busy, startExport, startImport, confirmImport, reset };
}

export type BackupApi = ReturnType<typeof useBackup>;
