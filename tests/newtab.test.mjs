import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

// `web` has the pages, where any host is another site. `meteo` answers what Bruma asks on its own, and `asked` is what it got.
let web, meteo; const asked = [];
const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="red"/></svg>';
const places = [
  { name: 'Valparaíso', latitude: -33.036, longitude: -71.62963, admin1: 'Región de Valparaíso', country: 'Chile' },
  { name: 'Valparaíso', latitude: 22.7681, longitude: -103.5686, admin1: 'Zacatecas', country: 'México' },
];
const day = { current: { temperature_2m: 18.4, weather_code: 0, is_day: 1 }, daily: { temperature_2m_max: [21.6], temperature_2m_min: [11.2] } };
before(async () => {
  web = await listen((q, s) => {
    const send = (type, text) => s.writeHead(200, { 'content-type': type }).end(text);
    if (q.url === '/icon.svg') return send('image/svg+xml', svg);
    if (q.url === '/list.txt') return send('text/plain', '[Adblock Plus 2.0]\n||ads.localhost^\n');
    if (q.url === '/ads') return send('text/html', `<title>Ads</title><script src="http://ads.localhost:${web.port}/1.js"></script><script src="http://ads.localhost:${web.port}/2.js"></script>`);
    if (q.url === '/favicon.ico') return s.writeHead(404).end();
    send('text/html', `<!doctype html><title>${q.headers.host.split('.')[0]}</title><link rel="icon" href="/icon.svg">hola`);
  });
  meteo = await listen((q, s) => {
    const url = new URL(q.url, 'http://x'); asked.push(url);
    const answer = url.pathname.includes('geocoding') ? url.searchParams.get('name') === 'nada' ? {} : { results: places } : day;
    s.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(answer));
  });
});
after(() => { web.close(); meteo.close(); });
const at = (host, page = '') => `http://${host}.localhost:${web.port}/${page}`;
// What a tile says when nobody gave it a name.
const own = host => `${host}.localhost:${web.port}`;
const inner = app => app.send('inner');
const state = async app => (await inner(app)).state;
const names = async app => (await state(app)).tiles.map(tile => tile.name);
const buttons = async app => (await inner(app)).controls.map(it => it.button).filter(Boolean);
const settle = (what, look, wanted) => { let seen; return until(what, async () => { try { assert.deepEqual(seen = await look(), wanted); return true; } catch { return false; } }, 10_000).catch(() => assert.deepEqual(seen, wanted)); };
const forecasts = port => asked.filter(url => url.pathname.endsWith('/forecast')).length;

