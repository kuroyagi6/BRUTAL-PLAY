// Run with: npx tsx src/fx/fxPresets.test.ts
import {
  FLAT, cleanValues, sameValues, presetForSource, lerpValues,
  linkPlaylist, unlinkPlaylist, unlinkPreset, uniqueName, type FxPreset,
} from './fxPresets';

let pass = 0;
let fail = 0;
function check(name: string, got: unknown, want: unknown) {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`);
  ok ? pass++ : fail++;
}

const GYM: FxPreset = { id: 'g', name: 'GYM', values: { ...FLAT, bass: 9, drive: 40 } };
const CHILL: FxPreset = { id: 'c', name: 'CHILL', values: { ...FLAT, reverb: 60, delay: 30, delayTime: 0.5, width: 150 } };
const presets = [GYM, CHILL];
const links = { pl1: 'g', pl2: 'c', pl3: 'gone' };

// ─── which preset a source asks for ───
check('playlist wired to GYM', presetForSource(presets, links, { kind: 'playlist', key: 'pl1' })?.name, 'GYM');
check('playlist wired to CHILL', presetForSource(presets, links, { kind: 'playlist', key: 'pl2' })?.name, 'CHILL');
check('unwired playlist → own settings', presetForSource(presets, links, { kind: 'playlist', key: 'plX' }), null);
check('link to a deleted preset → own settings', presetForSource(presets, links, { kind: 'playlist', key: 'pl3' }), null);
check('library / spotlight (no source) → own settings', presetForSource(presets, links, null), null);
check('a folder never takes a preset', presetForSource(presets, { 'C:\\Music': 'g' }, { kind: 'folder', key: 'C:\\Music' }), null);
check('an album never takes a preset', presetForSource(presets, links, { kind: 'album', key: 'pl1' }), null);

// ─── the glide ───
check('glide start = from', lerpValues(FLAT, CHILL.values, 0), FLAT);
check('glide end = to', lerpValues(FLAT, CHILL.values, 1), CHILL.values);
check('glide clamps past the end', lerpValues(FLAT, CHILL.values, 1.7), CHILL.values);
const half = lerpValues(FLAT, CHILL.values, 0.5);
check('halfway reverb', half.reverb, 30);
check('halfway width moves in rack steps of 5', half.width % 5, 0);
check('echo time holds before halfway', lerpValues(FLAT, CHILL.values, 0.49).delayTime, FLAT.delayTime);
check('echo time switches at halfway', half.delayTime, 0.5);
check('sliders land on whole numbers', Number.isInteger(lerpValues(FLAT, GYM.values, 0.33).bass), true);

// ─── links ───
check('link replaces a playlist\'s old preset', linkPlaylist({ pl1: 'g' }, 'pl1', 'c'), { pl1: 'c' });
check('unlink', unlinkPlaylist({ pl1: 'g', pl2: 'c' }, 'pl1'), { pl2: 'c' });
check('unlink missing is a no-op (same object)', unlinkPlaylist(links, 'nope') === links, true);
check('removing a preset drops its links', unlinkPreset({ a: 'g', b: 'c', d: 'g' }, 'g'), { b: 'c' });

// ─── stored values are cleaned ───
check('garbage → flat', cleanValues('nonsense'), FLAT);
check('missing keys → flat values', cleanValues({ bass: 5 }), { ...FLAT, bass: 5 });
check('out of range clamps', cleanValues({ bass: 99, drive: -5, width: 900 }), { ...FLAT, bass: 12, drive: 0, width: 200 });
check('NaN → default', cleanValues({ reverb: NaN }).reverb, 0);
check('sameValues true', sameValues(GYM.values, { ...GYM.values }), true);
check('sameValues false', sameValues(GYM.values, FLAT), false);

// ─── names ───
check('name uppercased', uniqueName([], 'gym'), 'GYM');
check('taken name numbered', uniqueName(presets, 'gym'), 'GYM 2');
check('blank name', uniqueName([], '   '), 'PRESET');

console.log(`\n${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
