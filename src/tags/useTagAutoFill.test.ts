// Run with: npx tsx src/tags/useTagAutoFill.test.ts
import { needsTags, fillFrom } from './useTagAutoFill';
import type { Track } from '../types';
import type { TagMatch } from './tagLookup';

let pass = 0, fail = 0;
const check = (n: string, got: unknown, want: unknown) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${n}${ok ? '' : `  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`}`);
  ok ? pass++ : fail++;
};
const tr = (o: Partial<Track>): Track => ({ id: 'x', name: 'Sky Walker', artist: 'Miguel', album: 'War & Leisure', duration: 238, url: '', ...o } as Track);
const m: TagMatch = { source: 'itunes', score: 1, title: 'Sky Walker', artist: 'Miguel', album: 'War & Leisure', albumArtist: 'Miguel', year: 2017, trackNo: 3, trackTotal: 12, discNo: 1, genre: 'R&B/Soul', explicit: true };

check('needs: gaps', needsTags(tr({})), true);
check('needs: checked before', needsTags(tr({ tagsCheckedAt: 1 })), false);
check('needs: placeholder title', needsTags(tr({ name: 'Track 01' })), false);
check('needs: unknown artist', needsTags(tr({ artist: 'Unknown Artist' })), false);
check('needs: complete', needsTags(tr({ coverUrl: 'c', genre: 'g', year: 1, albumArtist: 'a', trackNo: 1 })), false);
check('fill empties only', fillFrom(tr({ genre: 'Mine', explicit: false }), m), { year: 2017, albumArtist: 'Miguel', trackNo: 3, trackTotal: 12, discNo: 1 });
check('different release: no numbers', fillFrom(tr({ album: 'Greatest Hits' }), m), { genre: 'R&B/Soul', year: 2017, explicit: true });
check('Unknown Genre counts as empty', fillFrom(tr({ genre: 'Unknown Genre', year: 1 }), m).genre, 'R&B/Soul');
check('unknown album gets filled', fillFrom(tr({ album: 'Unknown Album' }), m).album, 'War & Leisure');
console.log(`\n${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
