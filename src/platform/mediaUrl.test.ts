// Run with: npx tsx src/platform/mediaUrl.test.ts
//
// playableUrl() is the only thing standing between a stored
// `local-media:///C:/…` URL and the Tauri protocol handler. The Rust side
// (src-tauri/src/media/protocol.rs) decodes the URL's path and must land on the
// same file Electron's handler did, so the core check here is: decoding the
// playable URL's path gives the pathname Electron decoded from the stored URL.
import { playableUrl } from './mediaUrl';

let pass = 0;
let fail = 0;
function check(name: string, got: unknown, want: unknown) {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`);
  ok ? pass++ : fail++;
}

const stored = (nativePath: string) => `local-media:///${nativePath.replace(/\\/g, '/')}`;

// ── Outside Tauri (Electron, browser, node): identity. ──
check('electron: local-media untouched', playableUrl(stored('C:\\Music\\x.flac')), 'local-media:///C:/Music/x.flac');
check('electron: blob untouched', playableUrl('blob:http://localhost/abc'), 'blob:http://localhost/abc');
check('electron: empty untouched', playableUrl(''), '');

// ── Inside Tauri: a copy of the convertFileSrc Tauri injects (tauri/scripts/core.js),
// as on Windows with the default http scheme. ──
const g = globalThis as any;
g.window = {
  __TAURI_INTERNALS__: {
    convertFileSrc: (filePath: string, protocol = 'asset') =>
      `http://${protocol}.localhost/${encodeURIComponent(filePath)}`,
  },
};

check('tauri: drive path', playableUrl(stored('C:\\Music\\x.flac')), 'http://local-media.localhost/C%3A%2FMusic%2Fx.flac');
check('tauri: blob untouched', playableUrl('blob:http://tauri.localhost/abc'), 'blob:http://tauri.localhost/abc');
check('tauri: http untouched', playableUrl('https://example.com/a.mp3'), 'https://example.com/a.mp3');
check('tauri: empty untouched', playableUrl(''), '');
check('tauri: # ? % survive', playableUrl(stored('C:\\M\\#1 100% Why?.mp3')), 'http://local-media.localhost/C%3A%2FM%2F%231%20100%25%20Why%3F.mp3');
check('tauri: UNC keeps both slashes', playableUrl(stored('\\\\server\\share\\x.flac')), 'http://local-media.localhost/%2F%2Fserver%2Fshare%2Fx.flac');
check('tauri: lone surrogate does not throw', typeof playableUrl('local-media:///C:/a\uD800.mp3'), 'string');

// The URI path the Rust handler decodes must equal what Electron decoded.
const electronPathname = (url: string) => decodeURIComponent(new URL(url).pathname);
const tauriPathname = (url: string) => decodeURIComponent(new URL(playableUrl(url)).pathname);
for (const p of [
  'C:\\Music\\x.flac',
  'C:\\Music\\Artist Name\\01 - Song (Live).mp3',
  'D:\\Ünïcödé\\日本語の曲.flac',
  'E:\\Videos\\Clip [1080p] {final}.mkv',
  "C:\\Music\\AC~DC\\It's A Long Way!.m4a",
  'C:\\Music\\a+b=c;d,e@f$g&h.ogg',
  'c:\\lower\\case.MP3',
]) {
  check(`parity: ${p}`, tauriPathname(stored(p)), electronPathname(stored(p)));
}
// Where Electron cut the path short, Tauri now carries the real file name.
check('fix: # no longer truncates', tauriPathname(stored('C:\\M\\#1.mp3')), '/C:/M/#1.mp3');
check('fix: literal %20 stays literal', tauriPathname(stored('C:\\M\\My%20Song.mp3')), '/C:/M/My%20Song.mp3');

// Without convertFileSrc the fallback builds the same URL.
g.window = { __TAURI_INTERNALS__: {} };
check('fallback: same URL', playableUrl(stored('C:\\Music\\x.flac')), 'http://local-media.localhost/C%3A%2FMusic%2Fx.flac');
delete g.window;

console.log(`\n${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
