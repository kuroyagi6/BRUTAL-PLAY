import React from 'react';
import type { Track } from '../types';
import { TagEditor } from './TagEditor';
import { useTagEditorTarget, openTagEditor, closeTagEditor } from './tagEditorStore';

// Mounts the tag editor when something asked for it, and owns Ctrl+I (edit the
// playing song's tags). The tracks are captured when it opens, so saving (which
// updates the library) doesn't reshuffle the list mid-edit.
export const TagEditorHost = ({
  playlist,
  currentTrack,
  updateTrackDetails,
  setTrackCover,
}: {
  playlist: Track[];
  currentTrack: Track | null | undefined;
  updateTrackDetails: (id: string, updates: Partial<Track>) => Promise<void>;
  setTrackCover: (ids: string[], blob: Blob | null) => Promise<void>;
}) => {
  const target = useTagEditorTarget();
  const currentId = currentTrack?.id;

  React.useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'i' && currentId) {
        e.preventDefault();
        openTagEditor([currentId]);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [currentId]);

  const tracks = React.useMemo(() => {
    if (!target) return [];
    const byId = new Map(playlist.map((t) => [t.id, t]));
    return target.map((id) => byId.get(id)).filter((t): t is Track => !!t);
    // Only re-read when a new set is opened.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target]);

  if (!target || !tracks.length) return null;
  return (
    <TagEditor
      key={target.join(',')}
      tracks={tracks}
      updateTrackDetails={updateTrackDetails}
      setTrackCover={setTrackCover}
      onClose={closeTagEditor}
    />
  );
};
