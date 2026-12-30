// Ad blocking as a person sees it. A local proxy answers for every site, so nothing reaches the network.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

const LIST = `[Adblock Plus 2.0]
||ads.test^
@@||ads.test^*/allowed/
||ads.te^
||shop.test/log^$domain=~accounts.test
##.banner
`;
const page = '<title>News</title><p id=text>text</p><p class=banner>banner</p>'
  + ['/ad.js', '/x/allowed/ok.js'].map(p => `<script src="http://ads.test${p}"></script>`).join('') + '<script src="http://cdn.test/site.js"></script>';
/** The icon of a page comes when the rest is there, so it may be late for any check. */
const withoutIcon = asked => asked.filter(a => !a.endsWith('/favicon.ico')).sort();
const hidden = app => app.js('getComputedStyle(document.querySelector(".banner")).display').then(d => d === 'none');

let lists; const served = new Set;
before(async () => { lists = await listen((q, s) => served.add(q.url) && q.url === '/good.txt' ? s.end(LIST) : q.url === '/portal' ? s.setHeader('content-type', 'text/html').end('<html>Sign in to this Wi-Fi') : s.writeHead(500).end()); });
after(() => lists.close());
const from = (...names) => names.map(n => `http://localhost:${lists.port}/${n}`);

test('Blocking', { concurrency: 4 }, async t => {
  const check = (name, body) => t.test(name, async () => {
    const asked = [], store = temporary('test'), apps = [];
    const web = await proxy((q, s) => { asked.push(q.headers.host + q.url); if (q.url === '/never') return; s.writeHead(200, { 'content-type': q.url.endsWith('.js') ? 'text/javascript' : 'text/html', 'cache-control': 'no-store' }).end(q.url.endsWith('.js') ? '' : page); });
    const open = async (names, ...urls) => { const app = await launch({ proxy: web.port, blocking: { store, lists: from(...names) } }, ...urls); apps.push(app); return app; };
    const visit = async (app, url) => { asked.length = 0; await app.send(`do go ${url}`); await app.loaded(url); await sleep(200); return withoutIcon(asked); };
    try { await body({ open, visit, asked, store }); } finally { for (const app of apps) await app.kill(); web.close(); fs.rmSync(store, { recursive: true, force: true }); }
  });
  await Promise.all([
    check('blocks ads, hides their boxes and leaves the rest alone', async ({ open, visit }) => {
      const app = await open(['good.txt']); await app.blocking('on');
      assert.deepEqual(await visit(app, 'http://news.test/'), ['ads.test/x/allowed/ok.js', 'cdn.test/site.js', 'news.test/']);
      assert.equal(await hidden(app), true); assert.equal(await app.js('document.getElementById("text").offsetHeight > 0'), '1');
    }),
    check('stops only what a rule names, not what starts like it', async ({ open, visit, asked }) => {
      const app = await open(['good.txt']); await app.blocking('on'); await visit(app, 'http://shop.test/'); asked.length = 0;
      await app.js('for (const a of ["/log", "/log?a", "/log/a", "/logos/a.gif", "/login.gif"]) new Image().src = a; new Image().src = "http://ads.te/a.gif"; new Image().src = "http://ads.tel/a.gif"; 0');
      await until('the images', () => withoutIcon(asked).length >= 3); await sleep(300); assert.deepEqual(withoutIcon(asked), ['ads.tel/a.gif', 'shop.test/login.gif', 'shop.test/logos/a.gif']);
    }),
    check('can be turned off for one site, its subdomains included, and on again', async ({ open, visit, asked }) => {
      const app = await open(['good.txt'], 'http://www.news.test/'); await app.blocking('on'); await app.loaded('http://www.news.test/');
      asked.length = 0; await app.send('do toggle-rule shows-ads'); await until('reload with ads', () => asked.includes('ads.test/ad.js')); await app.loaded();
      assert.equal((await app.state()).blocking, 'off'); assert.equal(await hidden(app), false);
      assert.ok((await visit(app, 'http://m.news.test/')).includes('ads.test/ad.js'));
      assert.ok(!(await visit(app, 'http://other.test/')).includes('ads.test/ad.js')); assert.equal((await app.state()).blocking, 'on');
      assert.ok(!(await visit(app, 'http://fakenews.test/')).includes('ads.test/ad.js'));
      await visit(app, 'http://news.test/'); await app.send('do toggle-rule shows-ads'); await app.blocking('on'); await app.loaded();
      assert.ok(!(await visit(app, 'http://www.news.test/')).includes('ads.test/ad.js'));
    }),
    check('a private tab blocks too, and what it decides for a site is only for the private ones', async ({ open, visit, asked }) => {
      const app = await open(['good.txt'], 'http://news.test/'); await app.blocking('on'); await app.loaded('http://news.test/'); await sleep(200); await app.send('do new-private-tab');
      assert.deepEqual(await visit(app, 'http://news.test/'), ['ads.test/x/allowed/ok.js', 'cdn.test/site.js', 'news.test/']); assert.equal(await hidden(app), true);
      asked.length = 0; await app.send('do toggle-rule shows-ads'); await until('reload with ads', () => asked.includes('ads.test/ad.js')); await app.loaded(); assert.equal((await app.state()).blocking, 'off');
      await app.send('do select-tab 0'); assert.equal((await app.state()).blocking, 'on'); assert.ok(!(await visit(app, 'http://news.test/')).includes('ads.test/ad.js'));
      await app.send('do select-tab 1'); await app.send('do close-tab'); await app.send('do new-private-tab'); assert.ok(!(await visit(app, 'http://news.test/')).includes('ads.test/ad.js'), 'it ended with the last private tab');
      await app.send('do select-tab 0'); await app.send('do toggle-rule shows-ads'); await app.blocking('off'); await app.send('do select-tab 1'); await app.blocking('off');
    }),
    check('a page cannot turn it off with a visit that it does not make', async ({ open, visit, asked }) => {
      const app = await open(['good.txt'], 'http://free.test/'); await app.blocking('on'); await app.loaded('http://free.test/'); await app.send('do toggle-rule shows-ads'); await app.blocking('off'); await app.loaded();
      await visit(app, 'http://news.test/'); await app.js("location.hash = 'x'; location = 'http://free.test/never'; 0"); await until('it asks', () => asked.includes('free.test/never')); await app.js('stop(); 0'); await sleep(500); asked.length = 0;
      await app.js("new Image().src = 'http://ads.test/a.gif'; new Image().src = 'http://cdn.test/b.gif'; 0"); await until('the images', () => asked.includes('cdn.test/b.gif')); await sleep(200); assert.deepEqual(withoutIcon(asked), ['cdn.test/b.gif']);
      assert.ok((await visit(app, 'http://free.test/')).includes('ads.test/ad.js'));
      await visit(app, 'http://news.test/'); asked.length = 0; await app.js("location = 'http://free.test/'; setTimeout(() => location = 'http://free.test/', 1); 0"); await app.loaded('http://free.test/'); await until('its ads', () => asked.includes('ads.test/ad.js'));
    }),
    check('turning it off in one tab does not change a tab it opened', async ({ open, asked }) => {
      const app = await open(['good.txt'], 'http://news.test/'); await app.blocking('on'); await app.loaded('http://news.test/');
      await app.js(`document.body.insertAdjacentHTML('afterbegin', '<button id=open onclick="window.open(\\'http://other.test/\\')">open</button>'); 0`); await app.click('#open'); await app.loaded('http://other.test/');
      await app.send('do select-tab 0'); await app.send('do toggle-rule shows-ads'); await app.blocking('off'); await app.loaded();
      await app.send('do select-tab 1'); asked.length = 0; await app.send('do reload'); await until('reload', () => asked.includes('cdn.test/site.js')); await sleep(300);
      assert.ok(!asked.includes('ads.test/ad.js')); assert.equal((await app.state()).blocking, 'on');
    }),
    check('protects the first page of the next start, even without the lists server', async ({ open, asked }) => {
      const first = await open(['good.txt']); await first.blocking('on'); await first.kill();
      asked.length = 0; const app = await open(['down'], 'http://news.test/'); await app.loaded('http://news.test/'); await sleep(200);
      assert.ok(asked.includes('cdn.test/site.js')); assert.ok(!asked.includes('ads.test/ad.js'));
    }),
    check('converts the lists again when another version of Bruma did it', async ({ open, store }) => {
      const file = `${store}/manifest.json`, read = () => JSON.parse(fs.readFileSync(file));
      const first = await open(['good.txt']); await first.blocking('on'); await first.kill(); const { version, ...old } = read();
      const same = await open(['good.txt']); await same.blocking('on'); await sleep(1500); await same.kill(); assert.deepEqual(read().lists, old.lists, 'nothing changed');
      fs.writeFileSync(file, JSON.stringify(old)); const app = await open(['good.txt']); await until('new rules', () => read().version === version && read().lists[0] !== old.lists[0]); assert.equal((await app.state()).blocking, 'on');
    }),
    check('does not take a sign-in page or a half download for a list', async ({ open, store }) => {
      for (const names of [['portal'], ['good.txt', 'down?half']]) {
        const app = await open(names); await until('the last answer', () => served.has(`/${names.at(-1)}`)); await sleep(2000);
        assert.equal((await app.state()).blocking, 'preparing'); assert.ok(!fs.existsSync(`${store}/manifest.json`), names.join()); await app.kill();
      }
    }),
  ]);
});
