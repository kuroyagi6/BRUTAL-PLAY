import React from 'react';
import { Youtube, ListVideo, ExternalLink, Pin } from 'lucide-react';
import type { YouTubeItem } from '../types';
import { youTubeEmbedUrl, youTubeWatchUrl } from '../utils/youtube';
import { publishYt, resetYt, setYtSender, getYt, type YtFunc } from '../youtube/ytTransport';

// The single YouTube player window. Plays through YouTube's OWN embedded player
// via a plain <iframe> (the reliable path — verified to render) with
// `enablejsapi=1`, and talks to it over postMessage to learn when playback ENDS
// so a wired item can hand off onward. There is no stream URL and no <audio>/
// <video> element; the audio lives inside a cross-origin iframe, unreachable by
// the Web Audio graph (no EQ/visualizer/crossfade — a hard browser boundary).
//
// End detection: YouTube pushes `infoDelivery` messages carrying `playerState`
// (0 = ended, 1 = playing) on every state change. `item.kind` picks the strategy:
//   • video    — a single ENDED is unambiguous; hand off immediately.
//   • playlist — ENDED also fires BETWEEN clips (immediately followed by a 1 for
//     the next clip), so we DEBOUNCE: an ENDED only counts as the whole-playlist
//     end if no PLAYING arrives within END_GRACE_MS.
// This needs only postMessage, not the full IFrame API (which rendered black in
// testing), so the reliable plain-iframe playback is preserved.
//
// Couplings: `onPlay` pauses the music engine (fired on load — the embed
// autoplays); `onEnded` follows the wire. Embedding-disabled uploads show
// YouTube's own error in the frame, so a real "open on YouTube" link is always up.

interface YouTubePlayerWindowProps {
  item: YouTubeItem | null;
  onPlay: () => void;
  onEnded: () => void;
  /** Card mode (pinned to the desktop): just the video, no bottom bar. */
  compact?: boolean;
  /** Shown in the bottom bar: move the player onto the desktop. */
  onPin?: () => void;
}

// How long to wait after an ENDED before believing the whole item is done. A
// playlist's next clip starts well within this window and cancels the handoff.
const END_GRACE_MS = 1500;

