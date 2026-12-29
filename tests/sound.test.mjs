// Which tab sounds and which one the person muted, in the real app. A local proxy answers for every site, so nothing reaches the network.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { after, before, test } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { proxy } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
const SITE = 'http://sound.test', SUB = 'http://video.sound.test', OTHER = 'http://other.test';
/** Ten seconds without sound: WebKit plays them the same, and nobody hears the tests. */
const wav = Buffer.alloc(44 + 80_000, 128);
wav.write('RIFF', 0); wav.writeUInt32LE(36 + 80_000, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22); wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(8000, 28); wav.writeUInt16LE(1, 32); wav.writeUInt16LE(8, 34); wav.write('data', 36); wav.writeUInt32LE(80_000, 40);
const box = 'style="display:block;width:200px;height:50px"';
/** `/song` plays a file and `/synth` makes its sound, and both wait for a click. */
const pages = url => ({
  '/song': `<button id=go ${box} onclick="one.play()">go</button><audio id=one src=/sound.wav loop></audio>`,
  '/synth': `<button id=go ${box}>go</button><script>go.onclick = () => { window.context = new AudioContext(); const tone = context.createOscillator(), quiet = context.createGain(); quiet.gain.value = 0.0005; tone.connect(quiet).connect(context.destination); tone.start(); context.resume(); }</script>`,
  '/away': `<a id=link ${box} href="${url.searchParams.get('to')}">link</a>`,
}[url.pathname] ?? '');
let web;
before(async () => {
  web = await proxy((q, s) => {
    const url = new URL(q.url, `http://${q.headers.host}`);
    if (url.pathname === '/sound.wav') return s.writeHead(200, { 'content-type': 'audio/wav', 'content-length': wav.length }).end(wav);
    if (url.pathname === '/redirect') return s.writeHead(302, { location: url.searchParams.get('to') }).end();
    s.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' }).end(`<!doctype html><title>${url.host}${url.pathname}</title>${pages(url)}`);
  });
});
after(() => web.close());

/** What the strip shows of each tab: `null`, `playing` or `muted`. */
const sounds = async app => { const s = await app.state(); return s.tabs.map((_, i) => s.strip.items.find(item => item.tab === i)?.sound ?? null); };
/** What each page was told: `null` for a tab that sleeps. */
const muted = async app => (await app.state()).tabs.map(t => t.muted);
const shows = (app, wanted) => until(`sounds ${wanted}`, async () => String(await sounds(app)) === String(wanted), 10_000).catch(async () => assert.deepEqual(await sounds(app), wanted));
const menu = async (app, index, title) => {
  const item = (await app.state()).strip.items.find(item => item.tab === index);
  return app.send(`menu ${item.x + item.width / 2} ${item.y + item.height / 2}${title ? ` ${title}` : ''}`);
};
const offers = async (app, index) => (await menu(app, index)).menu.filter(title => /Silenciar|Reactivar|Mute|Unmute/.test(title));
/** What VoiceOver says of each tab with sound, muted or not. */
const spoken = async app => (await app.send('texts')).windows.flat().filter(text => /\((silenciada|reproduciendo sonido)\)/.test(text));
const go = async (app, url, end = url) => { await app.send(`do go ${url}`); await app.loaded(end); };
const open = async (app, url) => { await app.send(`do new-tab ${url}`); await app.loaded(url); };
const openPrivate = async (app, url) => { await app.send(`do new-private-tab ${url}`); await app.loaded(url); };
const playing = app => app.js('String(!one.paused && one.currentTime > 0)');
const play = async app => { await app.click('#go'); await until('playing', async () => await playing(app) === 'true'); };
const clockRuns = async app => { const before = +await app.js('one.currentTime'); await sleep(600); assert.notEqual(+await app.js('one.currentTime'), before); };

