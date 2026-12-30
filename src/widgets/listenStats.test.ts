// Run with: npx tsx src/widgets/listenStats.test.ts
import { tick, formatListen, COUNT_AFTER_S, type DayStats } from './listenStats';
let pass = 0, fail = 0;
const check = (n: string, got: unknown, want: unknown) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${n}${ok ? '' : `  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`}`);
  ok ? pass++ : fail++;
};
let s: DayStats = { day: '2026-12-25', seconds: 0, songs: 0, counted: [] };
for (let i = 1; i <= COUNT_AFTER_S - 1; i++) s = tick(s, '2026-12-25', 'a', i);
check('not counted before 30 s', [s.seconds, s.songs], [29, 0]);
s = tick(s, '2026-12-25', 'a', 30);
check('counted at 30 s', [s.seconds, s.songs], [30, 1]);
s = tick(s, '2026-12-25', 'a', 31);
check('counted once', s.songs, 1);
s = tick(s, '2026-12-25', 'a', 30);
check('replay same day not recounted', s.songs, 1);
s = tick(s, '2026-12-26', 'b', 1);
check('new day resets', [s.day, s.seconds, s.songs, s.counted], ['2026-12-26', 1, 0, []]);
check('format minutes', formatListen(14 * 60 + 5), '14m');
check('format hours', formatListen(2 * 3600 + 14 * 60), '2h 14m');
console.log(`\n${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
