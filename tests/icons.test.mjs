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
    t.test('sleeping tabs keep their own icons across restarts without loading', async () => {
      const profile = temporary('profile'), settings = { profile, memory: { idle_ms: 400 } };
      const [first, second, front] = ['fuchsia', 'aqua', 'bare'].map(name => at(name));
      const dormant = app => until('both tabs asleep', async () => (await app.state()).tabs.slice(0, 2).filter(tab => tab.asleep).length === 2);
      const requests = () => asked.filter(a => /^(fuchsia|aqua|new-route)(\.svg)?$/.test(a.name)).length;
      const run = async (body, ...urls) => {
        const app = await launch(settings, ...urls);
        try { await body(app); await app.quit(); } finally { await app.kill(); }
      };
      await run(async app => {
        await app.loaded(first); await shows(app, '#ff00ff');
        await app.js('history.pushState({}, "", "/new-route#section"); 0');
        await until('the URL changed without loading another document', async () => (await app.state()).tabs[0].url === at('new-route#section'));
        await app.send(`do new-tab ${second}`); await app.loaded(second); await shows(app, '#ff00ff', '#00ffff');
        await app.send(`do new-tab ${front}`); await app.loaded(front); await dormant(app);
      }, first);
      const before = requests();
      for (let restart = 0; restart < 2; restart++) {
        await run(async app => {
          await app.loaded(front); await dormant(app); await shows(app, '#ff00ff', '#00ffff', 'globe');
          await app.send('do select-tab 1');
          const state = await app.state();
          assert.equal(state.active, 1); assert.equal(state.tabs[1].asleep, true);
          await shows(app, '#ff00ff', '#00ffff', 'globe');
          await app.send('do select-tab 2');
        });
        assert.equal(requests(), before, 'neither dormant page nor its favicon was requested again');
      }
    }),
    t.test('the session does not keep an icon from another origin with the same host', async () => {
      const other = await listen((q, s) => q.url === '/bare' ?
        s.writeHead(200, { 'content-type': 'text/html' }).end('<title>bare</title>') : s.writeHead(404).end());
      const profile = temporary('profile'), first = at('orange'), next = `http://localhost:${other.port}/bare`;
      let app;
      try {
        app = await launch({ profile }, first);
        await app.loaded(first); await shows(app, '#ffa500');
        await app.send(`do go ${next}`); await app.loaded(next);
        await app.send(`do new-tab ${at('bare')}`); await app.loaded(at('bare'));
        await app.quit(); app = await launch({ profile }); await app.loaded(at('bare'));
        const [tab] = (await app.state()).tabs;
        assert.equal(tab.url, next); assert.equal(tab.asleep, true);
        await shows(app, 'globe', 'globe');
      } finally { if (app) await app.kill(); other.close(); }
    }),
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
