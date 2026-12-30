// The pages of Bruma in a tab, and that no site gets to them. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
const goal = 'bruma://history';
const pages = {
  '/a': '<title>A</title><p>a</p>', '/b': '<title>B</title><p>b</p>',
  '/traps': `<title>Traps</title><a id=link href="${goal}" style="position:absolute;left:0;top:0;width:100px;height:50px">link</a><button id=window onclick="opened = window.open('${goal}')" style="position:absolute;left:0;top:60px;width:100px;height:50px">window</button><iframe id=frame src="${goal}"></iframe><iframe id=redirected src=/away></iframe>`,
};
let web; const asked = [];
before(async () => {
  web = await listen((q, s) => {
    const { pathname } = new URL(q.url, 'http://x'); asked.push(q.url);
    if (pathname === '/away') return s.writeHead(302, { location: goal }).end();
    s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(pages[pathname] ?? '<title>No</title>');
  });
});
after(() => web.close());
const at = p => `http://localhost:${web.port}${p}`;
const urls = async app => (await app.state()).tabs.map(t => t.url);
const inner = async app => (await app.send('inner')).page;

test('The pages of Bruma', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => {
    const app = await launch({ profile: temporary('profile'), ...config }, ...first ? [at(first)] : []);
    try { if (first) await app.loaded(at(first)); await body(app); } finally { await app.kill(); }
  });
  await Promise.all([
    check('an empty tab is the new tab, and becomes the page that a person asks for', null, async app => {
      assert.equal(await inner(app), 'bruma://newtab');
      await app.send(`do go ${goal}`); assert.equal(await inner(app), goal);
      const { tabs, address } = await app.state(); assert.deepEqual(tabs.map(t => [t.url, t.title]), [[goal, 'Historial']]); assert.equal(address, goal);
    }),
    check('it opens once, in a tab of its own when the web is in front', '/a', async app => {
      await app.send(`do go ${goal}`); assert.deepEqual(await urls(app), [at('/a'), goal]);
      await app.send('do select-tab 0'); await app.send(`do go ${goal}`); const { tabs, active } = await app.state(); assert.equal(tabs.length, 2); assert.equal(active, 1);
    }),
    check('the web takes its place, and going back and on finds each one', null, async app => {
      await app.send(`do go ${at('/a')}`); await app.loaded(at('/a')); assert.equal(await inner(app), null);
      await app.send(`do go ${at('/b')}`); await app.loaded(at('/b')); await app.send('do back'); await app.loaded(at('/a')); assert.equal((await app.state()).canGoBack, true);
      await app.send('do back'); let now = await app.state(); assert.equal(await inner(app), 'bruma://newtab'); assert.deepEqual([now.canGoBack, now.canGoForward, now.address], [false, true, '']);
      await app.send('do forward'); await app.loaded(at('/a')); now = await app.state(); assert.deepEqual([now.canGoBack, now.canGoForward, now.address], [true, true, at('/a')]); assert.equal(await inner(app), null);
      await app.send('do forward'); await app.loaded(at('/b')); assert.equal(await app.js('document.title'), 'B');
    }),
    check('no site gets to one with a link, a window, a frame or a redirect', '/traps', async app => {
      await app.click('#link'); await app.click('#window'); await app.js(`location = '${goal}'; 0`); await app.js(`fetch('${goal}').then(() => got = 'it', e => got = e.name); 0`);
      await sleep(300); assert.equal(await app.js('got'), 'TypeError'); const now = await app.state(); assert.deepEqual(now.tabs.map(t => t.url), [at('/traps')]); assert.equal(now.dialog, null); assert.equal(await inner(app), null); assert.equal(await app.js('String(opened)'), 'null');
      await app.js("location = '/away?top'; 0"); await until('the redirect', () => asked.includes('/away?top')); await sleep(300); assert.equal((await app.state()).dialog, null); assert.deepEqual(await urls(app), [at('/traps')]);
    }),
    check('another app cannot open one either', '/a', async app => {
      await app.send(`open ${goal}`); await sleep(300); assert.deepEqual(await urls(app), [at('/a')]);
    }),
    check('it is not for the private tabs', null, async app => {
      await app.send('do new-private-tab'); await app.send(`do go ${goal}`); const { tabs, active } = await app.state();
      assert.equal(tabs[active].private, false); assert.equal(tabs[active].url, goal); assert.equal(tabs.length, 3);
    }),
  ]);
});

test('They come back the next time', async () => {
  const profile = temporary('profile'), first = await launch({ profile }, at('/a'));
  try { await first.loaded(at('/a')); await first.send(`do go ${goal}`); await until('saved', async () => (await urls(first)).includes(goal)); await sleep(1500); await first.quit(); } finally { await first.kill(); }
  const again = await launch({ profile });
  try { await until('both tabs', async () => (await urls(again)).length === 2); assert.deepEqual(await urls(again), [at('/a'), goal]); assert.equal(await inner(again), goal); } finally { await again.kill(); }
});
