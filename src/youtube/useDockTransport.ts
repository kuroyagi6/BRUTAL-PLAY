// Decides what the dock and the OS media keys control: the music engine or the
// YouTube player, whichever started playing most recently. Also keeps the two
// from playing over each other in both directions (the YouTube layer already
// pauses music when an item loads; this adds "music starts → YouTube pauses"
// and "YouTube resumed in its own frame → music pauses").
//
// Contained: reads the music transport App already has and the ytTransport
// store, and returns the same transport shape the Taskbar and useMediaSession
// take. Neither the engine nor the dock knows YouTube exists.
import React from 'react';
import type { Track } from '../types';
import { getYt, publishYt, useYtTransport, ytCommand } from './ytTransport';

export interface Transport {
  track: Track | null;
  isPlaying: boolean;
  progress: number;
  duration: number;
  togglePlay: () => void;
  playNext: () => void;
  playPrev: () => void;
  seek: (time: number) => void;
}

export interface DockTransport extends Transport {
  source: 'music' | 'youtube';
}

interface Opts {
  /** The loaded item is a playlist, so next/previous move between its videos. */
  isPlaylist: boolean;
  /** Skip on a single video: end it, which follows any wire onward. */
  onSkipEnd: () => void;
}

/** Restart instead of going back when this far into a video (like the music engine). */
const RESTART_AFTER_S = 3;

export function useDockTransport(music: Transport, opts: Opts): DockTransport {
  const yt = useYtTransport();
  const optsRef = React.useRef(opts);
  optsRef.current = opts;
  const musicRef = React.useRef(music);
  musicRef.current = music;

  // Music started → pause YouTube and hand the dock back to music.
  const prevMusic = React.useRef(music.isPlaying);
  React.useEffect(() => {
    const was = prevMusic.current;
    prevMusic.current = music.isPlaying;
    if (music.isPlaying && !was) {
      const s = getYt();
      if (s.active && s.playing) ytCommand('pauseVideo');
      if (s.active) publishYt({ owner: 'music' });
    }
  }, [music.isPlaying]);

  // YouTube started (e.g. play pressed inside its own frame) → pause music.
  const prevYt = React.useRef(yt.playing);
  React.useEffect(() => {
    const was = prevYt.current;
    prevYt.current = yt.playing;
    if (yt.playing && !was && musicRef.current.isPlaying) musicRef.current.togglePlay();
  }, [yt.playing]);

  const ytThumb = yt.videoId ? `https://img.youtube.com/vi/${yt.videoId}/mqdefault.jpg` : undefined;
  const ytTrack = React.useMemo<Track | null>(
    () =>
      yt.active
        ? {
            id: `youtube:${yt.videoId || 'list'}`,
            name: yt.title || 'YouTube',
            artist: yt.channel ? `${yt.channel} · YouTube` : 'YouTube',
            album: 'YouTube',
            url: '',
            coverUrl: ytThumb,
          }
        : null,
    [yt.active, yt.videoId, yt.title, yt.channel, ytThumb]
  );

  const ytControls = React.useMemo(
    () => ({
      togglePlay: () => ytCommand(getYt().playing ? 'pauseVideo' : 'playVideo'),
      playNext: () => {
        if (optsRef.current.isPlaylist) ytCommand('nextVideo');
        else optsRef.current.onSkipEnd();
      },
      playPrev: () => {
        const s = getYt();
        if (optsRef.current.isPlaylist && s.currentTime < RESTART_AFTER_S) ytCommand('previousVideo');
        else ytCommand('seekTo', 0, true);
      },
      seek: (time: number) => ytCommand('seekTo', Math.max(0, time), true),
    }),
    []
  );

  if (yt.active && yt.owner === 'youtube') {
    return {
      source: 'youtube',
      track: ytTrack,
      isPlaying: yt.playing,
      progress: yt.currentTime,
      duration: yt.duration,
      ...ytControls,
    };
  }
  return { source: 'music', ...music };
}
