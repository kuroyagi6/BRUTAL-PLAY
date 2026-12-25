// RADAR: scans the library's artists against Deezer and reports tracks by those
// artists that the library appears to lack, plus adjacent artists with nothing
// in the library at all.
//
// Contained on purpose, like useArtistProfile before it: it composes the pure
// resolver (services/recommend) with the IPC transport and a localStorage cache,
// and touches nothing in the audio engine or the player's return shape. The UI
// (RadarView, DesktopWidgets) is the only consumer.
//
// OFF unless `enabled`: a scan sends every scanned artist name to Deezer, which
// is the user's call to make — same bargain as the artist-photo lookup.
//
// Scans run in the BACKGROUND while enabled: a few of the least-recently-checked
// artists every BACKGROUND_EVERY_MS, so the report keeps changing and slowly
// covers the whole library instead of the same top 40 forever. Results are kept
// per artist (SCANS_KEY) and the report is collated from all of them. The
// RESCAN button runs a bigger batch right away.
import React from 'react';
import type { Track } from '../types';
import { makeFlagHook } from './useLocalFlag';
import { normalizeArtist } from '../utils/artistCredits';
import {
  scanArtist,
  collateScans,
  staleCandidates,
  byNewest,
  RADAR_VERSION,
  type ArtistScan,
  type JsonGetter,
  type RelatedArtist,
  type SuggestedTrack,
} from '../services/recommend';

/** The opt-in that gates every RADAR request. Default OFF. */
export const useOnlineRadar = makeFlagHook('brutal-onlineRadar');

const REPORT_KEY = 'brutal-radar-report';
/** Per-artist scan results, so background batches add up instead of replacing. */
const SCANS_KEY = 'brutal-radar-scans';
/** Background cadence and size. ~8 artists x ~3.4s = under a minute of work. */
export const BACKGROUND_EVERY_MS = 20 * 60 * 1000;
const BACKGROUND_FIRST_MS = 30 * 1000;
const BACKGROUND_BATCH = 8;
/** An artist is re-checked once its scan is this old. */
const FRESH_MS = 3 * 24 * 3600 * 1000;
/** Per artist, keep only the newest suggestions — bounds localStorage. */
const KEEP_PER_ARTIST = 20;

interface StoredScans {
  v: number;
  /** normalizeArtist(name) -> when it was scanned and what came back. */
  scans: Record<string, { at: number; scan: ArtistScan }>;
}
const DISMISSED_KEY = 'brutal-radar-dismissed';

/** How many artists one scan covers. */
export const SCAN_LIMIT = 40;

/**
 * Seconds one artist costs. iTunes allows ~20 calls/minute and RADAR sends it
 * one request per artist, so the 3.1s throttle in httpGet.cjs — not the network
 * — sets the pace. The Deezer half adds ~0.25s. Used only to show an estimate,
 * because a two-minute scan with no ETA reads as a hang.
 */
export const SECONDS_PER_ARTIST = 3.4;

/** Rough wall-clock estimate for scanning `n` artists, as "2 MIN" / "45 SEC". */
export function scanEta(n: number): string {
  const secs = Math.round(n * SECONDS_PER_ARTIST);
  return secs < 90 ? `${secs} SEC` : `${Math.round(secs / 60)} MIN`;
}

export interface RadarReport {
  v: number;
  /** When the scan finished (epoch ms). */
  at: number;
  /** How many artists were scanned. */
  scanned: number;
  /** Artists Deezer had no exact match for — reported, not an error. */
  notFound: string[];
  tracks: SuggestedTrack[];
  artists: RelatedArtist[];
}

export interface ScanProgress {
  done: number;
  total: number;
  /** The artist currently being looked up. */
  current: string;
}

export interface UseRadar {
  report: RadarReport | null;
  scanning: boolean;
  progress: ScanProgress | null;
  /** 'offline' when the Electron bridge is missing, else a message, else null. */
  error: string | null;
  scan: () => void;
  cancel: () => void;
  /** Hide one suggestion for good. */
  dismiss: (id: string) => void;
  dismissed: Set<string>;
  /** Un-hide everything and drop the cached report. */
  reset: () => void;
  /** The report minus dismissed rows — what the UI should render. */
  visible: { tracks: SuggestedTrack[]; artists: RelatedArtist[] };
}

/** The IPC-backed JSON getter; undefined outside Electron (browser preview). */
function bridgeGetter(): JsonGetter | undefined {
  const api = (window as any).electronAPI;
  return api?.httpGetJson ? (url: string) => api.httpGetJson(url) : undefined;
}

