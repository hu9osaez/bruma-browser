// What a person keeps and finds again, what must never be kept, and what a deletion or a broken file cannot lose. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

/** The folder of the bar. */
const BAR = 1;
const SECRET = 'correct-horse-battery';
let server; const asked = [];
before(async () => { server = await listen((q, s) => { asked.push(q.url); s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(`<title>Title of ${q.url.slice(1)}</title>${q.url}`); }); });
after(() => server.close());
const at = p => `http://localhost:${server.port}${p}`;

// Nothing here may touch the home folder of the person, not even by mistake.
const home = process.env.CFFIXED_USER_HOME = temporary('home');
const files = folder => fs.readdirSync(folder, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).map(f => path.join(f.parentPath, f.name));

/** The tree in short: `name /address` for a page and `name [...]` for a folder. */
const brief = nodes => nodes.map(n => n.inside ? `${n.name} [${brief(n.inside)}]` : `${n.name} ${n.url.replace(at(''), '')}`).join(', ');
const tree = async app => { const { tree: t } = await app.send('bookmarks'); return `${brief(t.bar)} | ${brief(t.other)}`; };
const id = async (app, name) => { const find = nodes => nodes.flatMap(n => [n, ...find(n.inside ?? [])]); const { tree: t } = await app.send('bookmarks'); return find([...t.bar, ...t.other]).find(n => n.name === name).id; };
const tabs = async app => { const s = await app.state(); return s.tabs.map((t, i) => `${i === s.active ? '*' : ''}${t.url.replace(at(''), '')}${t.asleep ? ' asleep' : ''}`).join(); };
const has = (app, what, wanted) => until(wanted, async () => await what(app) === wanted).catch(async () => assert.equal(await what(app), wanted));
const go = async (app, p) => { await app.send(`do go ${at(p)}`); await app.loaded(at(p)); };
const star = async app => (await app.send('bookmarks')).star;
const editor = async app => (await app.send('bookmarks')).editor;
const closed = app => until('no popover', async () => !await editor(app));
/** Keeps the page in front and closes the popover. */
const keep = async (app, p) => { await go(app, p); await app.send('do keep-page'); await app.send('bookmarks done'); await closed(app); };
const dialog = app => until('question', async () => (await app.state()).dialog);
/** A file with bookmarks of another browser. */
const file = (folder, body, name = 'other.html') => { const f = path.join(folder, name); fs.writeFileSync(f, `<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<TITLE>Bookmarks</TITLE>\n<DL><p>${body}</DL><p>`); return f; };
const link = (p, name = p) => `<DT><A HREF="${p.startsWith('/') ? at(p) : p}">${name}</A>\n`;
const bar = body => `<DT><H3 PERSONAL_TOOLBAR_FOLDER="true">Bar</H3><DL><p>${body}</DL><p>`;
const take = async (app, f) => { await app.send(`do import-bookmarks ${f}`); const said = await dialog(app); await app.send('answer Aceptar'); await until('no question', async () => !(await app.state()).dialog); return said; };

