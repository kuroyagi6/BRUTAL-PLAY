// Drop a YouTube link from the browser onto BRUTAL, or press Ctrl+V with one
// (or several) copied, and each becomes a desktop tile. Window-level listeners
// that only act on YouTube links: file drops, track drags and pastes into text
// fields pass through untouched.
import React from 'react';
import { parseYouTube } from '../utils/youtube';
import { TRACK_MIME } from '../utils/trackDrag';

/** Every YouTube link in a blob of text (one per line or space-separated). */
export function youTubeLinksIn(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((s) => s.trim())
    .filter((s) => s && !s.startsWith('#') && /youtu\.?be/i.test(s) && parseYouTube(s));
}

const isLinkDrag = (dt: DataTransfer | null) => {
  if (!dt) return false;
  const types = Array.from(dt.types);
  return types.includes('text/uri-list') && !types.includes('Files') && !types.includes(TRACK_MIME);
};

const isTextField = (el: EventTarget | null) => {
  const e = el as HTMLElement | null;
  if (!e) return false;
  return e.tagName === 'INPUT' || e.tagName === 'TEXTAREA' || e.isContentEditable;
};

export function useYouTubeLinkDrop(enabled: boolean, onLinks: (links: string[]) => void) {
  const cb = React.useRef(onLinks);
  cb.current = onLinks;

  React.useEffect(() => {
    if (!enabled) return;
    const onDragOver = (e: DragEvent) => {
      if (!isLinkDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    };
    const onDrop = (e: DragEvent) => {
      if (!isLinkDrag(e.dataTransfer)) return;
      const dt = e.dataTransfer!;
      const links = youTubeLinksIn(dt.getData('text/uri-list') || dt.getData('text/plain'));
      if (!links.length) return;
      e.preventDefault();
      cb.current(links);
    };
    const onPaste = (e: ClipboardEvent) => {
      if (isTextField(e.target) || isTextField(document.activeElement)) return;
      const links = youTubeLinksIn(e.clipboardData?.getData('text/plain') || '');
      if (!links.length) return;
      e.preventDefault();
      cb.current(links);
    };
    window.addEventListener('dragover', onDragOver);
    window.addEventListener('drop', onDrop);
    window.addEventListener('paste', onPaste);
    return () => {
      window.removeEventListener('dragover', onDragOver);
      window.removeEventListener('drop', onDrop);
      window.removeEventListener('paste', onPaste);
    };
  }, [enabled]);
}