function readReport(): RadarReport | null {
  try {
    const raw = localStorage.getItem(REPORT_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as RadarReport;
    // A report written by an older format is a MISS, not an answer.
    return parsed && parsed.v === RADAR_VERSION ? parsed : null;
  } catch {
    return null;
  }
}

function readScans(): StoredScans['scans'] {
  try {
    const raw = localStorage.getItem(SCANS_KEY);
    const parsed = raw ? (JSON.parse(raw) as StoredScans) : null;
    return parsed && parsed.v === RADAR_VERSION ? parsed.scans ?? {} : {};
  } catch {
    return {};
  }
}

function writeScans(scans: StoredScans['scans']) {
  try {
    localStorage.setItem(SCANS_KEY, JSON.stringify({ v: RADAR_VERSION, scans }));
  } catch {
    /* quota — this session still has them in memory */
  }
}

/** The report the UI reads, folded from every stored artist scan. */
function buildReport(scans: StoredScans['scans'], tracks: Track[]): RadarReport | null {
  const entries = Object.values(scans);
  if (entries.length === 0) return null;
  const { tracks: outTracks, artists } = collateScans(entries.map((e) => e.scan), tracks);
  return {
    v: RADAR_VERSION,
    at: Math.max(...entries.map((e) => e.at)),
    scanned: entries.length,
    notFound: entries.filter((e) => e.scan.notFound).map((e) => e.scan.artist),
    tracks: outTracks,
    artists,
  };
}

function readDismissed(): Set<string> {
  try {
    const raw = localStorage.getItem(DISMISSED_KEY);
    return new Set(raw ? (JSON.parse(raw) as string[]) : []);
  } catch {
    return new Set();
  }
}

export function useRadar(tracks: Track[], enabled: boolean): UseRadar {
  const [report, setReport] = React.useState<RadarReport | null>(
    () => buildReport(readScans(), tracks) ?? readReport()
  );
  const [scanning, setScanning] = React.useState(false);
  const [progress, setProgress] = React.useState<ScanProgress | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const [dismissed, setDismissed] = React.useState<Set<string>>(readDismissed);

  // Set by cancel() and read between artists, so a 40-artist scan stops within
  // one request instead of running to completion in the background.
  const cancelled = React.useRef(false);
  // The library, read at scan time rather than closed over, so a scan started
  // before an import finishes still diffs against the finished library.
  const tracksRef = React.useRef(tracks);
  tracksRef.current = tracks;

  // Per-artist results; the report is derived from these + the live library.
  const scansRef = React.useRef<StoredScans['scans']>(readScans());
  const running = React.useRef(false);

  const runBatch = React.useCallback(
    (limit: number, freshMs: number, quiet: boolean) => {
      if (!enabled || running.current) return;
      const get = bridgeGetter();
      if (!get) {
        if (!quiet) setError('offline');
        return;
      }
      const scannedAt: Record<string, number> = {};
      for (const [k, v] of Object.entries(scansRef.current as StoredScans['scans'])) scannedAt[k] = v.at;
      const candidates = staleCandidates(tracksRef.current, scannedAt, limit, freshMs);
      if (candidates.length === 0) {
        if (!quiet && Object.keys(scansRef.current).length === 0) setError('no artists in the library to scan');
        return;
      }

      running.current = true;
      cancelled.current = false;
      setScanning(true);
      setError(null);
      setProgress({ done: 0, total: candidates.length, current: candidates[0] });

      (async () => {
        let failures = 0;
        try {
          for (let i = 0; i < candidates.length; i++) {
            if (cancelled.current) break;
            const artist = candidates[i];
            setProgress({ done: i, total: candidates.length, current: artist });
            try {
              const s = await scanArtist(artist, tracksRef.current, get, { topLimit: 50 });
              s.missing = [...s.missing].sort(byNewest).slice(0, KEEP_PER_ARTIST);
              scansRef.current = { ...scansRef.current, [normalizeArtist(artist)]: { at: Date.now(), scan: s } };
              // Publish as we go, so the widget changes during a scan.
              setReport(buildReport(scansRef.current, tracksRef.current));
            } catch {
              // One artist failing must not lose the rest. Not stored, so it is
              // retried next batch.
              failures++;
            }
          }
          // Forget artists no longer in the library.
          const live = new Set(tracksRef.current.map((t) => normalizeArtist(t.artist || '')));
          const kept: StoredScans['scans'] = {};
          for (const [k, v] of Object.entries(scansRef.current as StoredScans['scans'])) if (live.has(k)) kept[k] = v;
          scansRef.current = kept;
          writeScans(kept);
          setReport(buildReport(kept, tracksRef.current));
          if (failures === candidates.length && !quiet) setError('scan failed — check the network');
        } finally {
          running.current = false;
          setScanning(false);
          setProgress(null);
        }
      })();
    },
    [enabled]
  );

  /** RESCAN: a full batch now, stalest artists first, ignoring freshness. */
  const scan = React.useCallback(() => runBatch(SCAN_LIMIT, 0, false), [runBatch]);

  // Background: a small batch shortly after start, then on a timer.
  React.useEffect(() => {
    if (!enabled) return;
    const tick = () => runBatch(BACKGROUND_BATCH, FRESH_MS, true);
    const first = window.setTimeout(tick, BACKGROUND_FIRST_MS);
    const every = window.setInterval(tick, BACKGROUND_EVERY_MS);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(every);
    };
  }, [enabled, runBatch]);

  // Library changed (import, delete): re-diff without any network.
  React.useEffect(() => {
    if (Object.keys(scansRef.current).length === 0) return;
    setReport(buildReport(scansRef.current, tracks));
  }, [tracks]);

  const cancel = React.useCallback(() => {
    cancelled.current = true;
  }, []);

  const dismiss = React.useCallback((id: string) => {
    setDismissed((prev) => {
      const next = new Set(prev);
      next.add(id);
      try {
        localStorage.setItem(DISMISSED_KEY, JSON.stringify([...next]));
      } catch {
        /* ignore */
      }
      return next;
    });
  }, []);

  const reset = React.useCallback(() => {
    cancelled.current = true;
    scansRef.current = {};
    setReport(null);
    setDismissed(new Set());
    setError(null);
    try {
      localStorage.removeItem(REPORT_KEY);
      localStorage.removeItem(DISMISSED_KEY);
      localStorage.removeItem(SCANS_KEY);
    } catch {
      /* ignore */
    }
  }, []);

  const visible = React.useMemo(
    () => ({
      tracks: (report?.tracks ?? []).filter((t) => !dismissed.has(t.id)),
      artists: (report?.artists ?? []).filter((a) => !dismissed.has(`artist:${a.id}`)),
    }),
    [report, dismissed]
  );

  return { report, scanning, progress, error, scan, cancel, dismiss, dismissed, reset, visible };
}
