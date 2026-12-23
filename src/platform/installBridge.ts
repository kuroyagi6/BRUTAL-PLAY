// Side-effect module: imported FIRST in main.tsx so `window.electronAPI` exists
// before any other module evaluates. In Electron the preload already set it and
// this is a no-op; in a plain browser (vite dev without a shell) nothing is set
// and the app keeps its browser fallbacks, exactly as before.
import { isTauri } from './tauri/core';
import { buildTauriBridge } from './tauri';

if (isTauri() && !(window as any).electronAPI) {
  (window as any).electronAPI = buildTauriBridge();
}
