// Who sees the welcome and who must not, what each step changes, and how it ends. Needs bench/setup.sh and bundle.sh.
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs'; import { chrome } from './browsers.mjs';

let server; before(async () => { server = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end('<title>A</title>')); }); after(() => server.close());
const at = p => `http://localhost:${server.port}${p}`;
const WELCOME = 'bruma://welcome', NEW = 'bruma://newtab';
const home = process.env.CFFIXED_USER_HOME = temporary('home');
const shown = async app => (await app.send('inner')).page;
const step = async app => (await app.send('inner')).state.step;
const press = async (app, ...names) => { for (const name of names) await app.send(`inner press ${name}`); };
const control = async (app, name) => (await app.send('inner')).controls.find(c => c.button === name);
const kept = profile => { try { return JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))); } catch { return {}; } };
const run = async (config, urls, body) => { const app = await launch(config, ...urls); try { await body(app); } finally { await app.kill(); } };
/** It opens at the end of the start, so its absence needs a while. */
const never = async app => { await sleep(700); assert.notEqual(await shown(app), WELCOME); };

test('Who sees the welcome', { concurrency: 4 }, async t => {
  await Promise.all([
    t.test('somebody new, once, even when it ends badly', async () => {
      const profile = temporary('profile');
      await run({ profile, welcome: true }, [], async app => {
        await until('welcome', async () => await shown(app) === WELCOME); assert.equal((await app.state()).tabs.length, 1);
        await until('kept', () => kept(profile).welcomed === true);
      });
      await run({ profile, welcome: true }, [], async app => { await never(app); assert.equal((await app.state()).tabs.some(x => x.url === WELCOME), false); });
    }),
    t.test('nobody who closed Bruma with it open', async () => {
      const profile = temporary('profile');
      await run({ profile, welcome: true }, [], async app => { await until('welcome', async () => await shown(app) === WELCOME); await app.send('do new-tab'); await app.send(`do go ${at('/a')}`); await app.loaded(at('/a')); await app.quit(); });
      await run({ profile, welcome: true }, [], async app => { await app.loaded(at('/a')); await never(app); assert.deepEqual((await app.state()).tabs.map(x => x.url), [at('/a')]); });
    }),
    t.test('nobody who asks for a page', async () => { const profile = temporary('profile'); await run({ profile, welcome: true }, [at('/a')], async app => { await app.loaded(at('/a')); await never(app); assert.equal((await app.state()).tabs.length, 1); }); }),
    t.test('no automated run that does not ask for it, and none without a profile', async () => { await run({ profile: temporary('profile') }, [], never); await run({ welcome: true }, [], never); }),
    ...['session.json', 'history.db', 'bookmarks.json', 'settings.json'].map(file => t.test(`nobody who only has ${file}`, async () => {
      const old = temporary('profile'), profile = temporary('profile');
      await run({ profile: old }, [at('/a')], async app => {
        await app.loaded(at('/a')); await app.send('do toggle-column'); if (file === 'bookmarks.json') await app.send('do keep-page');
        await until(file, () => fs.existsSync(path.join(old, file))); await app.quit();
      });
      fs.copyFileSync(path.join(old, file), path.join(profile, file)); await run({ profile, welcome: true }, [], never);
    })),
  ]);
});

test('What it does', { concurrency: 4 }, async t => {
  const check = (name, body) => t.test(name, async () => { const profile = temporary('profile'); await run({ profile, welcome: true }, [], async app => { await until('welcome', async () => await shown(app) === WELCOME); await body(app, profile); }); });
  await Promise.all([
    check('it goes on and back, and ends in a new tab', async app => {
      assert.equal(await step(app), 1); assert.equal(await control(app, 'Atrás'), undefined); await press(app, 'Siguiente', 'Siguiente'); assert.equal(await step(app), 3);
      await press(app, 'Atrás'); assert.equal(await step(app), 2); await press(app, 'Siguiente', 'Empezar a navegar');
      assert.equal(await shown(app), NEW); assert.equal((await app.state()).tabs.length, 1); assert.equal((await app.state()).canGoBack, false);
    }),
    check('what the person chooses applies at once and stays', async (app, profile) => {
      await press(app, 'Siguiente'); assert.equal((await control(app, 'Pestañas arriba')).on, true); assert.equal((await control(app, 'Completar lo que escribes')).on, true);
      await press(app, 'Pestañas al costado', 'Pestañas al costado', 'DuckDuckGo', 'Completar lo que escribes'); assert.equal((await app.state()).side, 'left');
      assert.equal((await control(app, 'Pestañas al costado')).on, true); assert.equal((await control(app, 'Pestañas arriba')).on, false); assert.equal((await control(app, 'Completar lo que escribes')).on, false);
      assert.ok((await app.send('inner')).texts.includes('Nadie recibe lo que escribes hasta que presionas Intro.'));
      await app.send('do toggle-column'); assert.equal((await control(app, 'Pestañas arriba')).on, true, 'the menu changes it too');
      await until('kept', () => { const { search, tabs } = kept(profile); return tabs?.side === 'top' && search?.engine === 'duckduckgo' && search.suggests === false; });
    }),
    check('leaving changes nothing more', async (app, profile) => {
      await until('kept', () => kept(profile).welcomed === true); const first = kept(profile); await press(app, 'Omitir'); assert.equal(await shown(app), NEW); await sleep(700); assert.deepEqual(kept(profile), first);
    }),
    check('its third step brings bookmarks', async app => {
      chrome(home, { Default: { bar: [['uno', at('/a')]] } }); await press(app, 'Siguiente', 'Siguiente'); assert.equal((await control(app, 'Chrome')).on, true);
      await press(app, 'Traer marcadores'); assert.deepEqual((await app.send('bookmarks')).tree.bar.map(b => b.name), ['uno']); assert.equal(await step(app), 3);
      const said = async () => (await app.send('inner')).texts.some(x => x.startsWith('Chrome: llegó 1 marcador.')); assert.ok(await said()); await app.send('do toggle-column'); assert.ok(await said(), 'it is drawn again');
      // An automated run asks nothing of the system.
      await press(app, 'Hacer predeterminado');
    }),
    check('Escape leaves it, but not while there is something to leave in the address', async app => { await app.send('do edit-address'); await app.send('key escape'); assert.equal(await shown(app), WELCOME); await app.send('key escape'); assert.equal(await shown(app), NEW); }),
    check('the menu opens it again', async app => { await press(app, 'Omitir'); await app.send(`do go ${WELCOME}`); assert.equal(await shown(app), WELCOME); assert.equal(await step(app), 1); }),
  ]);
});
