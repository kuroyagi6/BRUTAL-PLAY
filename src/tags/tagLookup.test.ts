// Run with: npx tsx src/tags/tagLookup.test.ts
import {
  norm, similarity, isPlaceholderTitle, scoreMatch, bigArtwork, itunesSongUrl, deezerSongUrl,
  parseItunesSongs, parseItunesAlbumTracks, parseDeezerSongs, parseDeezerTrack, parseDeezerAlbum,
  matchAlbumTracks, findSong, type TagMatch,
} from './tagLookup';

let pass = 0;
let fail = 0;
function check(name: string, got: unknown, want: unknown) {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}${ok ? '' : `  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`}`);
  ok ? pass++ : fail++;
}

check('norm strips brackets/feat/accents', norm('Beyoncé – Halo (Remastered) [Explicit] feat. X'), 'beyonce halo');
check('similarity same', similarity('Sky Walker', 'sky walker (feat. Travis Scott)'), 1);
check('similarity partial', similarity('Sky Walker', 'Walker Sky Remix') > 0.6, true);
check('similarity none', similarity('Sky', ''), 0);
check('placeholder: Track 01.flac', isPlaceholderTitle('Track 01.flac'), true);
check('placeholder: 03', isPlaceholderTitle('03'), true);
check('placeholder: real', isPlaceholderTitle('Criminal'), false);

check('score exact', scoreMatch({ title: 'Sky Walker', artist: 'Miguel', duration: 240 }, { title: 'Sky Walker', artist: 'Miguel', duration: 241 }), 1);
check('score wrong artist low', scoreMatch({ title: 'Sky Walker', artist: 'Miguel' }, { title: 'Sky Walker', artist: 'Someone Else' }) < 0.7, true);
check('score length penalty', scoreMatch({ title: 'A', artist: 'B', duration: 200 }, { title: 'A', artist: 'B', duration: 260 }), 0.6);

check('big artwork', bigArtwork('https://is1.mzstatic.com/x/100x100bb.jpg'), 'https://is1.mzstatic.com/x/1000x1000bb.jpg');
check('itunes url uses album for placeholder titles', new URL(itunesSongUrl({ title: 'Track 01', artist: 'Miguel', album: 'War & Leisure' })).searchParams.get('term'), 'Miguel War & Leisure');
check('deezer url', new URL(deezerSongUrl({ title: 'Sky Walker', artist: 'Miguel' })).searchParams.get('q'), 'artist:"Miguel" track:"Sky Walker"');

const it = parseItunesSongs({ results: [
  { wrapperType: 'track', kind: 'song', trackName: 'Sky Walker', artistName: 'Miguel', collectionName: 'War & Leisure', releaseDate: '2017-12-01T08:00:00Z', trackNumber: 3, trackCount: 12, discNumber: 1, primaryGenreName: 'R&B/Soul', trackExplicitness: 'explicit', artworkUrl100: 'https://a/100x100bb.jpg', trackTimeMillis: 238000, collectionId: 77 },
  { wrapperType: 'collection' },
] }, { title: 'Sky Walker', artist: 'Miguel', duration: 238 });
check('itunes parse count', it.length, 1);
check('itunes fields', [it[0].year, it[0].trackNo, it[0].trackTotal, it[0].genre, it[0].explicit, it[0].coverUrl, it[0].duration, it[0].score, it[0].albumId], [2017, 3, 12, 'R&B/Soul', true, 'https://a/1000x1000bb.jpg', 238, 1, '77']);
check('itunes album tracks sorted', parseItunesAlbumTracks({ results: [{ wrapperType: 'collection' }, { wrapperType: 'track', trackName: 'B', trackNumber: 2 }, { wrapperType: 'track', trackName: 'A', trackNumber: 1 }] }).map((t) => t.title), ['A', 'B']);

const dz = parseDeezerSongs({ data: [{ id: 5, type: 'track', title: 'Sky Walker', artist: { name: 'Miguel' }, album: { id: 9, title: 'War & Leisure', cover_xl: 'C' }, explicit_lyrics: true, duration: 238 }] }, { title: 'Sky Walker', artist: 'Miguel' });
check('deezer song', [dz[0].trackId, dz[0].albumId, dz[0].coverUrl, dz[0].explicit, dz[0].score], ['5', '9', 'C', true, 1]);
check('deezer track details', parseDeezerTrack({ release_date: '2017-12-01', track_position: 3, disk_number: 1, album: { artist: { name: 'Miguel' } } }), { year: 2017, trackNo: 3, discNo: 1, albumArtist: 'Miguel' });
const alb = parseDeezerAlbum({ title: 'W', artist: { name: 'M' }, release_date: '2017-12-01', nb_tracks: 2, genres: { data: [{ name: 'R&B' }] }, cover_xl: 'C', tracks: { data: [{ title: 'One', duration: 100 }, { title: 'Two', duration: 200, explicit_lyrics: true }] } });
check('deezer album fields', [alb.fields.genre, alb.fields.year, alb.fields.trackTotal], ['R&B', 2017, 2]);
check('deezer album tracks', alb.tracks.map((t) => [t.title, t.trackNo, t.genre, t.explicit]), [['One', 1, 'R&B', undefined], ['Two', 2, 'R&B', true]]);

const tl: TagMatch[] = [
  { title: 'Criminal', trackNo: 1, duration: 200, source: 'itunes', score: 1 },
  { title: 'Sky Walker', trackNo: 2, duration: 238, source: 'itunes', score: 1 },
  { title: 'Pineapple Skies', trackNo: 3, duration: 252, source: 'itunes', score: 1 },
];
const pairs = matchAlbumTracks([
  { id: 'a', title: 'Track 03.flac', duration: 252 },
  { id: 'b', title: 'Sky Walker' },
  { id: 'c', title: 'unknown', duration: 201 },
], tl);
check('album match by title/number/length', ['a', 'b', 'c'].map((id) => pairs.get(id)?.title), ['Pineapple Skies', 'Sky Walker', 'Criminal']);

// findSong merges sources and borrows genre.
const fake = async (url: string) => {
  if (url.includes('api.deezer.com/search')) return { data: [{ id: 5, type: 'track', title: 'Sky Walker', artist: { name: 'Miguel' }, album: { id: 9, title: 'W', cover_xl: 'C' }, duration: 238 }] };
  if (url.includes('api.deezer.com/track/5')) return { release_date: '2017-12-01', track_position: 3 };
  if (url.includes('itunes.apple.com/search')) return { results: [{ wrapperType: 'track', kind: 'song', trackName: 'Sky Walker', artistName: 'Miguel', primaryGenreName: 'R&B/Soul', trackTimeMillis: 238000 }] };
  throw new Error('unexpected ' + url);
};
findSong({ title: 'Sky Walker', artist: 'Miguel', duration: 238 }, fake).then((r) => {
  check('findSong both sources', r.map((m) => m.source).sort(), ['deezer', 'itunes']);
  check('findSong deezer details + borrowed genre', [r.find((m) => m.source === 'deezer')?.year, r.find((m) => m.source === 'deezer')?.genre], [2017, 'R&B/Soul']);
  // Deezer empty (unsupported country) still leaves iTunes.
  return findSong({ title: 'Sky Walker', artist: 'Miguel' }, async (u: string) => (u.includes('deezer') ? { data: [], total: 289 } : fake(u)));
}).then((r) => {
  check('findSong with empty Deezer = iTunes only', r.map((m) => m.source), ['itunes']);
  console.log(`\n${pass} passed, ${fail} failed`);
  if (fail) process.exit(1);
});
