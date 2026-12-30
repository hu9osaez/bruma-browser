// The bookmarks of the other browsers: what comes and where it goes, what stays as it was, and what happens when macOS says no. Needs bench/setup.sh and bundle.sh.
import { test } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
import { launch, temporary, until } from '../bench/app.mjs'; import { CHROME, SAFARI, chrome, firefox, safari } from './browsers.mjs';

const at = name => `https://made-up.invalid/${name}`, page = name => [name, at(name)];
const brief = nodes => nodes.map(n => n.inside ? `${n.name} [${brief(n.inside)}]` : n.name).join(', ');
const tree = async app => { const { tree: t } = await app.send('bookmarks'); return `${brief(t.bar)} | ${brief(t.other)}`; };
const files = root => Object.fromEntries(fs.readdirSync(root, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).map(f => {
  const file = path.join(f.parentPath, f.name), { mtimeMs, size } = fs.statSync(file); return [file, [mtimeMs, size, fs.readFileSync(file, 'latin1')]];
}));
const list = async app => (await app.send('bookmarks import')).window;
const names = ({ controls }) => controls.map(c => c.button).filter(n => !['Elegir archivo…', 'Traer marcadores'].includes(n));
const button = (window, name) => window.controls.find(c => c.button === name);
const press = (app, ...all) => all.reduce((before, name) => before.then(() => app.send(`bookmarks import press ${name}`)).then(r => r.window), Promise.resolve());
const bring = 'Traer marcadores';

