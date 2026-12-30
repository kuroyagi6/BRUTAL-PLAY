// Who asks for the tag editor (Library rows, detail pages, Ctrl+I) and App,
// which shows it, meet here, so no props thread through LibraryView.
import { useSyncExternalStore } from 'react';

let open: string[] | null = null;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

/** Open the editor on these tracks (one = single edit, several = batch). */
export function openTagEditor(trackIds: string[]) {
  if (!trackIds.length) return;
  open = [...new Set(trackIds)];
  emit();
}

export function closeTagEditor() {
  open = null;
  emit();
}

export function useTagEditorTarget(): string[] | null {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => open,
    () => open
  );
}