test('The new tab', { concurrency: 4 }, async t => {
  const check = (name, body, config = {}, first = []) => t.test(name, async () => {
    const profile = temporary('profile'), start = (...urls) => launch({ profile, ...config }, ...urls), app = await start(...first);
    let last = app; const again = async () => { await last.quit(); return last = await start(); };
    try { if (first[0]) await app.loaded(first[0]); await body(app, { profile, again }); } finally { await last.kill(); }
  });
  await Promise.all([
    check('its box goes to an address', async app => {
      const { controls } = await inner(app); assert.ok(controls.some(it => it.field === 'Buscar con Google o escribir una dirección'));
      await app.send(`inner write ${at('one')}`); await app.send('inner accept'); await app.loaded(at('one'));
      await app.send('do new-tab'); await app.send('do find'); await app.send('inner accept'); assert.equal((await inner(app)).page, 'bruma://newtab', 'nothing to look for');
    }),
    check('its box searches with the engine of the person', async app => {
      await app.send('do search-with duckduckgo'); await app.send('inner write gatos'); await app.send('inner accept'); await until('search', async () => (await app.state()).address === 'https://duckduckgo.com/?q=gatos');
    }, { proxy: 1 }),
    check('the window can be as narrow as with any other page', async app => {
      assert.equal((await app.send('size 480 400')).width, 480); await app.send('inner press Agregar el clima'); assert.equal((await app.send('size 480 400')).width, 480);
      await app.send('do new-private-tab'); assert.equal((await app.send('size 480 400')).width, 480);
    }),
    check('it says the day and the hour, also after coming back to it', async app => {
      const { texts } = await inner(app); assert.match(texts[0], /^\p{Lu}[\p{L}]+, \d+ de \p{L}+$/u); assert.match(texts[1], /^\d+:\d\d$/); assert.match(texts[2], /^Buen/);
      assert.equal((await state(app)).ticks, true); await app.send(`do go ${at('one')}`); await app.loaded(at('one')); await app.send('do back');
      await settle('the clock', async () => (await state(app))?.ticks, true);
    }),
    check('the sites that a person uses are there once each, with their icon, also in the next run', async (app, { again }) => {
      await app.send(`do go ${at('one', 'more')}`); await app.loaded(at('one', 'more')); await app.send(`do go ${at('two')}`); await app.loaded(at('two'));
      const seen = async who => (await state(who)).tiles.map(({ address, icon, fixed }) => ({ address, icon, fixed }));
      const wanted = [at('one'), at('two')].map(address => ({ address, icon: true, fixed: false }));
      await settle('the icon in the tab', async () => (await app.state()).strip.items[0].icon, '#ff0000'); await sleep(300); await app.send('do new-tab');
      await settle('the tiles', async () => (await seen(app)).sort((a, b) => a.address < b.address ? -1 : 1), wanted);
      const next = await again(); await next.send('do new-tab');
      await settle('the tiles again', async () => (await seen(next)).length, 2); assert.ok((await seen(next)).every(tile => tile.icon));
      await next.send('do clear-history all'); await settle('no tiles', () => seen(next), []);
    }, {}, [at('one')]),
    check('a site that is deleted while Bruma looks for the most used does not come back', async (app, { profile, again }) => {
      const pages = 100_000, title = 'old site'; await app.quit();
      execFileSync('sqlite3', [path.join(profile, 'history.db'), `WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ${pages}) INSERT INTO page (address, title, folded, site, visits, last)
        SELECT 'https://old' || (i % 1000) || '.test/' || i, '${title}', '${title}', 'old' || (i % 1000) || '.test', 1, ${Date.now()} - i * 1000 FROM n`]);
      const next = await again(); await next.send('do clear-history all');
      for (let i = 0; i < 20; i++, await sleep(50)) assert.deepEqual(await names(next), []);
      for (const name of fs.readdirSync(profile)) if (name.startsWith('history')) assert.ok(!fs.readFileSync(path.join(profile, name)).includes(title), name);
      const last = await again(); await sleep(300); assert.deepEqual(await names(last), []);
    }),
    check('a private tab says what it is, and has neither tiles nor weather', async app => {
      await app.send(`do fix-tile ${at('one')} Uno`); await app.send(`do new-private-tab ${at('hidden')}`); await app.loaded(at('hidden'));
      await app.send('do new-private-tab'); const { texts, controls } = await inner(app);
      assert.ok(texts.includes('Pestaña privada')); assert.ok(!texts.includes('Uno')); assert.deepEqual(controls.map(it => it.field).filter(Boolean), ['Buscar con Google o escribir una dirección']);
      assert.ok(!controls.some(it => /clima|Fondo|Agregar/.test(it.button))); await app.send(`inner write ${at('two')}`); await app.send('inner accept'); await app.loaded(at('two'));
      assert.deepEqual((await app.state()).strip.items.map(tab => tab.private), [false, true, true]);
      await app.send('do new-tab'); await sleep(300); assert.deepEqual(await names(app), ['Uno'], 'nobody keeps what a private tab visits');
    }),
    check('a person fixes, changes, adds and takes away a tile', async (app, { again }) => {
      await sleep(300); await app.send('do new-tab'); await settle('the visited', () => names(app), [own('one')]);
      await app.send(`inner choose ${own('one')} | Fijar`); assert.deepEqual((await state(app)).tiles[0].fixed, true);
      await app.send(`inner choose ${own('one')} | Editar…`); await app.send(`fill ${at('one')} Uno`); await app.send('answer Guardar'); await settle('the new name', () => names(app), ['Uno']);
      await app.send('inner press Agregar un sitio'); await app.send('fill nada Dos'); await app.send('answer Guardar'); await app.send(`fill ${at('two')} Dos`); await app.send('answer Guardar');
      await settle('one more', () => names(app), ['Uno', 'Dos']);
      const next = await again(); await next.send('do new-tab'); assert.deepEqual(await names(next), ['Uno', 'Dos']);
      await next.send('inner choose Dos | Quitar'); await next.send('inner choose Uno | Quitar'); await settle('none', () => names(next), []);
      await next.send(`do fix-tile ${at('two')} Dos`); await next.send('inner choose Dos | Volver a mostrar los que quitaste'); await settle('the visited again', () => names(next), ['Dos', own('one')]);
      await next.send(`inner press ${own('one')}`); await next.loaded(at('one'));
    }, {}, [at('one')]),
    check('what somebody writes in a new tab stays in it, and no other has it', async app => {
      const box = async () => (await inner(app)).controls.find(it => it.field?.startsWith('Buscar con')).text;
      await app.send(`do new-tab ${at('one')}`); await app.loaded(at('one')); await app.send('do select-tab 0');
      await app.send('inner write hola'); await app.send('do select-tab 1'); await app.send('do select-tab 0'); assert.equal(await box(), 'hola');
      await app.send('do new-tab'); assert.equal(await box(), ''); await app.send('do select-tab 0'); assert.equal((await inner(app)).page, 'bruma://newtab');
      await app.send('do select-tab 2'); await app.send(`inner write ${at('two')}`); await app.send('inner accept'); await app.send('do select-tab 0'); await sleep(500);
      assert.equal((await inner(app)).page, 'bruma://newtab', 'the one that went to a page does not take it from the others'); assert.ok((await buttons(app)).includes('Agregar un sitio')); assert.equal((await state(app)).ticks, true);
    }),
    check('there is no room for more than ten', async app => {
      for (let i = 0; i < 10; i++) await app.send(`do fix-tile ${at(`s${i}`)} S${i}`);
      await assert.rejects(app.send(`do fix-tile ${at('more')}`), /no room/); assert.equal((await names(app)).length, 10); assert.ok(!(await buttons(app)).includes('Agregar un sitio'));
    }),
    check('nobody asks for the weather before a person chooses a city, nor again while it is recent', async (app, { profile, again }) => {
      assert.equal(asked.length, 0); await app.send('inner press Agregar el clima'); await app.send('inner write valpo'); await app.send('inner accept');
      await settle('the cities', async () => (await buttons(app)).filter(name => name.startsWith('Valparaíso')), ['Valparaíso, Región de Valparaíso, Chile', 'Valparaíso, Zacatecas, México']);
      await app.send('inner press Valparaíso, Región de Valparaíso, Chile'); await settle('the weather', async () => (await buttons(app)).includes('Clima en Valparaíso: 18°, Despejado'), true);
      assert.deepEqual([asked[0].searchParams.get('name'), asked[1].searchParams.get('latitude'), asked[1].searchParams.get('longitude')], ['valpo', '-33.0', '-71.6']);
      assert.deepEqual(asked.map(url => url.pathname.split('/')[1]), ['geocoding-api.open-meteo.com', 'api.open-meteo.com']);
      assert.match(fs.readFileSync(path.join(profile, 'settings.json'), 'utf8'), /-71\.6[^0-9]/);
      await app.send('do new-tab'); await sleep(300); assert.equal(forecasts(), 1, 'it is recent');
      await app.send('inner press Clima en Valparaíso: 18°, Despejado'); assert.ok((await inner(app)).texts.includes('Máxima 22°  ·  Mínima 11°')); assert.ok((await buttons(app)).includes('Datos de Open-Meteo, CC BY 4.0'));
      const next = await again(); await settle('the weather of the next run', async () => (await buttons(next)).includes('Clima en Valparaíso: 18°, Despejado'), true); assert.equal(forecasts(), 2);
      await next.send('inner press Clima en Valparaíso: 18°, Despejado'); await next.send('inner press Quitar el clima'); assert.ok((await buttons(next)).includes('Agregar el clima'));
      await next.send('inner press Agregar el clima'); await next.send('inner write nada'); await next.send('inner accept'); await settle('no city', async () => (await inner(next)).texts.includes('Ninguna ciudad se llama así.'), true);
      await next.send('inner press Usar mi ubicación'); await settle('the weather here', async () => (await buttons(next)).includes('Clima en Mi ubicación: 18°, Despejado'), true);
      assert.deepEqual([asked.at(-1).searchParams.get('latitude'), asked.at(-1).searchParams.get('longitude')], ['-33.5', '-70.6']);
    }, { answers: meteo.port, place: [-33.4567, -70.6483] }),
    check('without a permission or an answer the weather says so', async app => {
      await app.send('inner press Agregar el clima'); await app.send('inner press Usar mi ubicación'); assert.ok((await inner(app)).texts.some(text => text.startsWith('macOS no deja')));
      await app.send('inner write valpo'); await app.send('inner accept'); await settle('no answer', async () => (await inner(app)).texts.includes('No se pudo buscar. Revisa tu conexión.'), true);
    }, { answers: 1 }),
    check('what is behind is one that Bruma draws or a copy of a picture', async (app, { profile, again }) => {
      const copy = path.join(profile, 'newtab-picture.jpg'), big = '/System/Library/Desktop Pictures/Sonoma.heic';
      await app.send('inner press Bruma'); assert.equal((await state(app)).background, 'mist');
      await assert.rejects(app.send(`do keep-picture ${path.join(profile, 'newtab.json')}`), /not a picture/); assert.equal((await state(app)).background, 'mist');
      await app.send(`do keep-picture ${big}`); assert.equal((await state(app)).background, 'picture'); assert.ok(fs.statSync(copy).size < 6 << 20);
      const next = await again(); assert.equal((await state(next)).background, 'picture'); await next.send('inner press Ninguno'); assert.equal((await state(next)).background, 'none'); assert.equal(fs.existsSync(copy), false);
    }),
    t.test('it counts what was blocked, but not in a private tab', async () => {
      const store = temporary('test'), profile = temporary('profile'), app = await launch({ profile, blocking: { store, lists: [`http://localhost:${web.port}/list.txt`] } });
      try {
        await app.blocking('on'); const says = async () => (await inner(app)).texts.find(text => /bloquead/.test(text)); assert.equal(await says(), undefined);
        await app.send(`do new-private-tab ${at('a', 'ads')}`); await app.loaded(at('a', 'ads')); await app.send(`do new-tab ${at('a', 'ads')}`); await app.loaded(at('a', 'ads'));
        await app.send('do new-tab'); await settle('the count', says, '2 anuncios y rastreadores bloqueados');
      } finally { await app.kill(); fs.rmSync(store, { recursive: true, force: true }); }
    }),
  ]);
});