test('The bookmarks of the other browsers', { concurrency: 4 }, async t => {
  /** `fill` makes the other browsers of a new home folder. Nothing of the person is in reach. */
  const check = (name, fill, body) => t.test(name, async () => {
    const home = temporary('home'), profile = temporary('profile'), made = fill(home), open = () => { process.env.CFFIXED_USER_HOME = home; return launch({ profile }); };
    const app = await open();
    try { await app.send('do show-import'); await body(app, { home, made, open }); }
    finally {
      await app.kill();
      assert.deepEqual(fs.readdirSync(os.tmpdir()).filter(f => f.startsWith(`bruma-import-${app.pid}-`)), [], 'no copy stays');
    }
  });
  await Promise.all([
    check('each profile has its name and its folder, and the second time brings only what is new', home => chrome(home, {
      Default: { name: 'Personal', bar: [page('a'), ['Recetas', [page('b')]]], other: [page('c')] }, 'Profile 1': { name: 'Trabajo', bar: [page('d')] },
    }), async (app, { home, made }) => {
      const before = files(made), window = await list(app); assert.deepEqual(names(window), ['Chrome (Personal)', 'Chrome (Trabajo)']);
      assert.equal(button(window, bring).enabled, false); assert.deepEqual(window.controls.filter(c => c.on), []);
      const said = await press(app, 'Chrome (Personal)', 'Chrome (Trabajo)', bring);
      assert.equal(said.texts.at(-1), 'Chrome (Personal): llegaron 3 marcadores.\nChrome (Trabajo): llegó 1 marcador.\nCada navegador tiene su carpeta dentro de «Otros marcadores».');
      const all = ' | Importado de Chrome (Personal) [Barra de marcadores [a, Recetas [b]], c], Importado de Chrome (Trabajo) [Barra de marcadores [d]]'; assert.equal(await tree(app), all);
      assert.deepEqual(files(made), before, 'the other browser stays as it was');
      const again = await press(app, 'Chrome (Personal)', 'Chrome (Trabajo)', bring); assert.match(again.texts.at(-1), /^Chrome \(Personal\): ya tenías todos sus marcadores\.\nChrome \(Trabajo\): ya/); assert.equal(await tree(app), all);
      chrome(home, { 'Profile 1': { name: 'Trabajo', bar: [page('d'), page('e')] } }); await press(app, 'Chrome (Trabajo)', bring);
      assert.equal(await tree(app), all.replace('[d]', '[d, e]'));
    }),
    check('two folders with the same name stay apart the second time, and a very deep one comes', home => chrome(home, { Default: { bar: [['f', [page('a')]], ['f', [page('b')]]] } }), async (app, { home }) => {
      await press(app, 'Chrome', 'Chrome', bring); assert.equal(await tree(app), 'f [a], f [b] | ');
      const deep = Array.from({ length: 100 }).reduce(all => ['d', [all]], page('z'));
      chrome(home, { Default: { bar: [['f', [page('a')]], ['f', [page('b')]]], other: [['g', [page('c')]], ['g', [page('d')]]] } }); await press(app, 'Chrome', bring);
      chrome(home, { Default: { other: [['g', [page('c'), page('e')]], ['g', [page('d'), page('h')]], deep] } }); const said = await press(app, 'Chrome', bring);
      assert.match(said.texts.at(-1), /^Chrome: 3 nuevos y 2 que ya tenías\./); assert.match(await tree(app), /Importado de Chrome \[g \[c, e\], g \[d, h\], d \[d .*z\]+$/);
    }),
    check('the only browser is chosen already, and goes straight to an empty bar, which shows up', home => chrome(home, { Default: { bar: [page('a'), ['f', [page('b')]]], other: [page('c')] } }), async (app, { open }) => {
      const window = await list(app); assert.deepEqual(names(window), ['Chrome']); assert.equal(button(window, 'Chrome').on, true); assert.equal((await app.send('bookmarks')).bar, null);
      await press(app, bring); assert.equal(await tree(app), 'a, f [b] | c'); assert.deepEqual((await app.send('bookmarks')).bar.names, ['a', 'f']);
      await app.quit(); const next = await open(); try { assert.equal(await tree(next), 'a, f [b] | c'); } finally { await next.kill(); }
    }),
    check('Firefox tells what it did not write down yet, while it runs', home => firefox(home, [page('a'), page('b')]), async (app, { home, made: db }) => {
      const root = path.join(home, 'Library/Application Support/Firefox'), before = files(root);
      await press(app, bring); assert.equal(await tree(app), 'a, b | '); assert.deepEqual(files(root), before);
      db.exec("INSERT INTO moz_places VALUES (9, 'https://made-up.invalid/z')"); db.close();
    }),
    check('what macOS closes asks for its folder, and an open one is read', home => { safari(home, [page('a')]); fs.chmodSync(path.join(home, SAFARI, 'Bookmarks.plist'), 0); }, async (app, { home }) => {
      const window = await list(app); assert.deepEqual(names(window), ['Dar permiso para Safari']); assert.ok(window.texts.includes('macOS protege sus marcadores.')); assert.equal(button(window, bring), undefined);
      const allow = async folder => (await app.send(`bookmarks import allow Safari ${folder}`)).window, own = path.join(home, SAFARI);
      assert.ok((await allow(home)).texts.includes('En esa carpeta no hay marcadores de Safari.'));
      const refused = (await allow(own)).texts; assert.ok(refused.some(text => /^macOS sigue sin dejar leerlos\. Exporta/.test(text))); assert.ok(!refused.includes('En esa carpeta no hay marcadores de Safari.')); assert.equal(await tree(app), ' | ');
      fs.chmodSync(path.join(own, 'Bookmarks.plist'), 0o600); const open = await allow(own); assert.equal(button(open, 'Safari').on, true);
      await press(app, bring); assert.equal(await tree(app), 'a | ');
    }),
    check('a browser that goes away is not chosen any more', home => {
      safari(home, [page('a')]); fs.chmodSync(path.join(home, SAFARI, 'Bookmarks.plist'), 0); return { root: chrome(home, { Default: { bar: [page('b')] } }), db: firefox(home, [page('c')]) };
    }, async (app, { home, made: { root, db } }) => {
      assert.equal(button(await press(app, 'Chrome'), bring).enabled, true); fs.rmSync(root, { recursive: true });
      const window = (await app.send(`bookmarks import allow Safari ${home}`)).window; assert.ok(!names(window).includes('Chrome')); assert.equal(button(window, bring).enabled, false); assert.deepEqual(window.controls.filter(c => c.on), []); db.close();
    }),
    check('a broken file says so and changes nothing, and the others still come', home => {
      const root = chrome(home, { Default: { name: 'Uno', bar: [page('a')] }, 'Profile 1': { name: 'Dos', bar: [page('b')] } }); fs.writeFileSync(path.join(root, 'Default/Bookmarks'), '{"roots": [[[');
    }, async app => {
      const said = await press(app, 'Chrome (Uno)', 'Chrome (Dos)', bring); assert.match(said.texts.at(-1), /^Chrome \(Uno\): no se pudieron leer\..*\nChrome \(Dos\): llegó 1 marcador\./);
      assert.equal(await tree(app), ' | Importado de Chrome (Dos) [Barra de marcadores [b]]');
    }),
    check('a broken file next to a good one says that something is missing', home => {
      const root = chrome(home, { Default: { bar: [page('a')] } }), own = path.join(root, 'Default'); fs.copyFileSync(path.join(own, 'Bookmarks'), path.join(own, 'AccountBookmarks')); fs.writeFileSync(path.join(own, 'Bookmarks'), '{"roots": [[[');
    }, async app => {
      const said = await press(app, bring); assert.equal(said.texts.at(-1), 'Chrome: llegó 1 marcador. Uno de sus archivos está dañado, y lo que tenía quedó fuera.\nConservan las carpetas que tenían.'); assert.equal(await tree(app), 'a | ');
    }),
    check('an address that runs something does not come', home => chrome(home, { Default: { bar: [['mala', 'javascript:alert(1)'], page('a')] } }), async app => {
      await press(app, bring); assert.equal(await tree(app), 'a | ');
    }),
    check('without another browser there is still the file', () => {}, async app => {
      const window = await list(app); assert.ok(window.texts.includes('No encontramos otro navegador')); assert.deepEqual(names(window), []); assert.ok(button(window, 'Elegir archivo…').enabled);
    }),
  ]);
});
