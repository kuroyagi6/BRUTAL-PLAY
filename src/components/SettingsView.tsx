import React from 'react';
import { Keyboard, Trash2, RotateCcw, HardDrive, ListMusic, Copy, Monitor, Tablet, Smartphone, Folder, FolderPlus, Image as ImageIcon, Wifi, Globe, ShieldCheck, ShieldOff, LogOut, Cable, Zap, Users, KeyRound, X as XIcon } from 'lucide-react';
import type { WireShape, WireCurrent } from './WiresLayer';
import { useOnlineArtist } from '../hooks/useOnlineArtist';
import { useOnlineLyrics, useAutoLyrics } from '../hooks/useOnlineLyrics';
import { useAutoTags } from '../tags/useTagAutoFill';
import { useGeniusMeaning, useGeniusToken } from '../hooks/useGenius';
import { useYtKey } from '../youtube/useYtKey';
import { countMeanings, clearMeanings } from '../services/dbService';
import { useOnlineRadar } from '../hooks/useRadar';
import { useOnlineExplicit } from '../hooks/useExplicitDetect';
import { useArtistPrefetch } from '../hooks/useArtistPrefetch';
import { useArtistImages } from '../hooks/useArtistImages';
import type { RemoteStatus, RemoteDevice } from '../remote/useRemoteServer';
import { VISUALIZER_MODES, VisualizerMode } from './Visualizer';
import { formatSize, formatTime } from '../utils/format';
import { FONT_PRESETS } from '../theme/fontPresets';
import { Lang } from '../i18n/strings';
import { usePlayer } from '../player/PlayerContext';
import { BackupSection } from '../backup/BackupSection';

const LANG_OPTIONS: { id: Lang; label: string }[] = [
  { id: 'ru', label: 'РУССКИЙ' },
  { id: 'en', label: 'ENGLISH' },
  { id: 'mixed', label: 'RU · EN' },
];

const ACCENT_PRESETS = [
  { name: 'GREEN', value: '#00FF41' },
  { name: 'BLUE', value: '#0055FF' },
  { name: 'CYAN', value: '#00E5FF' },
  { name: 'PINK', value: '#FF0080' },
  { name: 'ORANGE', value: '#FF5500' },
  { name: 'YELLOW', value: '#FFD400' },
  { name: 'PURPLE', value: '#9D00FF' },
  { name: 'RED', value: '#FF2222' },
];

const SPEED_PRESETS = [0.5, 0.75, 1, 1.25, 1.5, 2];
const SLEEP_PRESETS = [15, 30, 60];
const ZOOM_PRESETS = [0.8, 0.9, 1, 1.1, 1.25];

type ViewMode = 'desktop' | 'tablet' | 'mobile';
const VIEW_OPTIONS: { id: ViewMode; label: string; icon: React.ReactNode }[] = [
  { id: 'desktop', label: 'DESKTOP', icon: <Monitor size={16} /> },
  { id: 'tablet', label: 'TABLET', icon: <Tablet size={16} /> },
  { id: 'mobile', label: 'MOBILE', icon: <Smartphone size={16} /> },
];

// Cable routing, previewed with the same shape the desktop actually draws — a
// label alone ("CURVED"/"STRAIGHT") doesn't show what you're picking.
const WIRE_SHAPE_OPTIONS: { id: WireShape; label: string; d: string }[] = [
  { id: 'curved', label: 'CURVED', d: 'M 3 16 C 15 16, 21 6, 33 6' },
  { id: 'straight', label: 'STRAIGHT', d: 'M 3 16 L 33 6' },
];

const WIRE_CURRENT_OPTIONS: { id: WireCurrent; label: string; icon: React.ReactNode }[] = [
  { id: 'bolt', label: 'BOLT', icon: <Zap size={16} /> },
  { id: 'quiet', label: 'QUIET', icon: <Cable size={16} /> },
];

// Settings as a desktop window (was a modal overlay). Renders the content that
// fills a BrutalWindow; the window frame supplies the title bar + close/minimize.
interface SettingsViewProps {
  setShowShortcuts: (show: boolean) => void;
  theme: 'dark' | 'light';
  toggleTheme: () => void;
  visualizerMode: VisualizerMode;
  setVisualizerMode: (mode: VisualizerMode) => void;
  watchFolders: boolean;
  setWatchFolders: (v: boolean) => void;
  stationsEnabled: boolean;
  setStationsEnabled: (v: boolean) => void;
  youtubeEnabled: boolean;
  setYoutubeEnabled: (v: boolean) => void;
  cloudEnabled: boolean;
  setCloudEnabled: (v: boolean) => void;
  /** Detected cloud roots, for the toggle's status line. */
  cloudSourceCount: number;
  cloudScanning: boolean;
  cloudScanned: boolean;
  remoteEnabled: boolean;
  setRemoteEnabled: (v: boolean) => void;
  remoteStatus: RemoteStatus | null;
  remoteDevices: RemoteDevice[];
  onTrustDevice: (id: string, trusted: boolean) => void;
  onKickDevice: (id: string) => void;
  dynamicTheme: boolean;
  setDynamicTheme: (v: boolean) => void;
  accentColor: string | null;
  setAccentColor: (c: string | null) => void;
  fontPreset: string;
  setFontPreset: (id: string) => void;
  lang: Lang;
  setLang: (l: Lang) => void;
  viewMode: ViewMode;
  setViewMode: (v: ViewMode) => void;
  zoom: number;
  setZoom: (z: number) => void;
  wireShape: WireShape;
  setWireShape: (s: WireShape) => void;
  wireCurrent: WireCurrent;
  setWireCurrent: (c: WireCurrent) => void;
  /** Show the POP OUT (own window) button in window title bars. Off by default. */
  popOutButton?: boolean;
  setPopOutButton?: (v: boolean) => void;
  onOpenBackgrounds: () => void;
  folders: { path: string; count: number }[];
  onAddFolder: () => void;
  trackCount: number;
  onResetLayout: () => void;
  onClearLibrary: () => void;
  onResetSettings: () => void;
  onRemoveDuplicates: () => Promise<number>;
}

