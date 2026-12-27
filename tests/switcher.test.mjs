// The panel that looks for an open tab, in the real app. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { launch, sleep, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

let web;
const TITLES = { a: 'Canción de cuna', b: 'Correo', c: 'Mapa del metro', d: 'Recetas' };
before(async () => { web = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(`<!doctype html><title>${TITLES[q.url.slice(1)]}</title><button id=go style="width:100px;height:50px" onclick="const w = window.open(''); w.document.title = 'Aviso'; setTimeout(() => w.close(), 1500)">go</button><script>onkeydown = e => document.title = 'tecla ' + e.key</script>`)); });
after(() => web.close());
const at = p => `http://localhost:${web.port}/${p}`;
const open = async (app, ...pages) => { for (const p of pages) { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); } };
/** The titles in the panel, with a star for the one selected. */
const list = async app => { const { switcher } = await app.state(); return switcher && switcher.tabs.map((t, i) => t.title + (i === switcher.row ? '*' : '')).join(', '); };
const front = async app => { const s = await app.state(); return s.tabs[s.active].title; };

test('Looking for an open tab', { concurrency: 3 }, async t => {
  const check = (name, body, config = {}) => t.test(name, async () => { const app = await launch(config, at('a')); try { await app.loaded(at('a')); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('starts with the last one in use, finds by title and address, and goes there', async app => {
      await open(app, 'b', 'c', 'd'); await app.send('do select-tab 1'); await app.send('do select-tab 2'); await app.send('do search-tabs');
      assert.equal(await list(app), 'Correo*, Recetas, Canción de cuna, Mapa del metro');
      await app.send('key down'); await app.send('key down'); assert.equal(await list(app), 'Correo, Recetas, Canción de cuna*, Mapa del metro'); await app.send('key up');
      await app.send('type CANCION'); assert.equal(await list(app), 'Canción de cuna*'); await app.send('key return'); assert.equal(await front(app), 'Canción de cuna'); assert.equal(await list(app), null);
      await app.send('do search-tabs'); await app.send('type localhost /c'); assert.equal(await list(app), 'Mapa del metro*'); await app.send('type xx'); assert.equal(await list(app), ''); await app.send('key return'); assert.equal(await front(app), 'Canción de cuna');
    }),
    check('escape and the same keys close it, and the page gets the keyboard back', async app => {
      await app.send('do search-tabs'); await app.send('type z'); await app.send('key escape'); assert.equal(await list(app), null); assert.equal(await front(app), 'Canción de cuna');
      await app.send('key down'); await until('the key', async () => await front(app) === 'tecla ArrowDown', 5000);
      await app.send('do search-tabs'); assert.equal(await list(app), 'tecla ArrowDown*'); await app.send('do search-tabs'); assert.equal(await list(app), null);
    }),
    check('opens the group of the tab', async app => {
      await open(app, 'b', 'c'); await app.send('do group-tab 0'); const id = (await app.state()).groups[0].id; await app.send(`do toggle-group ${id}`);
      await app.send('do search-tabs'); await app.send('type cuna'); assert.equal((await app.state()).groups[0].collapsed, true); await app.send('key return'); const { active, groups } = await app.state(); assert.equal(active, 0); assert.equal(groups[0].collapsed, false);
    }),
    check('wakes no tab, not even the one where it goes, and knows when each one was in use', async app => {
      const asleep = async () => (await app.state()).tabs.map(t => t.asleep); await open(app, 'b', 'c', 'd'); await until('sleep', async () => (await asleep()).join() === 'true,true,true,false');
      await app.send('do search-tabs'); assert.equal(await list(app), 'Mapa del metro*, Correo, Canción de cuna, Recetas'); await app.send('type co'); await app.send('key down'); await sleep(300); assert.deepEqual(await asleep(), [true, true, true, false]);
      await app.send('key return'); assert.equal((await app.state()).active, 1); await sleep(300); assert.deepEqual((await asleep()).slice(0, 3), [true, true, true]);
    }, { memory: { awake: 1, idle_ms: 400 } }),
    check('follows a title that changes and a tab that closes, with the same one selected', async app => {
      await open(app, 'b', 'c'); await app.send('do search-tabs'); await app.send('key down'); assert.equal(await list(app), 'Correo, Canción de cuna*, Mapa del metro');
      await app.js('document.title = "Otro"; 0'); await until('the title', async () => await list(app) === 'Correo, Canción de cuna*, Otro', 5000); await app.send('key escape');
      await app.click('#go'); await until('pop-up', async () => await front(app) === 'Aviso'); await app.send('do search-tabs'); await app.send('key up'); await app.send('key up'); assert.equal(await list(app), 'Otro, Correo, Canción de cuna*, Aviso');
      await until('close', async () => (await app.state()).tabs.length === 3); assert.match(await list(app), /Canción de cuna\*/); await app.send('key return'); assert.equal(await front(app), 'Canción de cuna');
    }),
  ]);
});