test('Sound of a tab', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => {
    const profile = temporary('profile'), apps = [];
    const start = async (...urls) => { const app = await launch({ profile, proxy: web.port, ...config }, ...urls); apps.push(app); return app; };
    try { const app = await start(...first ? [first] : []); if (first) await app.loaded(first); await body(app, start, profile); } finally { for (const app of apps) await app.kill(); }
  });
  await Promise.all([
    check('a tab says that it sounds only while it does, in front or behind, and Stop only pauses it', `${SITE}/song`, async app => {
      await shows(app, [null]); await play(app); await shows(app, ['playing']);
      await open(app, `${OTHER}/synth`); await shows(app, ['playing', null]); await app.click('#go'); await shows(app, ['playing', 'playing']);
      await app.js('context.close(); 0'); await shows(app, ['playing', null]);
      await app.send('do stop-sound 0'); await shows(app, [null, null]); await app.send('do select-tab 0');
      assert.equal(await app.js('String(one.paused)'), 'true'); assert.deepEqual(await muted(app), [false, false]);
    }),
    check('a muted tab goes on unheard, the others are as before, and it can sound again', `${SITE}/song`, async app => {
      assert.deepEqual(await offers(app, 0), ['Silenciar pestaña', 'Silenciar sound.test']);
      await play(app); await open(app, `${SITE}/song`); await play(app); await shows(app, ['playing', 'playing']);
      await menu(app, 0, 'Silenciar pestaña'); await shows(app, ['muted', 'playing']); assert.deepEqual(await muted(app), [true, false]);
      const said = (await spoken(app)).join('\n'); assert.match(said, /sound\.test\/song \(silenciada\)/); assert.match(said, /sound\.test\/song \(reproduciendo sonido\)/);
      await app.send('do select-tab 0'); assert.equal(await playing(app), 'true'); await clockRuns(app);
      assert.deepEqual(await offers(app, 0), ['Reactivar sonido de la pestaña', 'Silenciar sound.test']);
      // Its sound ends, and it stays muted and can be asked again.
      await app.js('one.pause(); 0'); await sleep(500); await shows(app, ['muted', 'playing']);
      await menu(app, 0, 'Reactivar sonido de la pestaña'); await shows(app, [null, 'playing']); assert.deepEqual(await muted(app), [false, false]);
      // A tab that never played can be muted, and nothing that it plays later is heard.
      await open(app, `${OTHER}/synth`); await menu(app, 2, 'Silenciar pestaña'); await shows(app, [null, 'playing', 'muted']);
      await app.click('#go'); await sleep(800); await shows(app, [null, 'playing', 'muted']);
    }),
    check('muting a site is that host only, for the tabs there now and later, until they leave', `${SITE}/song`, async app => {
      await play(app); await open(app, `${SUB}/song`); await play(app); await open(app, `${OTHER}/synth`); await app.click('#go'); await shows(app, ['playing', 'playing', 'playing']);
      await menu(app, 0, 'Silenciar sound.test'); await shows(app, ['muted', 'playing', 'playing']); assert.deepEqual(await muted(app), [true, false, false]);
      assert.deepEqual(await offers(app, 1), ['Silenciar pestaña', 'Silenciar video.sound.test']);
      // Opened later, by itself, through a redirect and by a link.
      await open(app, `${SITE}/synth`); await shows(app, ['muted', 'playing', 'playing', 'muted']); await app.click('#go'); await sleep(500); await shows(app, ['muted', 'playing', 'playing', 'muted']);
      await open(app, `${OTHER}/away?to=${SITE}/away`); assert.equal((await muted(app))[4], false);
      await app.click('#link'); await app.loaded(`${SITE}/away`); assert.equal((await muted(app))[4], true);
      await go(app, `${SUB}/away`); assert.equal((await muted(app))[4], false);
      await go(app, `${OTHER}/redirect?to=${SITE}/away`, `${SITE}/away`); assert.equal((await muted(app))[4], true);
      await app.send('do back'); await app.loaded(`${SUB}/away`); assert.equal((await muted(app))[4], false);
      await app.send('do duplicate-tab 0'); await app.loaded(`${SITE}/song`); assert.equal((await muted(app))[(await app.state()).active], true);
    }),
    check('one tab of a muted site can sound, and only it, only there', `${SITE}/song`, async app => {
      await play(app); await open(app, `${SITE}/song`); await play(app); await menu(app, 0, 'Silenciar sound.test'); await shows(app, ['muted', 'muted']);
      assert.deepEqual(await offers(app, 1), ['Reactivar sonido de la pestaña', 'Reactivar sonido de sound.test']);
      await menu(app, 1, 'Reactivar sonido de la pestaña'); await shows(app, ['muted', 'playing']); assert.deepEqual(await muted(app), [true, false]);
      await app.send('do reload'); await app.loaded(`${SITE}/song`); assert.deepEqual(await muted(app), [true, false]);
      await open(app, `${SITE}/song`); assert.deepEqual(await muted(app), [true, false, true]);
      // Leaving the host ends it, also for a page of Bruma, and going back does not bring it again.
      await app.send('do select-tab 1'); await go(app, `${OTHER}/away`); assert.equal((await muted(app))[1], false);
      await go(app, `${SITE}/song`); assert.equal((await muted(app))[1], true);
      await menu(app, 1, 'Reactivar sonido de la pestaña'); assert.equal((await muted(app))[1], false);
      await app.send('do go-home'); await go(app, `${SITE}/song`); assert.equal((await muted(app))[1], true);
    }),
    check('a tab muted by itself does not change with its site, and removing the site ends the exceptions', `${SITE}/song`, async app => {
      await open(app, `${SITE}/song`); await open(app, `${SITE}/song`);
      await menu(app, 0, 'Silenciar pestaña'); await menu(app, 2, 'Silenciar sound.test'); assert.deepEqual(await muted(app), [true, true, true]);
      await menu(app, 1, 'Reactivar sonido de la pestaña'); assert.deepEqual(await muted(app), [true, false, true]);
      await menu(app, 2, 'Reactivar sonido de sound.test'); assert.deepEqual(await muted(app), [true, false, false]);
      await menu(app, 2, 'Silenciar sound.test'); assert.deepEqual(await muted(app), [true, true, true]);
      // It goes with its own mute wherever it goes.
      await menu(app, 2, 'Reactivar sonido de sound.test'); await app.send('do select-tab 0'); await go(app, `${OTHER}/away`); assert.deepEqual(await muted(app), [true, false, false]);
    }),
    check('a tab keeps what was decided while it sleeps, and is muted when it wakes', `${SITE}/song`, async app => {
      await open(app, `${SITE}/away`); await open(app, `${OTHER}/away`); await open(app, `${OTHER}/song`);
      await menu(app, 2, 'Silenciar pestaña'); await app.send('do sleep-tab 0'); await app.send('do sleep-tab 2');
      await until('asleep', async () => { const { tabs } = await app.state(); return tabs[0].asleep && tabs[2].asleep; });
      await shows(app, [null, null, 'muted', null]); await menu(app, 1, 'Silenciar sound.test'); await shows(app, ['muted', 'muted', 'muted', null]);
      await app.wake(0); await app.loaded(`${SITE}/song`); assert.equal((await muted(app))[0], true);
      await app.wake(2); await app.loaded(`${OTHER}/away`); assert.equal((await muted(app))[2], true);
      // An exception is of the tab, and sleeping is not leaving its host, whether it was made before or meanwhile.
      await app.send('do select-tab 0'); await menu(app, 0, 'Reactivar sonido de la pestaña'); await app.send('do select-tab 1'); await app.send('do sleep-tab 0'); await until('asleep', async () => (await app.state()).tabs[0].asleep);
      await shows(app, [null, 'muted', 'muted', null]); await app.wake(0); await app.loaded(`${SITE}/song`); assert.equal((await muted(app))[0], false);
      await app.send('do select-tab 1'); await app.send('do sleep-tab 0'); await until('asleep', async () => (await app.state()).tabs[0].asleep); await menu(app, 0, 'Silenciar pestaña'); await menu(app, 0, 'Reactivar sonido de la pestaña');
      await app.wake(0); await app.loaded(`${SITE}/song`); assert.equal((await muted(app))[0], false);
      await app.send('do select-tab 2'); await app.send('do close-tab'); await app.send('do reopen-tab'); await app.loaded(`${OTHER}/away`); assert.equal((await muted(app))[2], false, 'a tab that comes back from the closed ones is another one');
    }),
    check('nothing of it is there the next time, in no tab, and nothing of it is written', `${SITE}/song`, async (app, start, profile) => {
      await open(app, `${OTHER}/away`); await open(app, `${SITE}/away`);
      await menu(app, 0, 'Silenciar sound.test'); await menu(app, 1, 'Silenciar pestaña'); await menu(app, 2, 'Reactivar sonido de la pestaña'); assert.deepEqual(await muted(app), [true, true, false]);
      await sleep(7500); await app.quit();
      const written = fs.readdirSync(profile).filter(name => /\.json$/.test(name)).map(name => fs.readFileSync(path.join(profile, name), 'utf8')).join();
      assert.ok(written.includes('sound.test') && !/mute|silenc/i.test(written), written);
      const again = await start(); await again.loaded(`${SITE}/away`); await shows(again, [null, null, null]);
      await again.wake(0); await again.loaded(`${SITE}/song`); await again.wake(1); await again.loaded(`${OTHER}/away`); assert.deepEqual(await muted(again), [false, false, false]);
      assert.deepEqual(await offers(again, 0), ['Silenciar pestaña', 'Silenciar sound.test']);
    }),
    check('private tabs start with the muted sites of the others, and what is decided in them ends with them', `${SITE}/away`, async app => {
      await menu(app, 0, 'Silenciar sound.test'); await openPrivate(app, `${SITE}/away`); await openPrivate(app, `${OTHER}/away`); assert.deepEqual(await muted(app), [true, true, false]);
      await menu(app, 2, 'Silenciar other.test'); await open(app, `${OTHER}/away`); assert.deepEqual(await muted(app), [true, true, true, false]);
      await menu(app, 1, 'Reactivar sonido de sound.test'); assert.deepEqual(await muted(app), [true, false, true, false]);
      // As with the rules of a site: what the others decide is for them too, unless they already said something else.
      await menu(app, 3, 'Silenciar other.test'); assert.deepEqual(await muted(app), [true, false, true, true]);
      await menu(app, 0, 'Reactivar sonido de sound.test'); assert.deepEqual(await muted(app), [false, false, true, true]);
      await menu(app, 0, 'Silenciar sound.test'); assert.deepEqual(await muted(app), [true, true, true, true]);
      await menu(app, 3, 'Reactivar sonido de other.test'); assert.deepEqual(await muted(app), [true, true, false, false]);
      await menu(app, 2, 'Silenciar other.test'); await app.send('do select-tab 1'); await app.send('do close-tab'); await app.send('do select-tab 1'); await app.send('do close-tab');
      await openPrivate(app, `${OTHER}/away`); await openPrivate(app, `${SITE}/away`); assert.deepEqual(await muted(app), [true, false, false, true]);
    }),
    check('it is the same with the tabs in a column and pinned, and an empty tab has no site', null, async app => {
      assert.deepEqual(await offers(app, 0), ['Silenciar pestaña']);
      await go(app, `${SITE}/song`); await play(app); await open(app, `${OTHER}/away`); await app.send('do toggle-column'); await shows(app, ['playing', null]);
      await menu(app, 0, 'Fijar pestaña'); await shows(app, ['playing', null]); await menu(app, 0, 'Silenciar pestaña'); await shows(app, ['muted', null]);
      await app.send('do toggle-column'); await shows(app, ['muted', null]); await menu(app, 0, 'Reactivar sonido de la pestaña'); await shows(app, ['playing', null]);
      const { strip } = await app.state(); assert.ok(strip.items[0].width < strip.items[1].width, 'still compact');
    }),
  ]);
});
