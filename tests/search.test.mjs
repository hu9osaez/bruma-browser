// What the address bar asks the engine while somebody types, and what never leaves. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen, proxy } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
const found = { gat: ['gat', 'gato', 'gatos bebés', 'gato'], gato: ['gato', 'gatos bebés', 'gato montés'], cancion: ['cancion de cuna'] };
let web;
before(async () => { web = await proxy((q, s) => s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end('<title>La canción</title>page')); });
after(() => web.close());

const engine = async (slow = {}) => {
  const asked = [];
  const server = await listen(async (q, s) => {
    const url = new URL(q.url, 'http://x'), text = url.searchParams.get('q') ?? url.searchParams.get('query');
    asked.push(`${url.pathname.split('/')[1]} ${text}`);
    if (slow[text]) await sleep(slow[text]);
    if (text === 'broken') return s.writeHead(500).end('["broken",["broken heart"]]');
    if (text === 'strange') return s.writeHead(200).end('<html>');
    s.writeHead(200).end(JSON.stringify([text, found[text] ?? [], [], { more: true }]));
  });
  return { asked, server };
};
const PAUSE = 400;
const rows = s => s.suggestions.map(row => row.search ?? row.url);
const url = async app => (await app.state()).address;

test('What others look for', { concurrency: 4 }, async t => {
  const check = (name, body, slow) => t.test(name, async () => {
    const { asked, server } = await engine(slow), start = () => launch(config), config = { profile: temporary('profile'), answers: server.port, proxy: web.port };
    let app = await start(); const again = async () => { await app.quit(); return app = await start(); };
    const type = async text => { await app.send('do edit-address'); return app.send(`type ${text}`); };
    const shows = wanted => until('rows', async () => rows(await app.send('type')).join() === wanted.join()).catch(async () => assert.deepEqual(rows(await app.send('type')), wanted));
    try { await body({ app, asked, type, shows, again }); } finally { await app.kill(); server.close(); }
  });
  await Promise.all([
    check('what somebody types goes on with what others look for, and choosing one searches it', async ({ app, asked, type, shows }) => {
      let s = await type('gat'); assert.deepEqual([s.address, s.suggestions], ['gat', []]);
      await shows(['gato', 'gatos bebés']); assert.deepEqual(asked, ['www.google.com gat']);
      s = await app.send('key down'); s = await app.send('key down'); assert.deepEqual([s.address, s.row], ['gatos bebés', 1]);
      s = await app.send('key down'); assert.deepEqual([s.address, s.row], ['gat', null]);
      await app.send('key down'); await app.send('key return');
      await until('search', async () => await url(app) === 'https://www.google.com/search?q=gato');
    }),
    check('each key does not ask, and an answer that comes late says nothing', async ({ app, asked, type, shows }) => {
      await app.send('do edit-address'); await Promise.all(['g', 'a', 't'].map(key => app.send(`type ${key}`))); await until('question', () => asked.length); assert.deepEqual(asked, ['www.google.com gat']);
      const s = await app.send('type o'); assert.equal(s.address, 'gato'); await shows(['gatos bebés', 'gato montés']);
      await sleep(PAUSE); assert.deepEqual(rows(await app.send('type')), ['gatos bebés', 'gato montés']); assert.deepEqual(asked.slice(1), ['www.google.com gato']);
      await type('gat'); await until('question', () => asked.length === 3); await app.send('key escape'); await sleep(PAUSE * 2); assert.deepEqual((await app.send('type')).suggestions, []);
    }, { gat: PAUSE }),
    check('a letter that goes and comes back does not ask twice', async ({ app, asked }) => {
      await app.send('do edit-address'); await app.send('type ga'); await Promise.all(['type t', 'key delete', 'type t'].map(what => app.send(what))); await sleep(PAUSE * 2); assert.deepEqual(asked.filter(one => one.endsWith(' gat')), ['www.google.com gat']);
    }),
    check('the pages that somebody knows go first', async ({ app, type, shows }) => {
      await app.send('do go http://song.test/a'); await app.loaded('http://song.test/a'); await until('visit', async () => (await app.send('history')).length === 1);
      await type('cancion'); await shows(['http://song.test/a', 'cancion de cuna']);
      await app.send('key up'); await app.send('key return'); await until('search', async () => await url(app) === 'https://www.google.com/search?q=cancion%20de%20cuna');
    }),
    check('an address, a private tab and somebody who does not want it ask nothing', async ({ app, asked, type }) => {
      for (const text of ['gato.test', 'localhost:80', 'https://gato.test/?token=a', 'someone@gato.test', '+56 9 1234 5678']) { await type(text); await sleep(PAUSE / 2); await app.send('key escape'); }
      await app.send('do new-private-tab'); await type('gat'); await sleep(PAUSE); assert.deepEqual((await app.send('type')).suggestions, []); await app.send('do close-tab');
      await app.send('do toggle-suggestions'); await type('gat'); await sleep(PAUSE); assert.deepEqual([(await app.send('type')).suggestions, asked], [[], []]);
      await app.send('do toggle-suggestions'); await type('gat'); await until('question', () => asked.length === 1);
    }),
    check('an engine that fails leaves the address bar as it was', async ({ app, asked, type }) => {
      for (const text of ['broken', 'strange']) { const before = asked.length; await type(text); await until('question', () => asked.length > before); await sleep(PAUSE); assert.deepEqual((await app.send('type')).suggestions, []); }
      await app.send('key return'); await until('search', async () => await url(app) === 'https://www.google.com/search?q=strange');
    }),
    check('the engine of the person gets the questions and the searches, also the next time', async ({ app, asked, type, shows, again }) => {
      for (const [name, host, page] of [['duckduckgo', 'duckduckgo.com', 'https://duckduckgo.com/?q=gat'], ['bing', 'www.bing.com', 'https://www.bing.com/search?q=gat'], ['brave', 'search.brave.com', 'https://search.brave.com/search?q=gat'], ['ecosia', 'ac.ecosia.org', 'https://www.ecosia.org/search?q=gat']]) {
        await app.send(`do search-with ${name}`); await type('gat'); await shows(['gato', 'gatos bebés']); assert.equal(asked.at(-1), `${host} gat`);
        await app.send('key return'); await until(name, async () => await url(app) === page);
      }
      app = await again(); await app.send('do new-tab'); await type('gato'); await shows(['gatos bebés', 'gato montés']); assert.equal(asked.at(-1), 'ac.ecosia.org gato');
      await app.send('key return'); await until('the next time', async () => await url(app) === 'https://www.ecosia.org/search?q=gato');
    }),
  ]);
});