test('The bookmarks', { concurrency: 4 }, async t => {
  // `start` opens Bruma as often as a check wants, always on the same profile.
  const check = (name, body, config) => t.test(name, async () => {
    const profile = temporary('profile'), apps = []; const start = async (...urls) => { apps.push(await launch(config ?? { profile }, ...urls)); return apps.at(-1); };
    try { await body(start, profile); } finally { await Promise.all(apps.map(app => app.kill())); }
  });
  await Promise.all([
    check('the star keeps the page in front, fills, and edits what is kept', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); assert.equal(await star(app), 'empty');
      await app.send('bookmarks star'); let e = await editor(app); assert.deepEqual([e.title, e.name, e.folder, await star(app)], ['Marcador guardado', 'Title of a', 'Barra de marcadores', 'full']);
      await app.send('bookmarks name Mine'); await app.send('bookmarks folder 1'); await app.send('bookmarks done'); await has(app, tree, ' | Mine /a'); await closed(app);
      await go(app, '/b'); assert.equal(await star(app), 'empty');
      // The next page goes where the last one went, and going back to a kept one says so.
      await app.send('do keep-page'); e = await editor(app); assert.equal(e.folder, 'Otros marcadores'); await app.send('bookmarks done'); await closed(app);
      await app.send('do back'); await app.loaded(at('/a')); await has(app, star, 'full'); await app.send('do keep-page'); e = await editor(app); assert.deepEqual([e.title, e.name], ['Editar marcador', 'Mine']); await has(app, tree, ' | Mine /a, Title of b /b');
      await app.send('bookmarks done'); await closed(app); await app.quit();
      app = await start(); await has(app, tree, ' | Mine /a, Title of b /b'); await app.loaded(at('/a')); assert.equal(await star(app), 'full');
      await app.send(`do remove-bookmarks ${await id(app, 'Mine')}`); assert.equal(await star(app), 'empty'); await app.send('do restore-bookmarks'); assert.equal(await star(app), 'full');
    }),
    check('nothing that runs a script becomes a bookmark, however it comes, and a password never gets to the disk', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await keep(app, '/a'); const own = await id(app, 'Title of a');
      for (const address of ['javascript:alert(1)', ' JavaScript:alert(1)', 'java\tscript:alert(1)', 'data:text/html,x', 'about:blank', 'blob:x', 'webkit-extension://x/y', 'view-source:https://a.test']) {
        await assert.rejects(app.send(`do redirect-bookmark ${own} ${address}`), undefined, address);
      }
      await has(app, tree, 'Title of a /a | ');
      const said = await take(app, file(profile, link('javascript:alert(1)', 'js') + link('&#106;avascript:alert(1)', 'js2') + link('data:text/html,x', 'data') + link('/good') + link(`https://me:${SECRET}@site.test/x`, 'site')));
      assert.match(said.title, /2 marcadores/); assert.match(said.detail, /3 quedaron fuera/);
      await has(app, tree, 'Title of a /a | Importados [/good /good, site https://site.test/x]');
      await app.send(`do redirect-bookmark ${own} https://you:${SECRET}@site.test/y`); await has(app, tree, 'Title of a https://site.test/y | Importados [/good /good, site https://site.test/x]');
      const saved = path.join(profile, 'out.html'); await app.send(`do export-bookmarks ${saved}`); await app.quit(); fs.rmSync(path.join(profile, 'other.html'));
      for (const f of files(profile)) assert.ok(!/bookmarks|out/.test(path.basename(f)) || !fs.readFileSync(f).includes(SECRET), f);
      // Nor when somebody writes it in the file by hand.
      const kept = path.join(profile, 'bookmarks.json'), json = JSON.parse(fs.readFileSync(kept)); json.bar[0].url = 'javascript:alert(1)'; fs.writeFileSync(kept, JSON.stringify(json));
      await has(await start(), tree, ' | Importados [/good /good, site https://site.test/x]');
    }),
    check('what opens from a private tab is private', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await take(app, file(profile, bar(link('/b') + link('/c')) + link('/d')));
      const kinds = async a => (await a.state()).tabs.map(t => `${t.url.replace(at(''), '')}${t.private ? ' private' : ''}`).sort().join();
      await app.send(`do open-bookmark ${await id(app, '/d')} behind`); await has(app, kinds, '/a,/d');
      await app.send('do new-private-tab'); await app.send(`do open-bookmarks-of ${BAR}`);
      await has(app, kinds, ' private,/a,/b private,/c private,/d');
      await app.send(`do open-bookmark ${await id(app, '/d')} behind`); await has(app, kinds, ' private,/a,/b private,/c private,/d,/d private');
    }),
    check('a page without an address to keep has no star, and a run without a profile leaves nothing', async start => {
      const app = await start(); await until('empty tab', async () => await star(app) === 'none'); await assert.rejects(app.send('do keep-page'));
      await keep(app, '/a'); await has(app, tree, 'Title of a /a | '); await app.quit(); assert.deepEqual(files(home).filter(f => /bookmarks/.test(f)), []);
      await has(await start(), tree, ' | ');
    }, {}),
    check('a file that cannot be read is kept aside, and the next one is a new one', async (start, profile) => {
      const kept = path.join(profile, 'bookmarks.json'); fs.writeFileSync(kept, '{"bar": [{"id": 3, "na'); let app = await start(at('/a')); assert.match((await dialog(app)).title, /No se pudieron leer los marcadores/); await app.send('answer Aceptar'); await app.loaded(at('/a')); await has(app, tree, ' | ');
      await keep(app, '/a'); await app.quit(); assert.equal(JSON.parse(fs.readFileSync(kept)).bar.length, 1);
      assert.ok(files(profile).some(f => f !== kept && fs.readFileSync(f, 'utf8') === '{"bar": [{"id": 3, "na'));
      app = await start(at('/a')); await app.loaded(at('/a')); assert.equal((await app.state()).dialog, null, 'it says it once');
    }),
    check('one bad entry does not take the others with it', async (start, profile) => {
      const kept = path.join(profile, 'bookmarks.json'), url = at('/a');
      fs.writeFileSync(kept, JSON.stringify({ bar: [{ id: 3, name: 'one', url }, { id: 3, name: 'same number', url: at('/b') }, { name: 'no number', url: at('/c') }, { id: 5, url: at('/d') }, 7, { id: 6, name: 'nothing' }], other: [{ id: 9, name: 'folder', inside: [{ id: 10, name: 'deep', url }] }] }));
      const app = await start(at('/a')); await app.loaded(at('/a')); await has(app, tree, `one /a, same number /b, no number /c,  /d | folder [deep /a]`);
      const { tree: t } = await app.send('bookmarks'), ids = [...t.bar, ...t.other].map(n => n.id); assert.equal(new Set(ids).size, ids.length); await keep(app, '/e'); await has(app, tree, `one /a, same number /b, no number /c,  /d, Title of e /e | folder [deep /a]`);
    }),
    check('editing one bookmark after another keeps the name of the first, and the same folder keeps its place', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await take(app, file(profile, bar([1, 2, 3].map(n => link(`/${n}`, `n${n}`)).join('')))); await app.send('do toggle-bookmark-bar'); await until('bar', async () => (await app.send('bookmarks')).bar?.names.length === 3);
      await app.send('bookmarks right 0 Editar…'); await app.send('bookmarks name first'); await app.send('bookmarks right 1 Editar…');
      let e = await editor(app); assert.deepEqual([e.name, e.on_screen], ['n2', true]); await has(app, tree, 'first /1, n2 /2, n3 /3 | ');
      await app.send(`bookmarks folder ${e.folders.indexOf(e.folder)}`); await has(app, tree, 'first /1, n2 /2, n3 /3 | ');
      await app.send(`bookmarks folder ${e.folders.indexOf('Otros marcadores')}`); await has(app, tree, 'first /1, n3 /3 | n2 /2'); await sleep(500); e = await editor(app); assert.deepEqual([e.name, e.on_screen], ['n2', true]);
      await app.send('bookmarks done'); await closed(app);
    }),
    check('the bar opens here, behind and in a menu, keeps what does not fit, and stays for the next run', async (start, profile) => {
      const names = Array.from({ length: 40 }, (_, i) => `Bookmark number ${i}`);
      let app = await start(at('/a')); await app.loaded(at('/a')); await take(app, file(profile, bar(`<DT><H3>Folder</H3><DL>${link('/in1')}${link('/in2')}${link('/in3')}</DL>${names.map((n, i) => link(`/n${i}`, n)).join('')}`)));
      assert.equal((await app.send('bookmarks')).bar, null); await app.send('do toggle-bookmark-bar'); const shown = (await until('bar', async () => { const { bar: b } = await app.send('bookmarks'); return b?.more && b.names.length > 2 && b; }));
      assert.deepEqual(shown.names, ['Folder', ...names].slice(0, shown.names.length)); assert.equal(shown.names.length + shown.more, 41);
      await app.send('bookmarks press 1'); await app.loaded(at('/n0')); await has(app, tabs, '*/n0');
      await app.send('bookmarks press 2 command'); await has(app, tabs, '*/n0,/n1'); await app.send('bookmarks press 1 middle'); await has(app, tabs, '*/n0,/n0,/n1');
      // A menu used from here has no click of its own, so AppKit would still say that the last one had Command.
      await app.send('bookmarks press 3'); await app.loaded(at('/n2'));
      const rest = shown.names.length, { menu } = await app.send(`bookmarks menu ${rest}`); assert.deepEqual(menu, names.slice(rest - 1)); await app.send(`bookmarks menu ${rest} ${names[39]}`); await app.loaded(at('/n39'));
      assert.deepEqual((await app.send('bookmarks menu 0')).menu.slice(0, 3), ['/in1', '/in2', '/in3']); await app.send('bookmarks menu 0 /in2'); await app.loaded(at('/in2'));
      // Nobody looks at the others yet, so they have not asked for anything.
      await app.send('bookmarks right 0 Abrir todas en pestañas'); await app.loaded(at('/in1')); await has(app, tabs, '/in2,*/in1,/in2 asleep,/in3 asleep,/n0,/n1'); assert.ok(!asked.includes('/in3'));
      await app.send('bookmarks right 1 Quitar'); assert.equal((await app.send('bookmarks')).bar.names[1], names[1]); await app.send('bookmarks right 1 Editar…'); assert.equal((await editor(app)).name, names[1]); await app.send('bookmarks done'); await closed(app);
      await app.quit(); app = await start(); await until('bar again', async () => (await app.send('bookmarks')).bar?.names[0] === 'Folder'); await app.send('do toggle-bookmark-bar'); assert.equal((await app.send('bookmarks')).bar, null);
    }),
    check('the menu bar has the tree while it is open', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a')); assert.deepEqual((await app.send('bookmarks list 0')).menu, ['Vacía']); await take(app, file(profile, bar(link('/b')) + link('/c') + `<DT><H3>F</H3><DL>${link('/d')}</DL>`));
      assert.deepEqual((await app.send('bookmarks list 0')).menu, ['/b', 'Abrir todas en pestañas']); assert.deepEqual((await app.send('bookmarks list 1')).menu.slice(0, 2), ['/c', 'F']);
      await app.send('bookmarks list 1 /c'); await app.loaded(at('/c'));
    }),
    check('the window searches, opens, renames, moves and deletes, and undo brings back all of it', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await take(app, file(profile, bar(link('/b', 'Blue') + link('/c', 'Café con leche') + `<DT><H3>Folder</H3><DL>${link('/d', 'Deep')}${link('/e', 'Echo')}</DL>`)));
      const rows = async () => (await app.send('bookmarks')).window.map(r => `${'-'.repeat(r.level)}${r.name}${r.selected ? '*' : ''}`).join();
      await app.send('do show-bookmarks'); await has(app, rows, 'Barra de marcadores,-Blue,-Café con leche,-Folder,Otros marcadores');
      await app.send('bookmarks search cafe'); await has(app, rows, 'Café con leche'); await app.send('key down'); await has(app, rows, 'Café con leche*'); await app.send('key return command'); await has(app, tabs, '*/a,/c');
      await app.send('bookmarks search nothing like this'); await has(app, rows, ''); await app.send('bookmarks search'); await has(app, rows, 'Barra de marcadores,-Blue,-Café con leche,-Folder,Otros marcadores');
      await app.send('bookmarks row 3 Cambiar el nombre'); await app.send('bookmarks write Other name'); await has(app, tree, 'Blue /b, Café con leche /c, Other name [Deep /d, Echo /e] | ');
      await app.send('bookmarks row 1 Cambiar la dirección'); await app.send('bookmarks write javascript:alert(1)'); await has(app, tree, 'Blue /b, Café con leche /c, Other name [Deep /d, Echo /e] | ');
      // A folder goes with what it has, and comes back with it to the same place.
      await app.send('bookmarks row 3 Quitar'); await has(app, tree, 'Blue /b, Café con leche /c | '); await app.send('bookmarks undo'); await has(app, tree, 'Blue /b, Café con leche /c, Other name [Deep /d, Echo /e] | ');
      await app.send('bookmarks row 1'); await app.send('key delete'); await has(app, tree, 'Café con leche /c, Other name [Deep /d, Echo /e] | '); await app.send('key delete'); await has(app, tree, 'Other name [Deep /d, Echo /e] | ');
      await app.send('bookmarks undo'); await app.send('bookmarks undo'); await has(app, tree, 'Blue /b, Café con leche /c, Other name [Deep /d, Echo /e] | ');
      const [blue, folder, deep] = [await id(app, 'Blue'), await id(app, 'Other name'), await id(app, 'Deep')];
      await app.send(`do move-bookmarks ${blue} ${folder} 1`); await has(app, tree, 'Café con leche /c, Other name [Deep /d, Blue /b, Echo /e] | '); await assert.rejects(app.send(`do move-bookmarks ${folder} ${folder} 0`)); await assert.rejects(app.send(`do move-bookmarks ${folder} ${deep} 0`));
      await app.send('bookmarks row 0 Nueva carpeta'); await app.send('bookmarks write New one'); await has(app, tree, 'Café con leche /c, Other name [Deep /d, Blue /b, Echo /e], New one [] | ');
      await app.send('bookmarks close'); await until('window gone', async () => (await app.send('bookmarks')).window === null); await app.quit(); await has(await start(), tree, 'Café con leche /c, Other name [Deep /d, Blue /b, Echo /e], New one [] | ');
    }),
    check('what goes out comes in again, and a file that is not one changes nothing', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a')); const body = bar(link('/b?x=1&amp;y=2', '&lt;b&gt; &amp;amp; ñ') + `<DT><H3>F</H3><DL><DT><H3>G</H3><DL>${link('/c')}</DL></DL>`) + link('/d');
      const said = await take(app, file(profile, body)); assert.match(said.title, /3 marcadores/); const wanted = '<b> &amp; ñ /b?x=1&y=2, F [G [/c /c]] | /d /d'; await has(app, tree, wanted);
      const out = path.join(profile, 'out.html'); await app.send(`do export-bookmarks ${out}`); const other = await launch({}); try { await take(other, out); await has(other, tree, wanted); } finally { await other.kill(); }
      const wrong = path.join(profile, 'wrong.html'); fs.writeFileSync(wrong, '<html><a href="https://a.test">no</a>'); assert.match((await take(app, wrong)).title, /no tiene marcadores/); assert.match((await take(app, path.join(profile, 'none.html'))).title, /No se pudo leer/); await has(app, tree, wanted);
    }),
    check('the address offers bookmarks before the history, each address once', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await go(app, '/b'); await go(app, '/c'); await keep(app, '/a'); await go(app, '/d');
      const offered = async text => (await app.send(`type ${text}`)).suggestions.map(p => `${p.url.replace(at(''), '')}${p.kept ? '*' : ''}`);
      const all = await offered('title'); assert.equal(all[0], '/a*'); assert.deepEqual([...all].sort(), ['/a*', '/b', '/c', '/d']);
      await app.send('key escape'); await app.send('key escape'); await app.send('do clear-history all'); await until('no history', async () => (await app.send('history')).length === 0); assert.deepEqual(await offered('title'), ['/a*']);
      await app.send('key down'); await app.send('key return'); await app.loaded(at('/a'));
    }),
  ]);
});
