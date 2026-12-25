// Run with: npx tsx src/youtube/ytApi.test.ts
import {
  oembedUrl, searchUrl, parseOembed, parseSearch, parseIsoDuration, parseVideoDetails,
  parsePlaylistDetails, parsePlaylistItems, ytErrorText, formatDuration, formatViews,
} from './ytApi';
import { youTubeLinksIn } from './useYouTubeLinkDrop';

let pass = 0;
let fail = 0;
function check(name: string, got: unknown, want: unknown) {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? 'PASS' : 'FAIL'}: ${name}${ok ? '' : `  got=${JSON.stringify(got)} want=${JSON.stringify(want)}`}`);
  ok ? pass++ : fail++;
}

check('oembed url (video)', oembedUrl({ kind: 'video', ytId: 'dQw4w9WgXcQ' }),
  'https://www.youtube.com/oembed?format=json&url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ');
check('oembed url (playlist)', oembedUrl({ kind: 'playlist', ytId: 'PLx' }).includes('playlist%3Flist%3DPLx'), true);
const su = new URL(searchUrl('travis & co', 'K1'));
check('search url host', su.host, 'www.googleapis.com');
check('search url params', [su.searchParams.get('q'), su.searchParams.get('key'), su.searchParams.get('type')], ['travis & co', 'K1', 'video,playlist']);

check('oembed parse', parseOembed({ title: ' Song ', author_name: 'Chan' }), { title: 'Song', channel: 'Chan' });
check('oembed parse junk', parseOembed({ error: 1 }), null);

const search = parseSearch({
  items: [
    { id: { kind: 'youtube#video', videoId: 'aaaaaaaaaaa' }, snippet: { title: 'A &amp; B &#39;live&#39;', channelTitle: 'C', thumbnails: { medium: { url: 'T' } } } },
    { id: { kind: 'youtube#playlist', playlistId: 'PL123456789012' }, snippet: { title: 'List', channelTitle: 'D', thumbnails: {} } },
    { id: { kind: 'youtube#channel', channelId: 'x' }, snippet: { title: 'skip' } },
  ],
});
check('search parse count', search.length, 2);
check('search parse video', search[0], { kind: 'video', ytId: 'aaaaaaaaaaa', title: "A & B 'live'", channel: 'C', thumb: 'T' });
check('search parse playlist', search[1].kind + search[1].ytId, 'playlistPL123456789012');
check('search parse empty', parseSearch(null), []);

check('iso PT3M41S', parseIsoDuration('PT3M41S'), 221);
check('iso PT1H2M3S', parseIsoDuration('PT1H2M3S'), 3723);
check('iso P1DT1S', parseIsoDuration('P1DT1S'), 86401);
check('iso PT45S', parseIsoDuration('PT45S'), 45);
check('iso junk', parseIsoDuration('soon'), undefined);
check('iso live P0D', parseIsoDuration('P0D'), 0);

const vd = parseVideoDetails({ items: [{ id: 'v1', contentDetails: { duration: 'PT2M' }, statistics: { viewCount: '1234567' } }] });
check('video details', vd.get('v1'), { duration: 120, views: 1234567 });
check('playlist details', [...parsePlaylistDetails({ items: [{ id: 'p', contentDetails: { itemCount: 24 } }] })], [['p', 24]]);

const pl = parsePlaylistItems({
  nextPageToken: 'N',
  items: [
    { snippet: { title: 'One', videoOwnerChannelTitle: 'Up', resourceId: { videoId: 'bbbbbbbbbbb' }, thumbnails: {} } },
    { snippet: { title: 'Deleted video', resourceId: { videoId: 'ccccccccccc' } } },
    { snippet: { title: 'Private video', resourceId: { videoId: 'ddddddddddd' } } },
  ],
});
check('playlist items keep live ones', pl.items.map((i) => i.title), ['One']);
check('playlist items thumb fallback', pl.items[0].thumb, 'https://img.youtube.com/vi/bbbbbbbbbbb/mqdefault.jpg');
check('playlist next token', pl.next, 'N');

check('error 400', ytErrorText(new Error('HTTP 400')).startsWith('YouTube refused the key'), true);
check('error 403', ytErrorText('HTTP 403').includes('limit'), true);
check('error net', ytErrorText(new Error('fetch failed')).startsWith("Couldn't reach"), true);

check('fmt 221s', formatDuration(221), '3:41');
check('fmt 3723s', formatDuration(3723), '1:02:03');
check('fmt none', formatDuration(undefined), '');
check('fmt live', formatDuration(0), 'LIVE');
check('views 1.2M', formatViews(1234567), '1.2M views');
check('views 340K', formatViews(340123), '340K views');
check('views 2B', formatViews(2000000000), '2B views');

check('links in text', youTubeLinksIn('https://youtu.be/dQw4w9WgXcQ\nnot a link\nhttps://www.youtube.com/playlist?list=PL1234567890ab, https://example.com'),
  ['https://youtu.be/dQw4w9WgXcQ', 'https://www.youtube.com/playlist?list=PL1234567890ab']);
check('links in plain words', youTubeLinksIn('hello world'), []);

console.log(`\n${pass} passed, ${fail} failed`);
if (fail) process.exit(1);