function timeAgo(ts: number): string {
  const s = Math.max(0, Math.round((Date.now() - ts) / 1000));
  if (s < 5) return 'NOW';
  if (s < 60) return `${s}S AGO`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m}M AGO`;
  const h = Math.round(m / 60);
  return `${h}H AGO`;
}

// ── Settings building blocks ────────────────────────────────────────────────
// Settings is seven short pages instead of one long stack. A rail on the left
// picks the page; on a narrow window it becomes a tab row across the top.
// Rows are quiet (label + one plain sentence + a control on the right); the
// playful parts are the controls that do or show something: stamp switches,
// keys, and live previews.

type PageId = 'playback' | 'online' | 'sources' | 'look' | 'desktop' | 'remote' | 'system';

const PAGES: { id: PageId; label: string; ru: string }[] = [
  { id: 'playback', label: 'PLAYBACK', ru: 'ЗВУК' },
  { id: 'online', label: 'ONLINE', ru: 'СЕТЬ' },
  { id: 'sources', label: 'SOURCES', ru: 'ИСТОЧНИКИ' },
  { id: 'look', label: 'LOOK', ru: 'ВИД' },
  { id: 'desktop', label: 'DESKTOP', ru: 'СТОЛ' },
  { id: 'remote', label: 'PHONE REMOTE', ru: 'ПУЛЬТ' },
  { id: 'system', label: 'SYSTEM', ru: 'СИСТЕМА' },
];

// Remembered for as long as the app is open, so closing and reopening
// Settings lands on the page you were last on.
let lastPage: PageId = 'playback';
const PAGE_EVENT = 'brutal-settings-page';

/** Make Settings show a page: now if it's open, or when it next opens. */
export function requestSettingsPage(p: PageId) {
  lastPage = p;
  window.dispatchEvent(new CustomEvent(PAGE_EVENT, { detail: p }));
}

/** On/off switch. Thumps in only when the user turns it on, not on mount. */
function Stamp({ on, onChange, label, disabled = false }: { on: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  const [thump, setThump] = React.useState<boolean>(false);
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      onClick={() => {
        if (!on) setThump(true);
        onChange(!on);
      }}
      onAnimationEnd={() => setThump(false)}
      className={`set-stamp disabled:opacity-40 ${thump ? 'set-stamp-thump' : ''}`}
    >
      {on ? 'ON' : 'OFF'}
    </button>
  );
}

/** A setting: label and one plain sentence on the left, its control on the right. */
function Row({ title, desc, children, nested = false }: { title: React.ReactNode; desc?: React.ReactNode; children?: React.ReactNode; nested?: boolean; key?: string }) {
  return (
    <div className={`flex items-center gap-4 py-3 pr-5 border-b border-brutal-white/15 ${nested ? 'pl-9' : 'pl-5'}`}>
      <div className="flex-1 min-w-0">
        <p className="text-xs font-medium uppercase tracking-[0.06em] flex items-center gap-2">
          {nested && <span className="w-2 h-px bg-brutal-white/40 shrink-0" aria-hidden />}
          {title}
        </p>
        {desc && <div className="mt-0.5 text-xs text-brutal-white/50 leading-snug">{desc}</div>}
      </div>
      {children}
    </div>
  );
}

function ToggleRow({ title, desc, on, onChange, nested = false }: { title: string; desc?: React.ReactNode; on: boolean; onChange: (v: boolean) => void; nested?: boolean }) {
  return (
    <Row title={title} desc={desc} nested={nested}>
      <Stamp on={on} onChange={onChange} label={title} />
    </Row>
  );
}

/** Sub-heading inside a page, marked with a short accent bar. */
function Sub({ children, danger = false }: { children: React.ReactNode; danger?: boolean }) {
  return (
    <div className={`flex items-center gap-2 px-5 pt-5 pb-2 text-[11px] uppercase tracking-[0.15em] ${danger ? 'text-red-500' : 'text-brutal-white/50'}`}>
      <span className={`w-2.5 h-[3px] shrink-0 ${danger ? 'bg-red-600' : 'bg-brutal-neon'}`} aria-hidden />
      {children}
    </div>
  );
}

/** Segmented picker: one connected strip of options. */
function Seg({ options, isOn, onPick }: { options: { key: string; label: string }[]; isOn: (key: string) => boolean; onPick: (key: string) => void }) {
  return (
    <div className="flex shrink-0 border border-brutal-white/30">
      {options.map((o, i) => {
        const on = isOn(o.key);
        return (
          <button
            key={o.key}
            type="button"
            aria-pressed={on}
            onClick={() => onPick(o.key)}
            className={`px-2 py-1 text-[11px] uppercase tabular-nums whitespace-nowrap transition-colors ${i ? 'border-l border-brutal-white/20' : ''} ${
              on ? 'bg-brutal-white text-brutal-black' : 'text-brutal-white/60 hover:text-brutal-white'
            }`}
          >
            {o.label}
          </button>
        );
      })}
    </div>
  );
}

/** Thin slider with its value beside it. The fill is the element's own background. */
function Slider({ value, min, max, step = 1, onChange, readout, label }: { value: number; min: number; max: number; step?: number; onChange: (v: number) => void; readout: string; label: string }) {
  const pct = ((value - min) / (max - min)) * 100;
  return (
    <div className="flex items-center gap-3 shrink-0">
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={label}
        onChange={(e: { target: { value: string } }) => onChange(Number(e.target.value))}
        className="brutal-slider brutal-slider-sm w-32 @lg:w-40 h-2 border border-brutal-white/40 appearance-none cursor-pointer"
        style={{
          ['--track-h' as string]: '6px',
          background: `linear-gradient(to right, var(--brutal-white) ${pct}%, transparent ${pct}%)`,
        }}
      />
      <span className="w-10 text-right text-xs tabular-nums">{readout}</span>
    </div>
  );
}

export function SettingsView({
  setShowShortcuts,
  theme,
  toggleTheme,
  visualizerMode,
  setVisualizerMode,
  watchFolders,
  setWatchFolders,
  stationsEnabled,
  setStationsEnabled,
  youtubeEnabled,
  setYoutubeEnabled,
  cloudEnabled,
  setCloudEnabled,
  cloudSourceCount,
  cloudScanning,
  cloudScanned,
  remoteEnabled,
  setRemoteEnabled,
  remoteStatus,
  remoteDevices,
  onTrustDevice,
  onKickDevice,
  dynamicTheme,
  setDynamicTheme,
  accentColor,
  setAccentColor,
  fontPreset,
  setFontPreset,
  lang,
  setLang,
  viewMode,
  setViewMode,
  zoom,
  setZoom,
  wireShape,
  setWireShape,
  wireCurrent,
  setWireCurrent,
  popOutButton = false,
  setPopOutButton,
  onOpenBackgrounds,
  folders,
  onAddFolder,
  trackCount,
  onResetLayout,
  onClearLibrary,
  onResetSettings,
  onRemoveDuplicates,
}: SettingsViewProps) {
  // Playback settings come from the player context; everything else here is
  // App-level config (theme, language, folders, remote) and stays as props.
  const {
    volume, setVolume, playbackRate, setPlaybackRate,
    crossfade, setCrossfade, normalizeVolume, setNormalizeVolume,
    streamPlayback, setStreamPlayback, sleepDeadline, setSleepTimer, diskUsage,
  } = usePlayer();
  const { playlist } = usePlayer();
  const [onlineArtist, setOnlineArtist] = useOnlineArtist();
  const [onlineLyrics, setOnlineLyrics] = useOnlineLyrics();
  // Its own opt-in, read straight from the flag hook — no prop threading needed,
  // and the RADAR window sees the change immediately via the hook's event.
  const [onlineRadar, setOnlineRadar] = useOnlineRadar();
  const [onlineExplicit, setOnlineExplicit] = useOnlineExplicit();
  const [autoLyrics, setAutoLyrics] = useAutoLyrics();
  const [autoTags, setAutoTags] = useAutoTags();
  // Lyric MEANINGS (Genius annotations) — its own opt-in AND the user's own
  // token, since Genius is the one lookup here that needs a credential.
  const [geniusMeaning, setGeniusMeaning] = useGeniusMeaning();
  const [geniusToken, setGeniusToken] = useGeniusToken();
  const [tokenDraft, setTokenDraft] = React.useState<string>('');
  const [tokenShown, setTokenShown] = React.useState<boolean>(false);
  // YouTube search: the user's own Data API key is the whole opt-in.
  const [ytKey, setYtKey] = useYtKey();
  const [ytKeyDraft, setYtKeyDraft] = React.useState<string>('');
  const [ytKeyShown, setYtKeyShown] = React.useState<boolean>(false);
  // How many songs have meanings stored for offline use. Null until read.
  const [meaningCount, setMeaningCount] = React.useState<number | null>(null);
  React.useEffect(() => {
    if (!geniusMeaning) return;
    let cancelled = false;
    countMeanings()
      .then((n: number) => !cancelled && setMeaningCount(n))
      .catch(() => !cancelled && setMeaningCount(0));
    return () => {
      cancelled = true;
    };
  }, [geniusMeaning]);
  // The library-wide photo walk that fills the cache Spotlight reads.
  const prefetch = useArtistPrefetch(playlist);
  const artistImages = useArtistImages(onlineArtist);
  const [confirmAction, setConfirmAction] = React.useState<null | 'library' | 'settings'>(null);
  const [now, setNow] = React.useState(Date.now());
  const [dupResult, setDupResult] = React.useState<string | null>(null);

  // Tick every second while a sleep timer is running so the countdown stays live.
  React.useEffect(() => {
    if (!sleepDeadline) return;
    setNow(Date.now());
    const iv = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(iv);
  }, [sleepDeadline]);

  const sleepRemaining = sleepDeadline ? Math.max(0, Math.round((sleepDeadline - now) / 1000)) : null;

  const [page, setPageState] = React.useState<PageId>(lastPage);
  const setPage = (p: PageId) => {
    lastPage = p;
    setPageState(p);
  };
  React.useEffect(() => {
    const on = (e: Event) => setPageState((e as CustomEvent<PageId>).detail);
    window.addEventListener(PAGE_EVENT, on);
    return () => window.removeEventListener(PAGE_EVENT, on);
  }, []);
  const current = PAGES.find((p) => p.id === page) ?? PAGES[0];
  // How many online lookups are switched on: shown on the ONLINE tab so what
  // leaves this computer is visible without opening the page.
  const onlineOn = [onlineArtist, onlineLyrics, geniusMeaning, !!ytKey, onlineRadar, onlineExplicit].filter(Boolean).length;
  const badge = (id: PageId): string | null =>
    id === 'online' ? (onlineOn ? `${onlineOn} ON` : null) : id === 'remote' ? (remoteEnabled ? 'ON' : null) : null;

  // The one real action a page has, as a key in its header.
  const headerAction =
    page === 'look' ? (
      <button type="button" onClick={onOpenBackgrounds} className="set-key">
        <ImageIcon size={14} /> BACKGROUNDS
      </button>
    ) : page === 'sources' ? (
      <button type="button" onClick={onAddFolder} className="set-key">
        <FolderPlus size={14} /> ADD FOLDER
      </button>
    ) : page === 'system' ? (
      <button type="button" onClick={() => setShowShortcuts(true)} className="set-key">
        <Keyboard size={14} /> SHORTCUTS
      </button>
    ) : null;

  const tile = (on: boolean) =>
    `set-tile flex flex-col items-center justify-center gap-1.5 p-2.5 text-[11px] uppercase tracking-[0.1em] transition-colors ${
      on ? 'border-2 border-brutal-white text-brutal-white bg-brutal-white/[0.07]' : 'border border-brutal-white/25 text-brutal-white/60 hover:text-brutal-white hover:border-brutal-white/60'
    }`;

  return (
    // `@container`: the layout measures THIS window, not the screen, so the
    // rail appears when the Settings window is wide enough, maximized or not.
    <div className="@container h-full bg-brutal-black">
      <div className="h-full flex flex-col @lg:flex-row min-h-0">
        <nav
          aria-label="Settings pages"
          className="shrink-0 flex @lg:flex-col overflow-x-auto overflow-y-hidden no-scrollbar border-b @lg:border-b-0 @lg:border-r border-brutal-white/20 @lg:w-40 @lg:py-3"
        >
          {PAGES.map((p) => {
            const on = p.id === page;
            const b = badge(p.id);
            return (
              <button
                key={p.id}
                type="button"
                aria-current={on ? 'page' : undefined}
                onClick={() => setPage(p.id)}
                className={`flex items-center justify-between gap-3 whitespace-nowrap px-3 py-2 text-[11px] uppercase tracking-[0.12em] text-left border-b-[3px] @lg:border-b-0 @lg:border-l-[3px] transition-colors ${
                  on ? 'border-brutal-white text-brutal-white bg-brutal-white/[0.06]' : 'border-transparent text-brutal-white/55 hover:text-brutal-white'
                }`}
              >
                {p.label}
                {b && <span className="text-[10px] text-brutal-neon tracking-normal">{b}</span>}
              </button>
            );
          })}
        </nav>

        <div className="flex-1 min-w-0 min-h-0 overflow-y-auto custom-scrollbar pb-6">
          <div className="flex items-center gap-3 px-5 pt-4 pb-3 border-b-[3px] border-brutal-white">
            <h2 className="font-display text-2xl uppercase leading-none truncate">{current.label}</h2>
            <span className="set-tag">{current.ru}</span>
            <span className="flex-1" />
            {headerAction}
          </div>

          {page === 'playback' && (
            <>
              <Row title="VOLUME">
                <Slider
                  label="Volume"
                  value={Math.round(volume * 100)}
                  min={0}
                  max={100}
                  onChange={(v: number) => setVolume(v / 100)}
                  readout={`${Math.round(volume * 100)}%`}
                />
              </Row>
              <Row title="SPEED">
                <Seg
                  options={SPEED_PRESETS.map((s) => ({ key: String(s), label: s === 1 ? '1×' : String(s) }))}
                  isOn={(k: string) => playbackRate === Number(k)}
                  onPick={(k: string) => setPlaybackRate(Number(k))}
                />
              </Row>
              <Row title="CROSSFADE" desc="Blend the end of one song into the next.">
                <Slider
                  label="Crossfade"
                  value={crossfade}
                  min={0}
                  max={10}
                  onChange={setCrossfade}
                  readout={crossfade === 0 ? 'OFF' : `${crossfade}s`}
                />
              </Row>
              <ToggleRow title="NORMALIZE VOLUME" desc="Even out loud and quiet songs." on={normalizeVolume} onChange={setNormalizeVolume} />
              <ToggleRow
                title="STREAM FROM DISK"
                desc="Songs start instantly and use little memory. Off loads each whole song first: slower to start, instant seeking."
                on={streamPlayback}
                onChange={setStreamPlayback}
              />
              <Row
                title="SLEEP TIMER"
                desc={
                  sleepRemaining !== null ? (
                    <span className="text-brutal-neon">Stops in {formatTime(sleepRemaining)}.</span>
                  ) : (
                    'Stop playback after a while.'
                  )
                }
              >
                <Seg
                  options={[{ key: 'off', label: 'Off' }, ...SLEEP_PRESETS.map((m) => ({ key: String(m), label: `${m} min` }))]}
                  isOn={(k: string) => k === 'off' && sleepDeadline === null}
                  onPick={(k: string) => setSleepTimer(k === 'off' ? null : Number(k))}
                />
              </Row>
            </>
          )}

          {page === 'online' && (
            <>
              <p className="px-5 pt-3 pb-1 text-xs text-brutal-white/50 leading-snug">
                Each of these sends something off this computer, so all of them stay off until you turn them on.
              </p>
              <ToggleRow
                title="ARTIST PROFILES"
                desc="Photos from Deezer, bios from MusicBrainz and Wikipedia. Sends artist names."
                on={onlineArtist}
                onChange={setOnlineArtist}
              />
              {onlineArtist && (
                <Row
                  nested
                  title="FETCH ALL ARTIST PHOTOS"
                  desc={
                    prefetch.running ? (
                      <div className="text-brutal-neon">
                        <div className="flex items-center justify-between mb-1">
                          <span className="truncate pr-2">{prefetch.current ?? '…'}</span>
                          <span className="shrink-0 tabular-nums">
                            {prefetch.done}/{prefetch.total}
                          </span>
                        </div>
                        <div className="h-1 bg-brutal-white/10">
                          <div
                            className="h-full bg-brutal-neon transition-[width] duration-200"
                            style={{ width: `${prefetch.total ? (prefetch.done / prefetch.total) * 100 : 0}%` }}
                          />
                        </div>
                      </div>
                    ) : prefetch.error === 'offline' ? (
                      'Not available here; needs the desktop app.'
                    ) : prefetch.done > 0 ? (
                      `Done: ${prefetch.done} artists${prefetch.failed > 0 ? `, ${prefetch.failed} failed` : ''}.`
                    ) : (
                      'Looks up each artist once and skips ones already saved.'
                    )
                  }
                >
                  <button type="button" onClick={prefetch.running ? prefetch.stop : prefetch.start} className="set-btn">
                    {prefetch.running ? (
                      <>
                        <XIcon size={12} /> STOP
                      </>
                    ) : (
                      <>
                        <Users size={12} /> FETCH
                        <span className="text-brutal-white/45 tabular-nums">
                          {artistImages.withPhotos}/{artistImages.total || '—'}
                        </span>
                      </>
                    )}
                  </button>
                </Row>
              )}

              <ToggleRow title="SYNCED LYRICS" desc="Time-synced lyrics from LRCLIB. Sends title and artist." on={onlineLyrics} onChange={setOnlineLyrics} />
              {onlineLyrics && (
                <ToggleRow
                  nested
                  title="FETCH AUTOMATICALLY"
                  desc="Look up lyrics for songs that have none, one request per new song."
                  on={autoLyrics}
                  onChange={setAutoLyrics}
                />
              )}

              <ToggleRow
                title="FILL MISSING TAGS"
                desc="Find cover, genre, year and track numbers for songs missing them (iTunes and Deezer). Fills empty fields only, in BRUTAL, never your files. Sends title and artist."
                on={autoTags}
                onChange={setAutoTags}
              />

              <ToggleRow
                title="LYRIC MEANINGS"
                desc="Genius annotations for the playing line. Sends title and artist to Genius."
                on={geniusMeaning}
                onChange={setGeniusMeaning}
              />
              {geniusMeaning && (
                <>
                  <Row
                    nested
                    title={
                      <>
                        <KeyRound size={12} className="shrink-0" /> GENIUS TOKEN
                        <span className={`text-[10px] tracking-normal ${geniusToken ? 'text-brutal-neon' : 'text-brutal-white/40'}`}>
                          {geniusToken ? 'SET' : 'MISSING'}
                        </span>
                      </>
                    }
                    desc="Free from genius.com/api-clients: New client, then Generate access token. The website fields can stay empty. Kept on this computer and sent only to Genius."
                  />
                  <div className="flex gap-2 pl-9 pr-5 py-3 border-b border-brutal-white/15">
                    {geniusToken && !tokenShown ? (
                      <>
                        <span className="flex-1 font-code text-[11px] text-brutal-white/45 truncate self-center">
                          {geniusToken.slice(0, 6)}••••••••{geniusToken.slice(-4)}
                        </span>
                        <button type="button" onClick={() => { setTokenDraft(geniusToken); setTokenShown(true); }} className="set-btn">
                          CHANGE
                        </button>
                        <button type="button" onClick={() => { setGeniusToken(''); setTokenDraft(''); }} className="set-btn">
                          CLEAR
                        </button>
                      </>
                    ) : (
                      <>
                        <input
                          type="password"
                          value={tokenDraft}
                          onChange={(e: { target: { value: string } }) => setTokenDraft(e.target.value)}
                          placeholder="Paste the client access token"
                          aria-label="Genius access token"
                          className="flex-1 min-w-0 bg-brutal-black border border-brutal-white/40 focus:border-brutal-white px-2 py-1 font-code text-[11px] text-brutal-white focus:outline-none"
                        />
                        <button
                          type="button"
                          onClick={() => { setGeniusToken(tokenDraft); setTokenShown(false); }}
                          disabled={!tokenDraft.trim()}
                          className="set-btn"
                        >
                          SAVE
                        </button>
                      </>
                    )}
                  </div>
                  <Row
                    nested
                    title="SAVED FOR OFFLINE"
                    desc={meaningCount === null ? '…' : `${meaningCount} ${meaningCount === 1 ? 'song' : 'songs'} saved, so meanings work without a connection.`}
                  >
                    {!!meaningCount && (
                      <button
                        type="button"
                        onClick={async () => {
                          await clearMeanings();
                          setMeaningCount(0);
                        }}
                        className="set-btn"
                      >
                        CLEAR
                      </button>
                    )}
                  </Row>
                </>
              )}

              <Row
                title={
                  <>
                    <KeyRound size={12} className="shrink-0" /> YOUTUBE SEARCH
                    <span className={`text-[10px] tracking-normal ${ytKey ? 'text-brutal-neon' : 'text-brutal-white/40'}`}>
                      {ytKey ? 'KEY SET' : 'NO KEY'}
                    </span>
                  </>
                }
                desc="Search YouTube from Spotlight (type yt, or press Tab) and the add window. Needs your own free key: at console.cloud.google.com make a project, turn on YouTube Data API v3, then Credentials → Create API key. No payment details. About 100 searches a day. Kept on this computer and sent only to Google."
              />
              <div className="flex gap-2 px-5 py-3 border-b border-brutal-white/15">
                {ytKey && !ytKeyShown ? (
                  <>
                    <span className="flex-1 font-code text-[11px] text-brutal-white/45 truncate self-center">
                      {ytKey.slice(0, 6)}••••••••{ytKey.slice(-4)}
                    </span>
                    <button type="button" onClick={() => { setYtKeyDraft(ytKey); setYtKeyShown(true); }} className="set-btn">
                      CHANGE
                    </button>
                    <button type="button" onClick={() => { setYtKey(''); setYtKeyDraft(''); }} className="set-btn">
                      CLEAR
                    </button>
                  </>
                ) : (
                  <>
                    <input
                      type="password"
                      value={ytKeyDraft}
                      onChange={(e: { target: { value: string } }) => setYtKeyDraft(e.target.value)}
                      placeholder="Paste your YouTube API key"
                      aria-label="YouTube API key"
                      className="flex-1 min-w-0 bg-brutal-black border border-brutal-white/40 focus:border-brutal-white px-2 py-1 font-code text-[11px] text-brutal-white focus:outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => { setYtKey(ytKeyDraft); setYtKeyShown(false); }}
                      disabled={!ytKeyDraft.trim()}
                      className="set-btn"
                    >
                      SAVE
                    </button>
                  </>
                )}
              </div>

              <ToggleRow
                title="RADAR"
                desc="Finds songs by your artists that you don't own, using iTunes and Deezer. Scans a few artists every 20 minutes. Links out only, never downloads."
                on={onlineRadar}
                onChange={setOnlineRadar}
              />
              <ToggleRow
                title="EXPLICIT DETECTION"
                desc="Asks Deezer about songs with no rating, once each. Lyrics you already have are checked offline either way."
                on={onlineExplicit}
                onChange={setOnlineExplicit}
              />
            </>
          )}

          {page === 'sources' && (
            <>
              <Sub>FOLDERS</Sub>
              {folders.length === 0 ? (
                <p className="mx-5 my-1 p-3 text-xs text-brutal-white/45 border border-dashed border-brutal-white/25">
                  No folders imported yet.
                </p>
              ) : (
                <div className="max-h-48 overflow-y-auto custom-scrollbar border-t border-brutal-white/15">
                  {folders.map((f) => (
                    <div key={f.path} title={f.path} className="flex items-center gap-3 px-5 py-2 border-b border-brutal-white/15">
                      <Folder size={14} className="shrink-0 text-brutal-white/50" />
                      <span className="flex-1 min-w-0 truncate text-xs">{f.path}</span>
                      <span className="shrink-0 text-xs tabular-nums text-brutal-white/50">{f.count}</span>
                    </div>
                  ))}
                </div>
              )}
              <ToggleRow title="WATCH FOLDERS" desc="New songs added to your imported folders show up by themselves." on={watchFolders} onChange={setWatchFolders} />

              <Sub>MORE SOURCES</Sub>
              <ToggleRow
                title="RADIO STATIONS"
                desc="Experimental. Station icons on the desktop; double-click one to play a live stream."
                on={stationsEnabled}
                onChange={setStationsEnabled}
              />
              <ToggleRow
                title="YOUTUBE"
                desc="Experimental. Video and playlist icons that play in YouTube's own player (no EQ or visualizer)."
                on={youtubeEnabled}
                onChange={setYoutubeEnabled}
              />
              <ToggleRow
                title="CLOUD FOLDERS"
                desc={
                  <>
                    Experimental. Finds Google Drive and iCloud folders already synced to this PC. No sign-in.
                    {cloudEnabled && cloudScanning && <span className="block text-brutal-white/70">Scanning…</span>}
                    {cloudEnabled && !cloudScanning && cloudScanned && (
                      <span className="block text-brutal-white/70">
                        {cloudSourceCount > 0
                          ? `Found ${cloudSourceCount} ${cloudSourceCount === 1 ? 'source' : 'sources'}; see the desktop.`
                          : 'None found. Install Google Drive or iCloud for Windows first.'}
                      </span>
                    )}
                  </>
                }
                on={cloudEnabled}
                onChange={setCloudEnabled}
              />

              <BackupSection />
            </>
          )}

          {page === 'look' && (
            <>
              <ToggleRow title="LIGHT MODE" desc="Cream paper, ink text." on={theme === 'light'} onChange={() => toggleTheme()} />
              <ToggleRow
                title="THEME FROM ALBUM ART"
                desc="The accent follows the cover that's playing."
                on={dynamicTheme}
                onChange={setDynamicTheme}
              />

              <Sub>ACCENT</Sub>
              <div className="flex flex-wrap gap-2.5 px-5 pb-2">
                {[{ name: 'DEFAULT', value: null as string | null, swatch: '#C1272D' }, ...ACCENT_PRESETS.map((p) => ({ ...p, swatch: p.value }))].map((p) => {
                  const on = !dynamicTheme && accentColor === p.value;
                  return (
                    <button
                      key={p.name}
                      type="button"
                      aria-pressed={on}
                      aria-label={`Accent ${p.name.toLowerCase()}`}
                      onClick={() => {
                        setAccentColor(p.value);
                        setDynamicTheme(false);
                      }}
                      className="set-chip flex flex-col w-[3.75rem] border-2 border-brutal-white/20 hover:border-brutal-white/60"
                    >
                      <span className="block h-9" style={{ background: p.swatch }} />
                      <span className="px-1 py-0.5 text-[10px] text-left tracking-[0.05em]">{p.name}</span>
                    </button>
                  );
                })}
              </div>

              <Sub>TYPEFACE</Sub>
              <div className="px-5">
                {FONT_PRESETS.map((preset) => {
                  const on = fontPreset === preset.id;
                  return (
                    <button
                      key={preset.id}
                      type="button"
                      aria-pressed={on}
                      onClick={() => setFontPreset(preset.id)}
                      title={preset.id.toUpperCase()}
                      className={`w-full -mb-px flex items-center justify-between gap-3 px-3 py-2 border transition-colors ${
                        on
                          ? 'bg-brutal-white text-brutal-black border-brutal-white shadow-[inset_6px_0_0_var(--brutal-accent)] pl-5'
                          : 'border-brutal-white/20 hover:border-brutal-white/60'
                      }`}
                    >
                      <span className="text-lg uppercase truncate" style={{ fontFamily: preset.display }}>
                        {preset.label}
                      </span>
                      <span className="text-sm shrink-0" style={{ fontFamily: preset.sans }}>
                        Аа Bb 123
                      </span>
                    </button>
                  );
                })}
              </div>

              <Sub>LANGUAGE</Sub>
              <div className="px-5 flex">
                <Seg
                  options={LANG_OPTIONS.map((o) => ({ key: o.id, label: o.label }))}
                  isOn={(k: string) => lang === k}
                  onPick={(k: string) => setLang(k as Lang)}
                />
              </div>

              <Sub>VISUALIZER</Sub>
              <div className="grid grid-cols-2 @md:grid-cols-4 gap-2 px-5">
                {VISUALIZER_MODES.map((mode) => {
                  const on = visualizerMode === mode;
                  return (
                    <button key={mode} type="button" aria-pressed={on} onClick={() => setVisualizerMode(mode)} className={tile(on)}>
                      <span className="set-viz" aria-hidden>
                        <i /><i /><i /><i /><i />
                      </span>
                      {mode}
                    </button>
                  );
                })}
              </div>
            </>
          )}

          {page === 'desktop' && (
            <>
              <Sub>VIEW</Sub>
              <div className="grid grid-cols-3 gap-2 px-5 pb-2">
                {VIEW_OPTIONS.map((opt) => (
                  <button key={opt.id} type="button" aria-pressed={viewMode === opt.id} onClick={() => setViewMode(opt.id)} className={tile(viewMode === opt.id)}>
                    {opt.icon}
                    {opt.label}
                  </button>
                ))}
              </div>
              <Row title="ZOOM" desc="Size of everything on screen.">
                <Seg
                  options={ZOOM_PRESETS.map((z) => ({ key: String(z), label: `${Math.round(z * 100)}%` }))}
                  isOn={(k: string) => Math.abs(zoom - Number(k)) < 0.001}
                  onPick={(k: string) => setZoom(Number(k))}
                />
              </Row>

              <Sub>WIRES</Sub>
              <div className="grid grid-cols-2 gap-4 px-5">
                <div>
                <p className="mb-1.5 text-[11px] text-brutal-white/45">Shape</p>
                <div className="grid grid-cols-2 gap-2">
                {WIRE_SHAPE_OPTIONS.map((opt) => (
                  <button key={opt.id} type="button" aria-pressed={wireShape === opt.id} onClick={() => setWireShape(opt.id)} className={tile(wireShape === opt.id)}>
                    <svg width={48} height={26} viewBox="0 0 36 22" aria-hidden="true">
                      <path className="set-flow" d={opt.d} fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" />
                      <circle cx={3} cy={16} r={2.5} fill="currentColor" />
                      <circle cx={33} cy={6} r={2.5} fill="currentColor" />
                    </svg>
                    {opt.label}
                  </button>
                ))}
                </div>
                </div>
                <div>
                <p className="mb-1.5 text-[11px] text-brutal-white/45">Current</p>
                <div className="grid grid-cols-2 gap-2">
                {WIRE_CURRENT_OPTIONS.map((opt) => (
                  <button key={opt.id} type="button" aria-pressed={wireCurrent === opt.id} onClick={() => setWireCurrent(opt.id)} className={tile(wireCurrent === opt.id)}>
                    {opt.icon}
                    {opt.label}
                  </button>
                ))}
                </div>
                </div>
              </div>
              <p className="px-5 pt-2 text-xs text-brutal-white/45">Quiet stops the arcing; the zap when you connect still fires.</p>

              <Sub>WINDOWS</Sub>
              {setPopOutButton && (
                <ToggleRow
                  title="POP-OUT BUTTON"
                  desc="Show the button that moves a window into its own separate window."
                  on={popOutButton}
                  onChange={setPopOutButton}
                />
              )}
              <Row title="RESET WINDOW LAYOUT" desc="Put every window back where it started.">
                <button type="button" onClick={() => onResetLayout()} className="set-btn">
                  <RotateCcw size={12} /> RESET
                </button>
              </Row>
            </>
          )}

          {page === 'remote' && (
            <>
              <ToggleRow
                title="PHONE REMOTE"
                desc="Control playback and play songs on your phone. Same Wi-Fi or hotspot."
                on={remoteEnabled}
                onChange={setRemoteEnabled}
              />

              {remoteEnabled && (
                <div className="mx-5 mt-4 p-4 border-2 border-brutal-white">
                  {remoteStatus?.url ? (
                    <div className="flex flex-col @md:flex-row gap-4 items-center @md:items-start">
                      {remoteStatus.qr && (
                        // White quiet zone so any camera reads it regardless of theme.
                        <img src={remoteStatus.qr} alt="QR code that opens the remote" className="w-40 h-40 shrink-0 bg-white p-1 border-2 border-brutal-white" />
                      )}
                      <div className="flex-1 min-w-0 w-full">
                        <p className="flex items-center gap-2 text-[11px] uppercase tracking-[0.12em] text-brutal-white/50">
                          <Wifi size={12} /> Scan with your phone camera
                        </p>
                        <p className="mt-3 text-[11px] uppercase tracking-[0.12em] text-brutal-white/50">Or open</p>
                        <p className="font-display text-lg break-all leading-tight">{remoteStatus.url}</p>
                        <p className="mt-3 text-[11px] uppercase tracking-[0.12em] text-brutal-white/50">PIN</p>
                        <p className="font-display text-2xl tracking-[0.3em] leading-none">{remoteStatus.pin}</p>
                        <p className="mt-3 text-xs text-brutal-white/45 leading-snug">
                          Scanning signs you in. Opening the address asks for the PIN. Anyone on this network with the PIN can control playback.
                        </p>
                      </div>
                    </div>
                  ) : (
                    <p className="text-xs text-brutal-white/60">
                      {remoteStatus?.error ? `Server error: ${remoteStatus.error}` : 'Starting the server…'}
                    </p>
                  )}
                </div>
              )}

              {remoteEnabled && remoteStatus?.url && remoteStatus.tailscale && (() => {
                // Away from home: the Tailscale address. The https:// one (from
                // `tailscale serve`) is preferred, since only it lets the phone
                // save songs for no signal.
                const ts = remoteStatus.tailscale;
                const url = ts.httpsUrl || ts.url;
                const qr = ts.httpsUrl ? ts.httpsQr : ts.qr;
                return (
                  <div className="mx-5 mt-4 p-4 border-2 border-brutal-white">
                    <div className="flex flex-col @md:flex-row gap-4 items-center @md:items-start">
                      {qr && (
                        <img src={qr} alt="QR code that opens the remote over Tailscale" className="w-40 h-40 shrink-0 bg-white p-1 border-2 border-brutal-white" />
                      )}
                      <div className="flex-1 min-w-0 w-full">
                        <p className="flex items-center gap-2 text-[11px] uppercase tracking-[0.12em] text-brutal-white/50">
                          <Globe size={12} /> Away from home (Tailscale)
                        </p>
                        <p className="mt-3 font-display text-lg break-all leading-tight">{url}</p>
                        {ts.httpsUrl && (
                          <p className="mt-1 text-xs text-brutal-white/45 break-all">Also: {ts.url}</p>
                        )}
                        <p className="mt-3 text-xs text-brutal-white/45 leading-snug">
                          Works on mobile data while Tailscale is on, on the phone and here. Only your own Tailscale devices can reach it.
                          {ts.httpsUrl
                            ? ' Open this one to save songs on the phone for no signal, and tap INSTALL APP there to put BRUTAL on the home screen.'
                            : ' Saving songs for no signal needs the https:// address: run tailscale serve for this port.'}
                        </p>
                        <p className="mt-2 text-xs text-brutal-white/45 leading-snug">
                          {remoteStatus.awake
                            ? 'A phone is playing now, so this PC won’t go to sleep.'
                            : 'While a phone plays music, this PC won’t go to sleep. It can sleep again 10 minutes after the phone stops.'}
                        </p>
                      </div>
                    </div>
                  </div>
                );
              })()}

              {remoteEnabled && (
                <>
                  <Sub>
                    DEVICES <span className="tabular-nums tracking-normal">{remoteDevices.length}</span>
                    <span className="ml-auto normal-case tracking-normal text-brutal-white/40">Trusted devices can control playback</span>
                  </Sub>
                  {remoteDevices.length === 0 ? (
                    <p className="mx-5 my-1 p-3 text-xs text-brutal-white/45 border border-dashed border-brutal-white/25">No devices connected yet.</p>
                  ) : (
                    remoteDevices.map((d) => (
                      <Row
                        key={d.id}
                        title={
                          <>
                            <span className={`w-2 h-2 shrink-0 ${d.connected ? 'bg-brutal-neon' : 'bg-brutal-white/30'}`} title={d.connected ? 'Connected' : 'Idle'} />
                            <span className="truncate normal-case tracking-normal">{d.name}</span>
                          </>
                        }
                        desc={`${d.ip}${/^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(d.ip) ? ' (Tailscale)' : ''} · ${d.connected ? 'connected' : timeAgo(d.lastSeen).toLowerCase()} · ${d.trusted ? 'trusted' : 'view only'}`}
                      >
                        <button type="button" onClick={() => onTrustDevice(d.id, !d.trusted)} className="set-btn" aria-pressed={d.trusted}>
                          {d.trusted ? <ShieldCheck size={12} /> : <ShieldOff size={12} />}
                          {d.trusted ? 'TRUSTED' : 'TRUST'}
                        </button>
                        <button type="button" onClick={() => onKickDevice(d.id)} className="set-btn !border-red-600/50 !text-red-500 hover:!border-red-600">
                          <LogOut size={12} /> KICK
                        </button>
                      </Row>
                    ))
                  )}
                </>
              )}
            </>
          )}

          {page === 'system' && (
            <>
              <div className="grid grid-cols-2 border-b border-brutal-white/15">
                <div className="px-5 py-4 border-r border-brutal-white/15">
                  <p className="flex items-center gap-2 text-[11px] uppercase tracking-[0.12em] text-brutal-white/50">
                    <ListMusic size={12} /> Tracks
                  </p>
                  <p className="font-display text-2xl @md:text-3xl leading-none mt-2 tabular-nums whitespace-nowrap">{trackCount}</p>
                </div>
                <div className="px-5 py-4">
                  <p className="flex items-center gap-2 text-[11px] uppercase tracking-[0.12em] text-brutal-white/50">
                    <HardDrive size={12} /> Storage
                  </p>
                  <p className="font-display text-2xl @md:text-3xl leading-none mt-2 tabular-nums whitespace-nowrap">{formatSize(diskUsage)}</p>
                </div>
              </div>
              <Row title="REMOVE DUPLICATES" desc={dupResult ?? 'Removes tracks that appear in the library twice.'}>
                <button
                  type="button"
                  onClick={async () => {
                    const n = await onRemoveDuplicates();
                    setDupResult(n === 0 ? 'No duplicates found.' : `Removed ${n} duplicate ${n === 1 ? 'track' : 'tracks'}.`);
                  }}
                  className="set-btn"
                >
                  <Copy size={12} /> REMOVE
                </button>
              </Row>

              <Sub danger>DANGER ZONE</Sub>
              <Row
                title="CLEAR LIBRARY"
                desc={confirmAction === 'library' ? <span className="text-red-500">Click again to remove every track from BRUTAL.</span> : 'Remove every track from BRUTAL.'}
              >
                <button
                  type="button"
                  onClick={() => (confirmAction === 'library' ? onClearLibrary() : setConfirmAction('library'))}
                  className={`set-btn ${confirmAction === 'library' ? '!bg-red-600 !text-white !border-red-600' : '!border-red-600/50 !text-red-500 hover:!border-red-600'}`}
                >
                  <Trash2 size={12} /> {confirmAction === 'library' ? 'CONFIRM' : 'CLEAR'}
                </button>
              </Row>
              <Row
                title="RESET ALL SETTINGS"
                desc={confirmAction === 'settings' ? <span className="text-red-500">Click again to reset every setting.</span> : 'Back to how BRUTAL first started.'}
              >
                <button
                  type="button"
                  onClick={() => (confirmAction === 'settings' ? onResetSettings() : setConfirmAction('settings'))}
                  className={`set-btn ${confirmAction === 'settings' ? '!bg-red-600 !text-white !border-red-600' : '!border-red-600/50 !text-red-500 hover:!border-red-600'}`}
                >
                  <RotateCcw size={12} /> {confirmAction === 'settings' ? 'CONFIRM' : 'RESET'}
                </button>
              </Row>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
