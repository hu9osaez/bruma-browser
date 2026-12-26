// The icon of a site in its tab, in the real app.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

// Each color has a page `/red` with its icon `/red.svg`, which also offers another for the home screen of a phone.
let web; const asked = [];
const svg = color => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" fill="${color}"/></svg>`;
before(async () => {
  web = await listen((q, s) => {
    const name = q.url.slice(1), color = name.replace('.svg', ''); asked.push({ name, host: q.headers.host, cookie: q.headers.cookie });
    if (name === 'favicon.ico' || name === 'gone.svg') return s.writeHead(404).end();
    if (name === 'broken.svg') return s.writeHead(200, { 'content-type': 'image/svg+xml' }).end('not a picture');
    if (name === 'huge.svg') return s.writeHead(200, { 'content-type': 'image/svg+xml' }).end(svg('blue') + ' '.repeat(2 << 20));
    if (name.endsWith('.svg')) return s.writeHead(200, { 'content-type': 'image/svg+xml' }).end(svg(color));
    s.writeHead(200, { 'content-type': 'text/html' }).end(`<!doctype html><title>${name}</title>${name === 'bare' ? '' : `<link rel="icon" href="/${name}.svg"><link rel="apple-touch-icon" href="/touch-${name}.svg">`}${name}`);
  });
});
after(() => web.close());
const at = (page, host = 'localhost') => `http://${host}:${web.port}/${page}`;
const icons = async app => (await app.state()).strip.items.map(i => i.icon);
const shows = (app, ...wanted) => { let seen; return until(wanted.join(), async () => (seen = await icons(app)).join() === wanted.join(), 10_000).catch(() => assert.deepEqual(seen, wanted)); };

test('Icons', { concurrency: 4 }, async t => {
  const check = (name, body, config = {}, first = at('red')) => t.test(name, async () => { const app = await launch(config, first); try { await app.loaded(first); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('a tab has the icon of its site until it goes to another one', async app => {
      await shows(app, '#ff0000');
      await app.send('do new-tab'); assert.deepEqual(await icons(app), ['#ff0000', null]);
      await app.send('do close-tab'); await app.send(`do go ${at('bare', '127.0.0.1')}`); await app.loaded(at('bare', '127.0.0.1')); await shows(app, 'globe');
      assert.ok(!asked.some(a => a.name.startsWith('touch-')), 'nobody needs the one for a phone');
    }),
    check('a tab that sleeps keeps its icon', async app => {
      await shows(app, '#ff0000'); await app.send(`do new-tab ${at('lime', '127.0.0.1')}`);
      await until('the first one asleep', async () => (await app.state()).tabs[0].asleep); await shows(app, '#ff0000', '#00ff00');
    }, { memory: { idle_ms: 400 } }),
    ...['gone', 'broken', 'huge'].map(name => check(`a site whose icon is ${name} has a globe`, async app => {
      await until('the request', () => asked.some(a => a.name === `${name}.svg`)); await sleep(500); assert.deepEqual(await icons(app), ['globe']);
    }, {}, at(name))),
    check('a private tab asks for the icon without the cookies of the others', async app => {
      await app.js(`document.cookie = 'who=me; path=/'`); await app.send(`do new-tab ${at('teal')}`); await shows(app, '#ff0000', '#008080');
      await app.send('do new-private-tab'); await app.send(`do go ${at('navy')}`); await shows(app, '#ff0000', '#008080', '#000080');
      const cookie = name => asked.find(a => a.name === name).cookie; assert.equal(cookie('teal.svg'), 'who=me'); assert.equal(cookie('navy.svg'), undefined);
    }),
    t.test('the bar of bookmarks has the icons of the sites that somebody visited, alone when there is no name', async () => {
      const profile = temporary('profile'), [red, lime] = [at('red'), at('lime', '127.0.0.1')], globe = 'Página'; let app;
      fs.writeFileSync(path.join(profile, 'bookmarks.json'), JSON.stringify({ bar: [{ id: 3, name: 'Red', url: red }, { id: 4, name: '', url: lime }, { id: 5, name: 'More', inside: [{ id: 6, name: '', url: lime }] }], other: [] }));
      const items = async () => (await app.send('bookmarks')).bar.items, seen = async () => (await items()).map(i => `${i.name} ${i.icon}`).join();
      const bar = async (...icons) => { const wanted = `Red ${icons[0]}, ${icons[1]},More Carpeta`; await until(wanted, async () => await seen() === wanted, 10_000).catch(async () => assert.equal(await seen(), wanted)); };
      const go = async url => { await app.send(`do go ${url}`); await app.loaded(url); };
      const run = async (body, ...urls) => { app = await launch({ profile }, ...urls); try { await body(); await app.quit(); } finally { await app.kill(); } };
      await run(async () => {
        await app.loaded(red); await app.send('do toggle-bookmark-bar'); await bar('#ff0000', globe);
        const [named, alone] = await items(); assert.equal(named.hint, `Red\n${red}`); assert.deepEqual([alone.hint, alone.label], [lime, lime]); assert.ok(alone.width >= 20 && alone.width <= 30, `${alone.width}`);
        await app.send('do new-private-tab'); await go(lime); await shows(app, '#ff0000', '#00ff00'); await sleep(500); await bar('#ff0000', globe);
        await app.send('do close-tab'); await go(lime); await bar('#ff0000', '#00ff00'); assert.equal((await items())[1].hint, lime);
        // A row with nothing but an icon would say nothing.
        const { menu, icons: pictures } = await app.send('bookmarks menu 2'); assert.deepEqual([menu[0], pictures], [lime, ['#00ff00', null]]);
        // A page without an icon in front, so that the next runs do not see the others again.
        await go(at('bare')); await app.send('bookmarks press 1'); await app.loaded(lime); await go(at('bare'));
      }, red);
      await run(async () => { await bar('#ff0000', '#00ff00'); await app.send('do clear-history all'); assert.deepEqual(await app.send('history'), []); await bar('#ff0000', '#00ff00'); });
      await run(async () => { await bar('#ff0000', '#00ff00'); });
    }),
  ]);
});
