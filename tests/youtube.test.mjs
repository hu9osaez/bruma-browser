// The ads that come inside the answers of YouTube. A local proxy answers as YouTube did in December 2026, so nothing reaches the network.
// It lives in youtube-nocookie.com, because WebKit only opens the others with https. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { gunzipSync } from 'node:zlib';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

const SITE = 'http://www.youtube-nocookie.com', PREVIEW = 'eAFgAQ';
const NEWER = `! Title: a list with scriptlets
||cdn.test^
www.youtube-nocookie.com##+js(set, newAds.list, undefined)
www.youtube-nocookie.com##+js(json-prune-fetch-response, entries.[-].command.isAd, , propsToMatch, url:/reel_watch_sequence?)
www.youtube-nocookie.com##+js(json-prune, parsedAds)
www.youtube-nocookie.com##+js(rpnt, script, /a/, window.broken = 1)
news.test##+js(set, newAds.list, undefined)
`;
/** A pattern that tries each part of the answer with all the others. Without a limit it takes minutes. */
const COSTLY = String.raw`! Title: costly
www.youtube-nocookie.com##+js(trusted-rpfr, /[^~]*[^~]*[^~]*[^~]*~/, , player?)
`;
/** The first takes out what is there. The others would make what a person wrote in a title part of the answer, or cut the answer in the middle of it. */
const PATTERNS = String.raw`! Title: patterns
www.youtube-nocookie.com##+js(trusted-rpfr, /"adsHere.*?"\}\]\,/, , other?)
www.youtube-nocookie.com##+js(trusted-rpfr, /\\(")/g, $1, title?)
www.youtube-nocookie.com##+js(trusted-rpfr, /"adsHere.*?q/, , title?)
`;
/** What says how to play a video. The server makes who gets the ads wait, unless it was asked as for a preview. */
const player = (id, ads) => ({
  playabilityStatus: { status: 'OK' }, videoDetails: { videoId: id, title: 'say "adSlots" and "adPlacements"' }, playbackTracking: ads ? 'of the person' : 'of nobody',
  streamingData: { url: ads ? 'slow' : 'fast' }, playerConfig: { from: ads ? 'slow' : 'fast', ...ads && { playbackStartConfig: { startSeconds: 7 } } },
  ...ads && { adPlacements: [{ a: 1 }], adSlots: [{ a: 1 }, { a: 2 }], playerAds: [{ a: 1 }] },
});
const watch = id => `<title>Video</title><script>window.ytcfg = { get: name => ({ INNERTUBE_CONTEXT: { client: { clientName: 'WEB' } }, STS: 1, VISITOR_DATA: 'v' })[name] }; var newAds = { list: [1] };</script>
<script>var began = performance.now(); var ytInitialPlayerResponse = ${JSON.stringify(player(id, true))};</script><script>var stopped = performance.now() - began, first = JSON.stringify(ytInitialPlayerResponse), later = ytInitialPlayerResponse;
  // The player of YouTube takes the first answer at once, and waits for its video.
  var movie_player = Object.assign(document.createElement('div'), { id: 'movie_player', now: ytInitialPlayerResponse.streamingData.url, given: 0, state: 3, getVideoData: () => ({ video_id: later.videoDetails.videoId }), getPlayerState() { return this.state; },
    loadVideoByPlayerVars({ raw_player_response: r }) { this.now = r.streamingData.url; this.given++; } });
  document.documentElement.append(movie_player);</script>`;
/** What the page got, for a person who only looks at the ads and at the video. */
const plain = answer => ({ ads: ['adPlacements', 'adSlots', 'playerAds'].filter(key => answer[key] !== undefined), video: answer.streamingData.url });
const CLEAN = { ads: [], video: 'fast' }, WITH_ADS = { ads: ['adPlacements', 'adSlots', 'playerAds'], video: 'slow' };

const WRITTEN = { title: 'say "adsHere", "q": 1', adsHere: [{ a: 'q"' }], last: 1 };

