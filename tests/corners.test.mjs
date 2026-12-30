// Corners of the pages of Bruma, the reading view and the tabs that once failed. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { spawnSync } from 'node:child_process';
import { EXE, launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
const prose = n => Array.from({ length: n }, (_, i) => `<p>Párrafo ${i} del artículo, con ${'palabra y más palabra, '.repeat(12)}y su final.</p>`).join('');
const article = body => `<!DOCTYPE html><html lang=es><meta charset=utf-8><title>Un artículo</title><article>${body}</article>`;
const html = {
  '/a': '<title>A</title>a',
  '/b': '<title>B</title>b',
  '/hidden': article(`<style>.off { visibility: hidden } .on { visibility: visible }</style><h1>Escondido</h1>${prose(8)}<p class=off>Esto no se ve <span class=on>y esto sí</span></p><p class=off>Nada de esto</p>`),
  '/day': article(`<h1>Un día</h1><time datetime=2026-12-24>ayer</time>${prose(8)}<iframe src="https://www.youtube.com/embed/1"></iframe>`),
  '/twice': `<!DOCTYPE html><meta charset=utf-8><title>Corto</title><article><div>uno<br><br><p>${'a'.repeat(650)}</p></div></article>`,
  '/breaks': `<!DOCTYPE html><meta charset=utf-8><title>Saltos</title><article><p>Por Ana</p>${'palabra '.repeat(150)}<br><br>${'palabra '.repeat(150)}</article>`,
  '/spaces': `<title>spaces</title><textarea id=f>text</textarea><script>const type = text => { f.focus(); f.setSelectionRange(0, 0); document.execCommand('insertText', false, text); }</script>`,
  '/middle': `<title>Middle</title><a id=mid href="/a?${'x'.repeat(500)}" style="position:fixed;bottom:0;left:calc(50% - 10px);width:20px;height:20px">m</a>`,
  '/renames': `<title>Renames</title><script>setTimeout(() => document.title = 'Renamed', 1500)</script>`,
  '/returns': `<title>Returns</title><script>setTimeout(() => location.href = '/a', 2500)</script>`,
  '/later': `<title>Later</title><script>setTimeout(() => location.href = '/slow.zip', 500)</script>`,
  '/files': '<title>Files</title><a id=file target=_blank href=/a.zip>file</a>',
  '/queue': `<title>Queue</title><script>alert('1'); setTimeout(() => alert('2'), 300); location.href = 'bruma-nobody://x'</script>`,
};
let server, web, half = false;
/** A file that never ends, a little at a time. */
const drip = s => { s.writeHead(200, { 'content-type': 'application/zip', 'content-length': 1e9 }); const more = setInterval(() => s.write(Buffer.alloc(1e5)), 100); s.on('close', () => clearInterval(more)); };
before(async () => { const answer = (q, s) => { const body = html[q.url.split('?')[0]]; q.url === '/slow.zip' ? drip(s) : q.url === '/once' && !half ? (half = true, s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': 'attachment; filename="big.bin"', 'accept-ranges': 'bytes', etag: '"one"', 'content-length': 2e6 }).write(Buffer.alloc(1e6))) : q.url.includes('geocoding') ? setTimeout(() => s.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ results: [{ id: 1, name: 'Valparaíso', latitude: -33, longitude: -71, country: 'Chile' }] })), 500) : /^\/a\.zip$/i.test(q.url) ? s.writeHead(200, { 'content-type': 'application/zip' }).end('a zip') : body ? s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body) : s.writeHead(404).end(); }; server = await listen(answer); web = await proxy(answer); });
after(() => { server.close(); web.close(); });
const at = p => `http://localhost:${server.port}${p}`;
const site = (host, p = '/a') => `http://${host}.localhost:${server.port}${p}`;
const inner = app => app.send('inner');
const go = async (app, url) => { await app.send(`do go ${url}`); await app.loaded(url); };
const same = (what, look, wanted) => { let seen; return until(what, async () => { try { assert.deepEqual(seen = await look(), wanted); return true; } catch { return false; } }, 10_000).catch(() => assert.deepEqual(seen, wanted)); };

test('Corners', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => {
    const profile = temporary('profile'), app = await launch({ profile, ...(typeof config === 'function' ? config() : config) }, at(first)); try { await app.loaded(at(first)); await body(app, profile); } finally { await app.kill(); }
  });
  const read = async app => { await until('article', async () => (await app.state()).article); await app.send('do toggle-reader'); return until('the text', async () => { const { js } = await app.send('reader document.querySelector("main")?.innerText && document.body.innerText').catch(() => ({})); return js?.includes('Párrafo') && js; }); };
  const box = async app => (await inner(app)).controls.find(it => it.field).field;
  const tiles = async app => (await inner(app)).state.tiles.map(tile => tile.name);
  await Promise.all([
    check('the reading view leaves out what a style sheet hides, and not what is visible inside of it', '/hidden', async app => {
      const text = await read(app); assert.deepEqual([text.includes('Esto no se ve'), text.includes('Nada de esto'), text.includes('y esto sí')], [false, false, true]);
    }),
    check('the reading view says a date without an hour as it is, in the language of Bruma', '/day', async app => {
      const text = await read(app); assert.ok(text.includes('December 24, 2026'), text.slice(0, 200)); assert.ok(text.includes('Content from youtube.com')); assert.ok(!text.includes('Contenido de'));
    }, () => ({ language: 'en', proxy: web.port })),
    check('a paragraph inside of a block with line breaks counts once', '/twice', async app => { await sleep(900); assert.equal((await app.state()).article, false); }),
    check('an article with line breaks and a short paragraph before them can be read', '/breaks', async app => { await until('article', async () => (await app.state()).article); }),
    check('spaces before a text that was there count as something written', '/spaces', async app => {
      await app.js('type("    "); 0'); assert.equal(await app.js('f.value'), '    text'); await app.send(`do new-tab ${at('/a')}`); await app.loaded(at('/a')); await sleep(2000);
      assert.deepEqual((await app.state()).tabs.map(tab => tab.asleep), [false, false]);
    }, { memory: { idle_ms: 400 } }),
    check('only the pages of Bruma with something to look in offer to look in them, and asking does not move the cursor', '/a', async app => {
      const can = async page => { await app.send(`do go bruma://${page}`); return (await app.state()).can.find; };
      assert.deepEqual([await can('extensions'), await can('welcome'), await can('history'), await can('downloads'), await can('newtab')], [false, false, true, true, true]);
      await app.send('do edit-address'); const { selected } = await app.send('typing'); await app.state(); assert.equal((await app.send('typing')).selected, selected);
    }),
    check('a new tab that is open says the engine that was just chosen', '/a', async app => {
      await app.send('do new-tab'); assert.match(await box(app), /Google/); await app.send('do search-with duckduckgo'); assert.match(await box(app), /DuckDuckGo/);
      await app.send('do new-private-tab'); await app.send('do search-with google'); assert.match(await box(app), /Google/);
    }),
    check('a private tab for a page of Bruma is an empty private tab', '/a', async app => {
      await app.send('do new-private-tab bruma://history'); assert.ok((await inner(app)).texts.includes('Pestaña privada')); assert.equal((await app.state()).tabs[1].private, true);
    }),
    check('a file in a tab of its own gives back the pinned tab that asked for it', '/files', async app => {
      const pin = async title => { const s = await app.state(), item = s.strip.items.find(item => s.tabs[item.tab]?.title === title); await app.send(`menu ${item.x + item.width / 2} ${item.y + item.height / 2} Fijar pestaña`); };
      await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b')); await pin('Files'); await pin('B'); await app.send('do select-tab 0'); assert.equal((await app.state()).tabs[0].title, 'Files');
      await app.click('#file'); await until('file', async () => (await app.state()).downloads[0]?.state === 'done'); await same('only two', async () => { const s = await app.state(); return [s.tabs.length, s.tabs[s.active].title]; }, [2, 'Files']);
    }),
    check('no site is there to choose while none has data', '/a', async app => {
      const sites = async () => (await app.state()).settings?.dataSites; await app.js('localStorage.a = 1; 0'); await app.send('do show-settings');
      await until('a site', async () => { if ((await sites())?.length) return true; await app.send('do show-settings'); }); await app.send('do clear-data'); await same('no sites', sites, []);
    }),
    check('a download that is not there any more offers nothing', '/files', async (app, profile) => {
      const file = path.join(profile, 'Downloads', 'a.zip'), offers = async () => (await inner(app)).controls.some(it => it.button?.startsWith('Mostrar en el Finder'));
      await app.send(`do go ${at('/a.zip')}`); await until('file', async () => (await app.state()).downloads[0]?.state === 'done'); fs.rmSync(file); fs.symlinkSync('/nowhere/at/all', file);
      await app.send('do show-downloads'); assert.equal(await offers(), false);
    }),
    check('a file that went away does not become another one that comes with its name in other capitals', '/files', async (app, profile) => {
      const get = async (name, count) => { await app.send(`do go ${at(name)}`); await until(name, async () => { const { downloads } = await app.state(); return downloads.length === count && downloads.every(one => one.state === 'done'); }); };
      await get('/A.zip', 1); fs.rmSync(path.join(profile, 'Downloads', 'A.zip')); await get('/a.zip', 2); await app.send('do show-downloads');
      await same('one of them', async () => (await inner(app)).controls.filter(it => it.button?.startsWith('Mostrar en el Finder')).length, 1);
    }),
    check('the open list of downloads does not offer a file that went away', '/files', async (app, profile) => {
      const offers = async () => (await inner(app)).controls.filter(it => it.button?.startsWith('Mostrar en el Finder')).length, are = (...states) => until(states.join(), async () => (await app.state()).downloads.map(one => one.state).join() === states.join());
      await app.send(`do go ${at('/a.zip')}`); await are('done'); await app.send('do show-downloads'); const list = (await app.state()).active;
      await app.send(`do new-tab ${at('/later')}`); await app.loaded(at('/later')); await app.send(`do select-tab ${list}`); await are('running', 'done'); await sleep(500); assert.equal(await offers(), 1);
      fs.rmSync(path.join(profile, 'Downloads', 'a.zip')); await same('nothing to show', offers, 0);
    }),
    check('changing a tile to another address of its site brings the next site', '/a', async app => {
      for (let i = 0; i < 11; i++) await go(app, site(`s${i}`)); await sleep(300); await app.send('do new-tab'); await same('ten', async () => (await tiles(app)).length, 10);
      const [first, second] = await tiles(app); await app.send(`inner choose ${first} | Editar…`); await app.send(`fill http://${second}/b Otro`); await app.send('answer Guardar'); await same('still ten', async () => (await tiles(app)).length, 10);
    }),
    check('the sites that were taken away come back from the button that adds one', '/a', async app => {
      await go(app, site('one')); await sleep(300); await app.send('do new-tab'); await same('two', async () => (await tiles(app)).length, 2);
      for (const name of await tiles(app)) await app.send(`inner choose ${name} | Quitar`); await same('none', () => tiles(app), []);
      await app.send('inner choose Agregar un sitio | Volver a mostrar los que quitaste'); await same('two again', async () => (await tiles(app)).length, 2);
    }),
    check('the address bar gives the whole address of one that it shows cut', '/a', async app => {
      const long = at(`/a?${'x'.repeat(2500)}`); await go(app, long); await app.send('do edit-address'); await app.send('key escape'); await app.send('do edit-address'); assert.equal((await app.send('typing')).selected, long);
    }),
    check('a folder that a search finds opens in the tree', '/a', async (app, profile) => {
      const file = path.join(profile, 'other.html'); fs.writeFileSync(file, `<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<TITLE>B</TITLE>\n<DL><p><DT><H3 PERSONAL_TOOLBAR_FOLDER="true">Bar</H3><DL><p><DT><H3>Outer</H3><DL><p><DT><H3>Inside</H3><DL><p><DT><A HREF="${at('/b')}">Page</A></DL><p></DL><p></DL><p></DL><p>`);
      await app.send(`do import-bookmarks ${file}`); await until('question', async () => (await app.state()).dialog); await app.send('answer Aceptar'); await app.send('do show-bookmarks');
      const rows = async () => (await app.send('bookmarks')).window.map(row => `${'-'.repeat(row.level)}${row.name}${row.selected ? '*' : ''}`).join();
      const open = async () => { await app.send('bookmarks search inside'); await same('found', rows, 'Inside'); await app.send('key down'); await app.send('key return'); await same('the tree', async () => (await rows()).includes('Outer,--Inside*,---Page'), true); };
      await open(); await app.send('bookmarks row 0'); await app.send('key return'); await same('closed', async () => (await rows()).includes('Outer'), false); await open();
    }),
    check('of several links from another app the first one is in front', '/a', async app => {
      await app.send('do new-tab'); await app.send('do select-tab 0'); await app.send('do close-tab'); await until('empty', async () => !(await app.state()).tabs[0].url); await app.send(`open ${at('/b')} ${at('/a')} ${at('/day')}`);
      await same('the three', async () => { const s = await app.state(); return [s.active, ...s.tabs.map(tab => tab.title)]; }, [0, 'B', 'A', 'Un artículo']);
    }),
    check('the welcome has an icon when it is pinned', '/a', async app => {
      await app.send('do go bruma://welcome'); const item = () => until('its tab', async () => (await app.state()).strip.items.find(one => one.icon === 'bruma://welcome')), middle = one => one.y + one.height / 2; let one = await item();
      await app.send(`menu ${one.x + one.width / 2} ${middle(one)} Fijar pestaña`);
      await sleep(600); one = await item(); assert.ok(one.width < 60); const seen = new Set;
      for (let x = -8; x <= 8; x += 1) seen.add((await app.send(`paint ${one.x + one.width / 2 + x} ${middle(one)}`)).paint.join()); assert.ok(seen.size > 2, [...seen].join(' | '));
    }),
    check('after saying no more, not even a question that already waited comes', '/a', async app => {
      const dialog = async what => { const { dialog } = await until(what, async () => { const s = await app.state(); return s.dialog && s; }); return dialog; };
      await app.send(`do go ${at('/queue')}`); assert.equal((await dialog('the first')).detail, '1'); await app.send('answer Aceptar');
      await until('one that can stop', async () => (await app.state()).dialog?.buttons.includes('No mostrar más')); await sleep(600); await app.send('answer No mostrar más'); await sleep(1500); assert.equal((await app.state()).dialog, null);
    }),
    check('a point out of the strip has no color', '/a', async app => {
      for (const point of ['-5 10', '10 -5', '100000 10', '10 100000']) assert.equal((await app.send(`paint ${point}`)).paint, null, point);
    }),
    check('looking twice in a new tab keeps the border of its field', '/a', async app => {
      const lit = async () => (await inner(app)).state.focused; await app.send('do new-tab'); await app.send('do find'); await same('the border', lit, true);
      await app.send('do find'); assert.equal(await lit(), true); await app.send('do edit-address'); await same('no border', lit, false);
    }),
    check('a press on the history goes on while a tab behind changes its title', '/a', async app => {
      const row = async url => (await inner(app)).state.rows.find(row => row.url === url), point = async url => (await row(url)).at.map(Math.round).join(' ');
      await go(app, at('/b')); await app.send(`do new-tab ${at('/renames')}`); await app.loaded(at('/renames')); await app.send('do show-history'); const place = await point(at('/b'));
      await app.send(`inner down ${place}`); await until('the new title', async () => (await row(at('/renames'))).title === 'Renamed'); await app.send(`inner up ${place}`); await app.loaded(at('/b'));
    }),
    check('a press on the history opens nothing when another page took the place of its row', '/a', async app => {
      const urls = async () => (await inner(app)).state.rows.map(row => row.url?.replace(at(''), '') ?? '-').join(); await go(app, at('/b')); await app.send(`do new-tab ${at('/returns')}`); await app.loaded(at('/returns')); await app.send('do show-history');
      await same('the order', urls, '-,/returns,/b,/a'); const place = (await inner(app)).state.rows[2].at.map(Math.round).join(' '); await app.send(`inner down ${place}`); await same('another order', urls, '-,/a,/returns,/b');
      await app.send(`inner up ${place}`); await sleep(500); assert.equal((await inner(app)).page, 'bruma://history');
    }),
    // Letting it go would open the file in another app.
    check('a press on a download goes on while another one ends', '/files', async app => {
      const rows = async () => (await inner(app)).state.rows, are = (...states) => same(states.join(), async () => (await app.state()).downloads.map(one => one.state), states);
      await app.send(`do go ${at('/a.zip')}`); await are('done'); await app.send(`do go ${at('/slow.zip')}`); await are('running', 'done'); await app.send('do show-downloads'); const { id } = (await app.state()).downloads[0];
      const place = (await rows()).find(row => row.name === 'a.zip').at.map(Math.round).join(' '); await app.send(`inner down ${place}`); await app.send(`do cancel-download ${id}`); await are('cancelled', 'done'); const { rows: now, held } = (await inner(app)).state; assert.match(now[1].line, /Cancelad/i); assert.equal(now[held]?.name, 'a.zip');
    }),
    check('a file that was cut before its first bookmark says so', '/a', async (app, profile) => {
      const file = path.join(profile, 'long.html'); fs.writeFileSync(file, `<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF="https://a.test/">${'x'.repeat(17 << 20)}</A></DL>`);
      await app.send(`do import-bookmarks ${file}`); const { title, detail } = await until('answer', async () => (await app.state()).dialog); assert.match(title, /no tiene marcadores/); assert.match(detail, /más de los que caben/);
    }),
    check('what the automation does not understand is an error, and changes nothing', '/a', async app => {
      await app.send('do keep-page'); await assert.rejects(app.send('bookmarks import nothing')); await assert.rejects(app.send('bookmarks press 0 comand')); assert.equal((await app.state()).tabs.length, 1);
      await assert.rejects(app.send('fill a')); await app.js(`setTimeout(() => { window.said = prompt('?') }); 0`); await until('question', async () => (await app.state()).dialog);
      await assert.rejects(app.send('fill a b')); await app.send('fill hola'); await app.send('answer Aceptar'); await same('the answer', () => app.js('window.said'), 'hola');
    }),
    check('without anybody to ask, looking for a city ends', '/a', async app => {
      await app.send('do new-tab'); await app.send('inner press Agregar el clima'); await app.send('inner write valpo'); await app.send('inner accept'); await until('no answer', async () => (await inner(app)).texts.includes('No se pudo buscar. Revisa tu conexión.'));
    }),
    check('the cities that come after asking for the place of this Mac do not count', '/a', async app => {
      await app.send('do new-tab'); await app.send('inner press Agregar el clima'); await app.send('inner write valpo'); await app.send('inner accept'); await app.send('inner press Usar mi ubicación'); await sleep(1500);
      const { texts, controls } = await inner(app); assert.ok(texts.some(text => text.startsWith('macOS no deja')), texts.join(' | ')); assert.ok(!controls.some(it => it.button?.startsWith('Valparaíso')));
    }, () => ({ answers: server.port })),
    check('the welcome says what was just chosen in another place', '/a', async app => {
      const on = async () => (await inner(app)).controls.find(it => it.button === 'Completar lo que escribes')?.on, says = async text => (await inner(app)).texts.some(one => one.includes(text));
      await app.send('do go bruma://welcome'); await app.send('inner press Siguiente'); await same('on', on, true); await app.send('do toggle-suggestions'); assert.equal(await on(), false); assert.ok(await says('Nadie recibe lo que escribes'));
      await app.send('do toggle-suggestions'); await app.send('do search-with duckduckgo'); assert.ok(await says('DuckDuckGo'));
    }),
    check('the address of a link in the middle of a narrow page stays on its side', '/middle', async app => { await app.send('size 600 500'); assert.equal((await app.hover('#mid')).right, false); }),
    check('a download that fails leaves alone a file that took the name of its half', '/a', async (app, profile) => {
      const one = async () => (await app.state()).downloads[0], half = path.join(profile, 'Downloads', 'big.bin.download'); await app.send(`do go ${at('/once')}`); await until('half', async () => (await one())?.received >= 1e6);
      const { id } = await one(); await app.send(`do cancel-download ${id}`); await until('cancelled', async () => (await one()).state === 'cancelled'); fs.rmSync(half, { force: true }); fs.writeFileSync(half, 'mine');
      await app.send(`do resume-download ${id}`); await until('failed', async () => (await one()).state === 'failed'); assert.equal(fs.readFileSync(half, 'utf8'), 'mine');
    }),
  ]);
});

test('a configuration that is not one says which options there are', () => {
  const { status, stderr } = spawnSync(EXE, ['--automation', '[]'], { encoding: 'utf8', timeout: 20_000 }); assert.notEqual(status, 0);
  const source = fs.readFileSync(new URL('../crates/bruma/src/automation/mod.rs', import.meta.url), 'utf8'), names = [...source.matchAll(/(?:config\.get|is_on)\("(\w+)"\)/g)].map(found => found[1]);
  assert.ok(names.length > 10); assert.deepEqual(names.filter(name => !stderr.includes(name)), [], stderr);
});
