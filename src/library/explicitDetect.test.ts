// Run with: npx tsx src/library/explicitDetect.test.ts
import type { Track } from '../types';
import { explicitFromLyrics, profanityHits, lyricsText, parseDeezerExplicit, primaryArtist } from './explicitDetect';

let pass = 0;
let fail = 0;
function check(name: string, got: unknown, want: unknown) {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`);
  ok ? pass++ : fail++;
}

// Lyrics scan
check('explicit lyrics', explicitFromLyrics('I said fuck that\nthis shit is real'), true);
check('inflections count', profanityHits('motherfucker fuckin bitches'), 3);
check('one word is not enough', explicitFromLyrics('oh shit'), undefined);
check('clean lyrics say nothing', explicitFromLyrics('Here comes the sun, and I say it is alright'), undefined);
check('never claims clean', explicitFromLyrics(''), undefined);
check('masked radio edit ignored', explicitFromLyrics('f**k that, this sh*t, b***h'), undefined);
check('mild words ignored', explicitFromLyrics('damn, hell, what the hell, kick ass'), undefined);
check('no substring hits', profanityHits('Scunthorpe classic assess shitake? cocktail Dickens'), 0);
check('synced lyrics read', lyricsText({ syncedLyrics: [{ text: 'a', timestamp: 0 }, { text: 'b', timestamp: 1 }] }), 'a\nb');

// Deezer
const t = (over: Partial<Track> = {}): Track => ({ id: '1', name: 'Song', artist: 'Artist', album: '', url: '', ...over });
const r = (explicit: boolean, duration = 200, title = 'Song', artist = 'Artist') =>
  ({ title, title_short: title, duration, explicit_lyrics: explicit, artist: { name: artist } });

check('match explicit', parseDeezerExplicit({ data: [r(true)] }, t()), true);
check('match not explicit -> unknown', parseDeezerExplicit({ data: [r(false)] }, t()), undefined);
check('wrong artist ignored', parseDeezerExplicit({ data: [r(true, 200, 'Song', 'Other')] }, t()), undefined);
check('wrong title ignored', parseDeezerExplicit({ data: [r(true, 200, 'Other Song')] }, t()), undefined);
check('remaster suffix still matches', parseDeezerExplicit({ data: [r(true, 200, 'Song (Remastered 2011)')] }, t()), true);
check('duration picks radio edit', parseDeezerExplicit({ data: [r(true, 240), r(false, 200)] }, t({ duration: 201 })), undefined);
check('duration picks album version', parseDeezerExplicit({ data: [r(true, 240), r(false, 200)] }, t({ duration: 239 })), true);
check('no duration + disagreement -> unknown', parseDeezerExplicit({ data: [r(true), r(false)] }, t()), undefined);
check('empty response', parseDeezerExplicit({}, t()), undefined);
check('feat. searches primary', primaryArtist('Artist feat. Other'), 'Artist');

console.log(`\n${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