let lists;
before(async () => { lists = await listen((q, s) => q.url === '/blocking.txt' ? s.end('[Adblock Plus 2.0]\n||ads.test^\n') : q.url === '/newer.txt' ? s.end(NEWER) : q.url === '/costly.txt' ? s.end(COSTLY) : q.url === '/patterns.txt' ? s.end(PATTERNS) : q.url === '/undo.txt' ? s.end('! Title: undo\nyoutube-nocookie.com#@#+js()\n') : q.url === '/never.txt' ? undefined : s.writeHead(404).end()); });
after(() => lists.close());
const from = names => names.map(name => `http://localhost:${lists.port}/${name}`);

test('YouTube', { concurrency: 4 }, async t => {
  const check = (name, body) => t.test(name, async () => {
    const asked = [], apps = [], held = []; let second = 'good';
    const web = await proxy(async (q, s) => {
      const url = new URL(q.url, 'http://x'), parts = []; for await (const part of q) parts.push(part);
      const sent = q.method === 'POST' && JSON.parse(q.headers['content-encoding'] === 'gzip' ? gunzipSync(Buffer.concat(parts)) : Buffer.concat(parts));
      if (sent) asked.push({ path: url.pathname, sent, authorization: q.headers.authorization });
      const json = value => s.setHeader('content-type', 'application/json').end(JSON.stringify(value));
      const again = sent?.params === PREVIEW; if (again && second === 'slow') await new Promise(ok => held.push(ok));
      if (url.pathname === '/youtubei/v1/player') return again && second === 'broken' ? s.writeHead(500).end('no') : again && second === 'refused' ? json({ playabilityStatus: { status: 'UNPLAYABLE' } }) : json(player(sent.videoId, !again));
      if (url.pathname === '/youtubei/v1/get_watch') return json([{ playerResponse: player(sent.playerRequest.videoId, true) }, { watchNextResponse: { contents: 'more' } }]);
      if (url.pathname === '/youtubei/v1/reel_watch_sequence') return json({ entries: [{ command: { id: 1 } }, { command: { id: 2, isAd: true } }, { command: { id: 3 } }] });
      if (url.pathname === '/youtubei/v1/other') return json({ adSlots: [1] });
      if (url.pathname === '/written') return json(WRITTEN);
      s.setHeader('content-type', 'text/html').end(q.headers.host.includes('youtube') ? watch(url.searchParams.get('v') ?? 'one') : q.url === '/embed' ? `<iframe src="${SITE}/embed/one"></iframe>` : watch('other'));
    });
    const open = async ({ scriptlets = [], blocking = ['blocking.txt'], ready = 'on' }, url) => {
      const app = await launch({ proxy: web.port, blocking: { store: temporary('youtube'), lists: from(blocking), scriptlets: from(scriptlets) } });
      apps.push(app); await app.blocking(ready); await app.send(`do go ${url}`); await app.loaded(url);
      /** What `code`, a promise, gives in the page. */
      const run = async code => { await app.js(`window.out = ''; (async () => { try { out = JSON.stringify(await (${code})); } catch (e) { out = JSON.stringify(String(e)); } })(); 0`); return JSON.parse(await until(code, () => app.js('window.out'))); };
      const first = async () => plain(JSON.parse(await app.js('JSON.stringify(later)')));
      /** Whether the person ends with a fast video without ads, which comes a moment after the page. */
      const isClean = async () => { await until('the fast video', async () => await app.js('movie_player.now').catch(() => '') === 'fast'); assert.deepEqual(await first(), CLEAN); };
      return Object.assign(app, { run, first, isClean });
    };
    try { await body({ open, asked, held, second: how => { second = how; } }); } finally { held.forEach(ok => ok()); for (const app of apps) await app.kill(); web.close(); }
  });
  const post = (path, sent, more = '') => `fetch('/youtubei/v1/${path}?key=1', { method: 'POST', headers: { authorization: 'me' }, body: JSON.stringify(${JSON.stringify(sent)}) }).then(answer => answer${more})`;

  await Promise.all([
    check('a pattern of a list only takes out whole parts of an answer', async ({ open }) => {
      const app = await open({ scriptlets: ['patterns.txt'] }, `${SITE}/watch?v=one`), get = what => app.run(`fetch('/written?${what}?').then(answer => answer.json())`);
      const { adsHere, ...rest } = WRITTEN; assert.deepEqual(await get('other'), rest); assert.deepEqual(await get('title'), WRITTEN);
    }),
    check('takes the ads out of the answer in the page, and does not wait for them', async ({ open }) => {
      const app = await open({}, `${SITE}/watch?v=one`); assert.deepEqual(plain(JSON.parse(await app.js('first'))).ads, []); await app.isClean();
      const got = JSON.parse(await app.js('JSON.stringify(later)')); assert.equal(got.videoDetails.title, 'say "adSlots" and "adPlacements"');
      assert.equal(got.playbackTracking, 'of the person'); assert.deepEqual(got.playerConfig, { from: 'fast', playbackStartConfig: { startSeconds: 7 } });
      assert.equal(await app.js('String(later.adSlots) + String(later.playerAds)'), 'undefinedundefined');
    }),
    check('takes them out of what the page asks for later, however it asks', async ({ open, asked }) => {
      const app = await open({}, `${SITE}/watch?v=one`), sent = { context: { a: 1 }, videoId: 'two' }; await app.isClean(); asked.length = 0;
      assert.deepEqual(plain(await app.run(post('player', sent, '.json()'))), CLEAN);
      assert.deepEqual(asked.map(a => [a.sent, a.authorization]), [[sent, 'me'], [{ ...sent, params: PREVIEW }, 'me']]);
      assert.deepEqual(plain(JSON.parse(await app.run(post('player', sent, '.text()')))), CLEAN);
      const zipped = `(async () => { const body = await new Response(new Blob([${JSON.stringify(JSON.stringify(sent))}]).stream().pipeThrough(new CompressionStream('gzip'))).arrayBuffer(); const answer = await fetch(new Request('/youtubei/v1/player?key=1', { method: 'POST', headers: { 'content-encoding': 'gzip' }, body })); return [answer.url, answer.status, await answer.json()]; })()`;
      const [url, status, answer] = await app.run(zipped); assert.deepEqual([url, status, plain(answer)], [`${SITE}/youtubei/v1/player?key=1`, 200, CLEAN]);
      const parts = await app.run(post('get_watch', { context: { a: 1 }, playerRequest: { videoId: 'three' }, watchNextRequest: {} }, '.json()'));
      assert.deepEqual([plain(parts[0].playerResponse), parts[1].watchNextResponse], [CLEAN, { contents: 'more' }]);
      assert.deepEqual(asked.at(-1), { path: '/youtubei/v1/player', sent: { context: { a: 1 }, videoId: 'three', params: PREVIEW }, authorization: 'me' });
      for (const [type, read] of [['', 'JSON.parse(r.responseText)'], ['json', 'r.response']]) {
        const answer = await app.run(`new Promise(ok => { const r = new XMLHttpRequest(); r.open('POST', '/youtubei/v1/player?key=1'); r.responseType = '${type}'; r.onload = () => ok(${read}); r.send('${JSON.stringify(sent)}'); })`);
        assert.deepEqual(plain(answer).ads, [], type);
      }
    }),
    check('the page goes on while the second video does not come, and the player changes to it when it does', async ({ open, second, held }) => {
      second('slow'); const app = await open({}, `${SITE}/watch?v=one`), slow = { ads: [], video: 'slow' };
      const stopped = +await app.js('stopped'); assert.ok(stopped < 1000, `the page stopped for ${stopped} ms`); assert.deepEqual(await app.first(), slow);
      await until('the question', () => held.length); held.shift()(); await app.isClean(); assert.equal(await app.js('movie_player.given'), '1');
      // A person who already sees the video, or another one, keeps it.
      for (const busy of ['movie_player.state = 1', 'movie_player.getVideoData = () => ({ video_id: "two" })']) {
        await app.send(`do go ${SITE}/watch?v=${busy.length}`); await app.loaded(`${SITE}/watch?v=${busy.length}`); await app.js(`${busy}; 0`); await until('the question', () => held.length); held.shift()();
        await until('the second one', async () => (await app.first()).video === 'fast'); assert.equal(await app.js('movie_player.given'), '0', busy);
      }
      // One that never comes. Not even what the page asks for later waits for long.
      await app.send(`do go ${SITE}/watch?v=never`); await app.loaded(`${SITE}/watch?v=never`); const start = Date.now();
      assert.deepEqual(plain(await app.run(post('player', { videoId: 'two' }, '.json()'))), slow); const took = Date.now() - start; assert.ok(took < 8000, `${took} ms`);
      assert.deepEqual(await app.first(), slow); assert.equal(await app.js('movie_player.given'), '0');
    }),
    check('keeps the first video when the second one is no good', async ({ open, second }) => {
      for (const how of ['broken', 'refused']) {
        second(how); const app = await open({}, `${SITE}/watch?v=one`);
        assert.deepEqual(await app.first(), { ads: [], video: 'slow' }, how);
        assert.deepEqual(plain(await app.run(post('player', { videoId: 'two' }, '.json()'))), { ads: [], video: 'slow' }, how);
      }
    }),
    check('works before the lists arrive, and in a frame of another site', async ({ open, asked }) => {
      const app = await open({ blocking: ['never.txt'], ready: 'preparing' }, `${SITE}/watch?v=one`); await app.isClean();
      asked.length = 0; await app.send('do go http://blog.test/embed'); await app.loaded('http://blog.test/embed'); await until('the frame', () => asked.length);
      assert.deepEqual(asked[0].sent.params, PREVIEW);
    }),
    check('leaves the page as it was where the person wants the ads, and in every other site', async ({ open }) => {
      const native = `[fetch, JSON.parse, XMLHttpRequest.prototype.open].every(f => /\\[native code\\]/.test(Function.prototype.toString.call(f))) + ' ' + Object.getOwnPropertyNames(window).includes('bruma') + ' ' + !!Object.getOwnPropertyDescriptor(window, 'ytInitialPlayerResponse').get`;
      const app = await open({ scriptlets: ['newer.txt'] }, `${SITE}/watch?v=one`); assert.equal(await app.js(native), 'true false true');
      const other = await app.run(post('other', {}, '.json()')); assert.deepEqual(other, { adSlots: [1] });
      await app.send('do go http://news.test/'); await app.loaded('http://news.test/'); assert.deepEqual(await app.first(), WITH_ADS); assert.equal(await app.js(native), 'true false false'); assert.equal(await app.js('newAds.list.length'), '1');
      await app.send(`do go ${SITE}/watch?v=two`); await app.loaded(`${SITE}/watch?v=two`); await app.isClean();
      await app.send('do toggle-rule shows-ads'); await until('the ads', async () => (await app.first().catch(() => CLEAN)).video === 'slow'); assert.deepEqual(await app.first(), WITH_ADS);
      await app.loaded(); await app.send('do toggle-rule shows-ads'); await app.isClean();
    }),
    check('follows the newer rules of a list, without its code and without what it blocks', async ({ open }) => {
      const app = await open({ scriptlets: ['newer.txt'] }, `${SITE}/watch?v=one`);
      assert.equal(await app.js('String(newAds.list) + " " + String(window.broken)'), 'undefined undefined'); await app.isClean();
      assert.deepEqual((await app.run(post('reel_watch_sequence', {}, '.json()'))).entries.map(e => e.command.id), [1, 3]);
      assert.equal(await app.js(`JSON.stringify(JSON.parse('{"parsedAds":[1],"a":2}'))`), '{"a":2}');
      const undone = await open({ scriptlets: ['undo.txt'] }, `${SITE}/watch?v=one`); assert.deepEqual(await undone.first(), WITH_ADS);
    }),
    check('a list with a costly pattern does not make the page slow', async ({ open }) => {
      const app = await open({ scriptlets: ['costly.txt'] }, `${SITE}/watch?v=one`); await app.isClean(); const start = Date.now();
      assert.deepEqual(plain(await app.run(post('player', { videoId: 'two' }, '.json()'))), CLEAN); const took = Date.now() - start; assert.ok(took < 3000, `${took} ms`);
    }),
    check('blocks as always when the list with scriptlets is not there', async ({ open }) => {
      const app = await open({ scriptlets: ['gone.txt'] }, `${SITE}/watch?v=one`); await sleep(100); assert.equal((await app.state()).blocking, 'on'); await app.isClean();
    }),
  ]);
});
