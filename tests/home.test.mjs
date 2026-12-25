// Where the home of a person is, how to get there and back, and what Bruma opens with. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
let web;
before(async () => { web = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(`<title>${q.url}</title>page`)); });
after(() => web.close());
const at = p => `http://localhost:${web.port}${p}`;
const tabs = async app => (await app.state()).tabs.map(tab => tab.url.replace(at(''), ''));
const reaches = (app, ...wanted) => until('tabs', async () => (await tabs(app)).join() === wanted.join()).catch(async () => assert.deepEqual(await tabs(app), wanted));
const HOME = 'Página de inicio';

test('The home', { concurrency: 4 }, async t => {
  const check = (name, body) => t.test(name, async () => {
    const profile = temporary('profile'), apps = [];
    const start = async (...urls) => { apps.push(await launch({ profile }, ...urls)); return apps.at(-1); };
    try { await body(start, profile); } finally { for (const app of apps) await app.kill(); }
  });
  const go = async (app, p) => { await app.send(`do go ${at(p)}`); await app.loaded(at(p)); };
  await Promise.all([
    check('the new tab is the home at first, and "Back" returns to where the person was', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await go(app, '/b');
      await app.send('do go-home'); let s = await app.state(); assert.deepEqual([s.tabs.map(tab => tab.url), s.canGoBack, s.canGoForward], [[''], true, false]); assert.equal((await app.send('inner')).page, 'bruma://newtab');
      await app.send('do back'); await app.loaded(at('/b')); assert.equal((await app.state()).canGoBack, true); await app.send('do back'); await app.loaded(at('/a'));
      // From home to a page, and all the way back.
      await app.send('do go-home'); await go(app, '/c'); await app.send('do back'); await reaches(app, ''); s = await app.state(); assert.deepEqual([s.canGoBack, s.canGoForward], [true, true]);
      await app.send('do back'); await reaches(app, '/a');
      // Twice at home is the same as once.
      await app.send('do go-home'); await app.send('do go-home'); await app.send('do back'); await reaches(app, '/a');
    }),
    check('an address can be the home, and what is not one changes nothing', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a'));
      await app.send(`do set-home ${at('/home')}`); await app.send('do go-home'); await app.loaded(at('/home')); await app.send('do back'); await app.loaded(at('/a'));
      assert.match((await app.send('do set-home the news').catch(e => ({ error: e.message }))).error, /not an address/); await app.send('do go-home'); await app.loaded(at('/home'));
      await app.send('do set-home'); await app.send('do go-home'); await reaches(app, '');
      await app.send('do set-home bruma://history'); await app.send('do go-home'); assert.equal((await app.send('inner')).page, 'bruma://history');
    }),
    check('its button is in the bar until the person takes it away', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); const has = async () => (await app.state()).bar.includes(HOME); assert.equal(await has(), true);
      await app.send('do toggle-home-button'); assert.equal(await has(), false); await app.quit(); app = await start(); assert.equal(await has(), false); await app.send('do toggle-home-button'); assert.equal(await has(), true);
    }),
    check('somebody who starts at home gets it, and the tabs of the last time can come back', async start => {
      let app = await start(at('/a'), at('/b')); await app.loaded(at('/a')); await reaches(app, '/a', '/b'); await app.send(`do set-home ${at('/home')}`); await app.send('do start-with home'); await app.quit();
      app = await start(); await app.loaded(at('/home')); await reaches(app, '/home'); await app.send('do reopen-tab'); await app.send('do reopen-tab'); await until('tabs', async () => (await tabs(app)).sort().join() === '/a,/b,/home'); await app.quit();
      // What another app opens goes before the home.
      app = await start(at('/c')); await app.loaded(at('/c')); await reaches(app, '/c'); await app.send('do set-home'); await app.quit();
      app = await start(); await sleep(500); await reaches(app, ''); await app.send('do start-with last-tabs'); await go(app, '/d'); await app.quit(); app = await start(); await reaches(app, '/d');
    }),
    check('a private tab goes home in another private one', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await app.send(`do new-private-tab ${at('/secret')}`); await app.loaded(at('/secret')); await app.send('do go-home');
      const { tabs } = await app.state(); assert.deepEqual(tabs.map(tab => [tab.url.replace(at(''), ''), tab.private]), [['/a', false], ['/secret', true], ['', true]]);
    }),
    check('an old file of settings gets the button and the engine that everybody gets', async (start, profile) => {
      fs.writeFileSync(path.join(profile, 'settings.json'), '{"tabs":{"side":"top"},"sites":{}}'); const app = await start(); assert.equal((await app.state()).bar.includes(HOME), true);
      await app.send('do toggle-suggestions'); const kept = JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))); assert.deepEqual([kept.search, kept.home], [{ engine: 'google', suggests: false }, { button: true, address: null, start: 'last-tabs' }]);
    }),
  ]);
});