export const YouTubePlayerWindow: React.FC<YouTubePlayerWindowProps> = ({ item, onPlay, onEnded, compact, onPin }: YouTubePlayerWindowProps) => {
  // Pinning/unpinning moves the player to another spot on the page, and a moved
  // iframe reloads. So on mount, if this same item was already playing (the old
  // instance hasn't cleaned up yet during this render), pick up where it was:
  // same second, same clip of a playlist, same paused/playing state.
  const [resume] = React.useState(() => {
    const s = getYt();
    if (!item || !s.active) return null;
    const sameVideo = item.kind === 'video' ? s.videoId === item.ytId : true;
    if (!sameVideo) return null;
    return { itemId: item.id, start: s.currentTime, videoId: item.kind === 'playlist' ? s.videoId || undefined : undefined, playing: s.playing };
  });
  const resumeFor = resume && item && resume.itemId === item.id ? resume : null;
  const iframeRef = React.useRef<HTMLIFrameElement>(null);
  const onPlayRef = React.useRef(onPlay);
  onPlayRef.current = onPlay;
  const onEndedRef = React.useRef(onEnded);
  onEndedRef.current = onEnded;

  React.useEffect(() => {
    if (!item) return;
    // Loading an item is the user's intent to play — pause the music now (not
    // when it's only moving and was paused).
    if (!resumeFor || resumeFor.playing) onPlayRef.current();

    const iframe = iframeRef.current;
    if (!iframe) return;

    let endTimer: number | null = null;
    const clearEnd = () => {
      if (endTimer !== null) {
        clearTimeout(endTimer);
        endTimer = null;
      }
    };

    const onMessage = (e: MessageEvent) => {
      // Only trust messages from a youtube.com frame.
      let host = '';
      try {
        host = new URL(e.origin).hostname;
      } catch {
        return;
      }
      if (!/(^|\.)youtube\.com$/.test(host)) return;
      if (typeof e.data !== 'string') return;

      let msg: any;
      try {
        msg = JSON.parse(e.data);
      } catch {
        return;
      }

      // Share what the player reports with the dock + media keys (ytTransport).
      const info = msg?.info;
      if (info && typeof info === 'object') {
        const patch: Record<string, unknown> = {};
        if (typeof info.currentTime === 'number') patch.currentTime = info.currentTime;
        if (typeof info.duration === 'number' && info.duration > 0) patch.duration = info.duration;
        const vd = info.videoData;
        if (vd && typeof vd === 'object') {
          if (typeof vd.title === 'string' && vd.title) patch.title = vd.title;
          if (typeof vd.author === 'string') patch.channel = vd.author;
          if (typeof vd.video_id === 'string') patch.videoId = vd.video_id;
        }
        if (typeof info.playerState === 'number') {
          if (info.playerState === 1) {
            patch.playing = true;
            patch.owner = 'youtube';
          } else if (info.playerState === 2 || info.playerState === 0) {
            patch.playing = false;
          }
        }
        publishYt(patch);
      }

      const state =
        msg?.info?.playerState ?? (msg?.event === 'onStateChange' ? msg?.info : undefined);
      if (typeof state !== 'number') return;

      if (state === 1) {
        // Playing (or a playlist's next clip started) — cancel any pending end.
        clearEnd();
      } else if (state === 0) {
        clearEnd();
        if (item.kind === 'playlist') {
          // Might be a between-clips ENDED; a next-clip PLAYING cancels this.
          endTimer = window.setTimeout(() => onEndedRef.current(), END_GRACE_MS);
        } else {
          // Single video: the end is the end. Hand off now (before any auto-replay).
          onEndedRef.current();
        }
      }
    };
    window.addEventListener('message', onMessage);

    // Register with the player so it starts sending infoDelivery updates.
    const register = () => {
      iframe.contentWindow?.postMessage(
        JSON.stringify({ event: 'listening', id: item.id, channel: 'widget' }),
        '*'
      );
    };
    iframe.addEventListener('load', register);
    // In case the iframe already loaded before this listener attached.
    const kick = window.setTimeout(register, 800);

    // The dock + media keys drive the player through this (IFrame API commands).
    publishYt({
      active: true,
      playing: resumeFor ? resumeFor.playing : true,
      owner: 'youtube',
      title: item.name,
      channel: '',
      videoId: item.kind === 'video' ? item.ytId : resumeFor?.videoId ?? '',
      currentTime: resumeFor?.start ?? 0,
      duration: 0,
    });
    setYtSender((func: YtFunc, args: unknown[]) => {
      iframe.contentWindow?.postMessage(
        JSON.stringify({ event: 'command', func, args, id: item.id, channel: 'widget' }),
        'https://www.youtube.com'
      );
    });

    return () => {
      setYtSender(null);
      resetYt();
      window.removeEventListener('message', onMessage);
      iframe.removeEventListener('load', register);
      clearTimeout(kick);
      clearEnd();
    };
  }, [item?.id]);

  if (!item) {
    return (
      <div className="h-full flex flex-col items-center justify-center gap-3 bg-brutal-black text-brutal-white/30">
        <Youtube size={44} />
        <p className="font-mono text-[10px] uppercase tracking-widest">NO_YOUTUBE_SELECTED</p>
        <p className="font-mono text-[9px] uppercase tracking-widest opacity-60">
          DOUBLE-CLICK A YOUTUBE ICON
        </p>
      </div>
    );
  }

  return (
    <div className="h-full flex flex-col bg-brutal-black text-brutal-white">
      {/* Stage — the embedded YouTube player fills the frame (16:9 letterboxed). */}
      <div className="relative flex-1 min-h-0 bg-black flex items-center justify-center overflow-hidden">
        <iframe
          key={item.id}
          ref={iframeRef}
          title={item.name}
          src={youTubeEmbedUrl(item, resumeFor ? resumeFor.playing : true, resumeFor ?? undefined)}
          className="w-full h-full border-0"
          allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
          allowFullScreen
          referrerPolicy="strict-origin-when-cross-origin"
        />
      </div>

      {/* Title bar with the kind badge and the always-there YouTube fallback link. */}
      {!compact && <div className="shrink-0 border-t-4 border-brutal-white bg-brutal-black p-2 flex items-center gap-2">
        {item.kind === 'playlist' ? (
          <ListVideo size={12} className="shrink-0 text-brutal-neon" />
        ) : (
          <Youtube size={12} className="shrink-0 text-brutal-neon" />
        )}
        <span className="flex-1 min-w-0 font-mono text-[10px] uppercase truncate">{item.name}</span>
        <span className="shrink-0 font-mono text-[8px] uppercase px-1 border border-brutal-white/40 text-brutal-white/60">
          {item.kind === 'playlist' ? 'LIST' : 'VID'}
        </span>
        <a
          href={youTubeWatchUrl(item)}
          target="_blank"
          rel="noreferrer"
          title="OPEN_ON_YOUTUBE (if embedding is blocked)"
          className="shrink-0 flex items-center gap-1 px-2 py-1 border-2 border-brutal-white/40 hover:bg-brutal-neon hover:text-brutal-black hover:border-brutal-black transition-colors font-mono text-[8px] uppercase"
        >
          <ExternalLink size={11} strokeWidth={3} /> YOUTUBE
        </a>
        {onPin && (
          <button
            type="button"
            onClick={onPin}
            title="Pin the player to the desktop"
            className="shrink-0 flex items-center gap-1 px-2 py-1 border-2 border-brutal-white/40 hover:bg-brutal-neon hover:text-brutal-black hover:border-brutal-black transition-colors font-mono text-[8px] uppercase"
          >
            <Pin size={11} strokeWidth={3} /> PIN
          </button>
        )}
      </div>}
    </div>
  );
};
