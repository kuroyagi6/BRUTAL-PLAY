// Choosing where the backup goes and which file to import. Shell-neutral: the
// same code runs in Electron, in Tauri's WebView2 and in a browser.
//
// Save: the File System Access picker streams straight to disk. Where it is
// missing or refused, the backup is assembled as a Blob (parts referenced, not
// copied) and handed to an <a download>.
// Open: showOpenFilePicker, else a hidden <input type=file>. Either way the
// result is a File, which the reader only ever slices.

import { BlobSink, BufferedSink, Sink } from './container';
import { FILE_EXTENSION, Shell } from './format';

/** Which shell this renderer runs in. Tauri is checked first: its bridge also defines electronAPI. */
export function currentShell(): Shell {
  if (typeof window === 'undefined') return 'browser';
  if ('__TAURI_INTERNALS__' in window) return 'tauri';
  if ((window as { electronAPI?: unknown }).electronAPI) return 'electron';
  return 'browser';
}

const PICKER_TYPES = [
  { description: 'BRUTAL backup', accept: { 'application/octet-stream': [FILE_EXTENSION] } },
];

const isAbort = (e: unknown) => (e as { name?: string } | null)?.name === 'AbortError';

interface FsWritable {
  write(data: Uint8Array | Blob): Promise<void>;
  close(): Promise<void>;
  abort(): Promise<void>;
}
interface FsSaveHandle {
  name: string;
  createWritable(): Promise<FsWritable>;
}
interface FsOpenHandle {
  getFile(): Promise<File>;
}
type PickerWindow = Window & {
  showSaveFilePicker?: (opts: unknown) => Promise<FsSaveHandle>;
  showOpenFilePicker?: (opts: unknown) => Promise<FsOpenHandle[]>;
};

export interface SaveTarget {
  sink: Sink;
  /** Shown to the user afterwards. */
  name: string;
  /** Call after the sink is closed: delivers the file for the download fallback. */
  finish(): void;
}

export function backupFileName(now = new Date()): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `brutal-backup-${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}${FILE_EXTENSION}`;
}

function download(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  a.remove();
  // The download holds its own reference once started; free ours later.
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** Must be called straight from a click (the picker needs the user gesture). Null = cancelled. */
export async function pickSaveTarget(suggestedName: string): Promise<SaveTarget | null> {
  const w = window as PickerWindow;
  if (typeof w.showSaveFilePicker === 'function') {
    try {
      const handle = await w.showSaveFilePicker({ suggestedName, types: PICKER_TYPES });
      const writable = await handle.createWritable();
      const inner: Sink = {
        write: (c) => writable.write(c),
        close: () => writable.close(),
        abort: () => writable.abort(),
      };
      return { sink: new BufferedSink(inner), name: handle.name, finish() {} };
    } catch (e) {
      if (isAbort(e)) return null;
      console.warn('[backup] save picker unavailable, using a download instead:', e);
    }
  }
  const sink = new BlobSink();
  return {
    sink,
    name: suggestedName,
    finish() {
      if (sink.result) download(sink.result, suggestedName);
    },
  };
}

/** Must be called straight from a click. Null = cancelled. */
export async function pickOpenFile(): Promise<File | null> {
  const w = window as PickerWindow;
  if (typeof w.showOpenFilePicker === 'function') {
    try {
      const [handle] = await w.showOpenFilePicker({ types: PICKER_TYPES, multiple: false });
      return handle ? await handle.getFile() : null;
    } catch (e) {
      if (isAbort(e)) return null;
      console.warn('[backup] open picker unavailable, using a file input instead:', e);
    }
  }
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = FILE_EXTENSION;
    input.style.display = 'none';
    const done = (f: File | null) => {
      input.remove();
      resolve(f);
    };
    input.addEventListener('change', () => done(input.files?.[0] ?? null), { once: true });
    input.addEventListener('cancel', () => done(null), { once: true });
    document.body.appendChild(input);
    input.click();
  });
}
