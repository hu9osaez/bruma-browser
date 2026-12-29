// Private tabs: what they share, what they never tell the normal ones, and that nothing of them reaches the disk. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

// One word for each way to leave a trace, so that a failure says which one it was.
const WORDS = Object.fromEntries(['address', 'title', 'cookie', 'local', 'session', 'database', 'worker', 'cache', 'form', 'typed', 'body', 'file'].map(way => [way, `hush${way}zebra`]));
const { address, title, cookie, local, session, database, worker, cache, form, typed, body, file } = WORDS;
/** Uses everything that a page can keep something in, and says when it is done. */
const keeper = `<!doctype html><title>${title}</title><p id=text>${body}</p><form method=post action=/sent/${address}><input name=card value=${form}><input id=typed name=typed></form><script>(async () => {
  document.cookie = 'mine=${cookie}; max-age=86400; path=/'; localStorage.mine = '${local}'; sessionStorage.mine = '${session}';
  await new Promise((ok, no) => { const open = indexedDB.open('${database}'); open.onupgradeneeded = () => open.result.createObjectStore('all'); open.onerror = no;
    open.onsuccess = () => { const change = open.result.transaction('all', 'readwrite'); change.objectStore('all').put('${database}', 1); change.oncomplete = ok; }; });
  await (await caches.open('${cache}')).put('/kept/${cache}', new Response('${cache}')); await fetch('/cached/${cache}');
  await navigator.serviceWorker.register('/${worker}.js'); await navigator.serviceWorker.ready; document.body.dataset.done = 'yes';
})().catch(e => document.body.dataset.done = String(e))</script>`;
const links = `<!doctype html><title>links</title><a id=link href=/a?from=link>a</a> <a id=blank target=_blank href=/a?from=blank>b</a> <button id=popup onclick="window.open('/a?from=popup')">c</button>`;
let server, held = [];
before(async () => { server = await listen((q, s) => {
  const url = new URL(q.url, 'http://x'), html = (text, headers) => s.writeHead(200, { 'content-type': 'text/html', ...headers }).end(text);
  if (url.pathname === `/keeper/${address}`) return html(keeper);
  if (url.pathname === `/${worker}.js`) return s.writeHead(200, { 'content-type': 'text/javascript' }).end(`addEventListener('fetch', () => {}); // ${worker}`);
  if (url.pathname.startsWith('/cached/')) return s.writeHead(200, { 'cache-control': 'max-age=86400', 'content-type': 'text/plain' }).end(cache.repeat(500));
  if (url.pathname.startsWith('/sent/')) return html(`<title>${title} sent</title>${body}`);
  if (url.pathname === '/enter') return html('<title>in</title>in', { 'set-cookie': `who=${url.searchParams.get('who')}; Max-Age=86400; Path=/; HttpOnly` });
  if (url.pathname === '/who') return html(`<title>who</title>${q.headers.cookie ?? 'nobody'}`);
  if (url.pathname === '/links') return html(links);
  if (url.pathname.startsWith('/file/')) return s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': `attachment; filename="given.zip"` }).end('the file');
  if (url.pathname.startsWith('/slow/')) { s.writeHead(200, { 'content-type': 'application/zip', 'content-length': 2_000_000, 'content-disposition': `attachment; filename="slow.zip"` }).write(Buffer.alloc(1_000_000)); return held.push(() => s.end(Buffer.alloc(1_000_000))); }
  html(`<title>${url.pathname}</title>plain`);
}); });
after(() => server.close());
/** The normal tabs visit `localhost` and the private ones the same server by its number, which is another site. */
const at = p => `http://localhost:${server.port}${p}`, hidden = p => `http://127.0.0.1:${server.port}${p}`;

// Nothing here may touch the home folder of the person, not even by mistake.
const files = folder => fs.readdirSync(folder, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).map(f => path.join(f.parentPath, f.name));
/** The files that hold `text` in their name, their attributes or inside: as it is, in UTF-16 or in something in base64. */
const holding = (folder, text) => files(folder).filter(f => {
  // Some files only last a moment.
  let raw, attributes; try { raw = fs.readFileSync(f); attributes = execFileSync('xattr', ['-l', f], { stdio: ['ignore', 'pipe', 'ignore'] }); } catch (e) { if (!fs.existsSync(f)) return false; throw e; }
  const inside = (raw.toString('latin1').match(/[A-Za-z0-9+/]{16,}=*/g) ?? []).map(s => Buffer.from(s, 'base64'));
  return f.includes(text) || [raw, attributes, ...inside].some(b => b.includes(text) || b.includes(Buffer.from(text, 'utf16le')));
});
const home = process.env.CFFIXED_USER_HOME = temporary('home');
const traces = (...folders) => Object.values(WORDS).concat('127.0.0.1').flatMap(word => folders.flatMap(folder => holding(folder, word).map(f => `${word} in ${path.relative(folder, f)}`)));

const front = async app => { const s = await app.state(); return s.tabs[s.active]; };
const open = async (app, url) => { await app.send(`do new-tab ${url}`); await app.loaded(url); };
const openPrivate = async (app, url) => { await app.send(`do new-private-tab ${url}`); await app.loaded(url); };
const go = async (app, url) => { await app.send(`do go ${url}`); await app.loaded(url); };
const text = app => app.js('document.body.innerText.trim()');
/** Visits the page that keeps everything, writes in its form and sends it. */
const keep = async app => {
  await openPrivate(app, hidden(`/keeper/${address}`)); await until('all kept', async () => await app.js('document.body.dataset.done ?? ""')).then(async () => assert.equal(await app.js('document.body.dataset.done'), 'yes'));
  assert.equal(await app.js('document.cookie + localStorage.mine'), `mine=${cookie}${local}`);
  await app.js('document.getElementById("typed").focus(); 0'); await app.js(`document.execCommand('insertText', false, '${typed}'); 0`);
  await app.js('document.forms[0].submit(); 0'); await app.loaded(hidden(`/sent/${address}`));
};

test('Private tabs', { concurrency: 4 }, async t => {
  const check = (name, body, config = {}) => t.test(name, async () => {
    const profile = temporary('profile'), apps = []; const start = async (...urls) => { apps.push(await launch({ profile, ...config }, ...urls)); return apps.at(-1); };
    try { await body(start, profile); } finally { await Promise.all(apps.map(app => app.kill())); }
  });
  // Every way to end, each with everything that a private tab does before.
  const leaves = end => check(`nothing of them is on the disk after a ${end}`, async (start, profile) => {
    let app = await start(at('/plain')); await app.loaded(at('/plain')); await keep(app);
    await app.send(`do go ${hidden(`/file/${file}`)}`); await until('a file', async () => (await app.state()).downloads[0]?.state === 'done');
    await openPrivate(app, hidden(`/other/${address}`)); await app.send('do toggle-rule stays-awake'); await app.loaded(); await app.send('do toggle-rule stays-awake'); await app.send('do toggle-rule opens-windows'); await app.loaded(); await app.send('do zoom-in'); assert.equal((await app.state()).zoom, 1.1); await app.send('do duplicate-tab'); await app.loaded(); assert.deepEqual([(await front(app)).private, (await app.state()).zoom], [true, 1.1]); await app.send('do close-tab');
    await openPrivate(app, hidden(`/other/${address}`)); await app.send('do select-tab 0'); await app.send('do sleep-tab 3'); await until('asleep', async () => (await app.state()).tabs[3].asleep, 5000);
    await openPrivate(app, hidden(`/closed/${address}`)); await app.send('do close-tab'); await app.send('do show-usage'); await app.send('usage'); await app.send('do select-tab 2'); await app.send('do toggle-inspector'); await sleep(7500);
    assert.deepEqual(traces(profile, home), [], 'while it runs'); assert.notDeepEqual(holding(profile, '/plain'), [], 'the normal tab is there, so this looks in the right place');
    await app[end](); assert.deepEqual(traces(profile, home), []);
    app = await start(); await app.loaded(at('/plain')); assert.deepEqual((await app.state()).tabs.map(tab => [tab.url, tab.private]), [[at('/plain'), false]]); assert.deepEqual((await app.state()).downloads, []);
    assert.deepEqual(fs.readdirSync(path.join(profile, 'Downloads')), ['given.zip'], 'the file stays');
  });
  await Promise.all([
    leaves('quit'), leaves('kill'),
    check('they share their cookies, and the normal tabs neither see them nor give theirs', async start => {
      const app = await start(at('/enter?who=normal')); await app.loaded(at('/enter?who=normal'));
      await openPrivate(app, at('/who')); assert.equal(await text(app), 'nobody'); await go(app, at('/enter?who=private'));
      await openPrivate(app, at('/who')); assert.equal(await text(app), 'who=private');
      await open(app, at('/who')); assert.equal(await text(app), 'who=normal'); assert.equal((await front(app)).private, false);
    }),
    check('a site cannot tell by how this Mac draws that a private tab and a normal one are of the same person', async start => {
      const app = await start(at('/a')), draw = `(() => { const c = document.createElement('canvas'), x = c.getContext('2d'); x.font = '20px serif'; x.fillText('Bruma', 5, 30); return c.toDataURL(); })()`;
      const normal = await app.js(draw); await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b')); assert.equal(await app.js(draw), normal, 'two normal tabs draw the same');
      await openPrivate(app, at('/a')); assert.notEqual(await app.js(draw), normal);
    }),
    check('closing the last one ends what they shared, and not before', async start => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); await openPrivate(app, at('/enter?who=private')); await openPrivate(app, at('/who')); assert.equal(await text(app), 'who=private');
      await app.send('do close-tab'); await openPrivate(app, at('/who')); assert.equal(await text(app), 'who=private', 'one was left');
      await app.send('do close-tab'); await app.send('do close-tab'); assert.equal((await app.state()).tabs.length, 1);
      await openPrivate(app, at('/who')); assert.equal(await text(app), 'nobody');
    }),
    check('what a private page opens is private, and what other apps open is not', async start => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); await openPrivate(app, at('/enter?who=private')); await go(app, at('/links'));
      for (const [selector, keys] of [['#link', 'command'], ['#blank'], ['#popup']]) {
        const before = (await app.state()).tabs.length; await app.click(selector, keys); const s = await until(selector, async () => { const s = await app.state(); return s.tabs.length > before && s; });
        assert.deepEqual(s.tabs.map(tab => tab.private), [false, ...Array(before).fill(true)], selector); await app.send(`do select-tab ${s.tabs.findIndex(tab => tab.url === at('/links'))}`);
      }
      await until('the pop-up', async () => (await app.state()).tabs.some(tab => tab.url === at('/a?from=popup'))); const copy = (await app.state()).tabs.findIndex(tab => tab.url === at('/a?from=popup')); await app.send(`do select-tab ${copy}`); await go(app, at('/who')); assert.equal(await text(app), 'who=private');
      await app.send('do new-private-tab'); await app.send(`open ${at('/outside')}`); await app.loaded(at('/outside')); assert.equal((await front(app)).private, false); assert.ok((await app.state()).tabs.some(tab => tab.private && !tab.url));
    }),
    check('it sleeps without writing, and comes back with what it had', async (start, profile) => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); await openPrivate(app, hidden('/enter?who=private')); await go(app, hidden('/who')); await go(app, hidden(`/other/${address}`));
      await app.send('do select-tab 0'); await app.send('do sleep-tab 1'); await until('asleep', async () => (await app.state()).tabs[1].asleep); await sleep(7500); assert.deepEqual(traces(profile, home), []);
      await app.wake(1); await app.loaded(hidden(`/other/${address}`)); assert.equal((await front(app)).private, true); await app.send('do back'); await app.loaded(hidden('/who')); assert.equal(await text(app), 'who=private');
    }),
    check('a closed one does not open again, and the history does not know what it saw', async start => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); await openPrivate(app, hidden(`/other/${address}`)); await app.send('do close-tab');
      await assert.rejects(app.send('do reopen-tab'), /no closed tab/); assert.deepEqual((await app.send('history')).map(page => page.url), [at('/plain')]);
      await app.send('do new-tab'); assert.equal((await app.send('type local')).suggestions.length, 1); await app.send('do new-tab'); assert.deepEqual((await app.send('type 127')).suggestions, []);
    }),
    check('its downloads leave the list with the last one, and one that is not over goes on', async (start, profile) => {
      const app = await start(at('/plain')), folder = path.join(profile, 'Downloads'), downloads = async () => (await app.state()).downloads.map(one => one.state); await app.loaded(at('/plain')); await openPrivate(app, hidden('/plain'));
      await app.send(`do go ${hidden(`/file/${file}`)}`); await until('a file', async () => (await downloads())[0] === 'done'); await app.send(`do go ${hidden(`/slow/${file}`)}`); await until('half', async () => (await app.state()).downloads[0].received >= 1_000_000);
      await app.send('do close-tab'); await until('one', async () => (await downloads()).length === 1); assert.deepEqual(await downloads(), ['running']);
      held.splice(0).forEach(end => end()); await until('none', async () => (await downloads()).length === 0); assert.equal(fs.statSync(path.join(folder, 'slow.zip')).size, 2_000_000); assert.deepEqual(traces(profile, home), []);
    }),
    check('the consumption window forgets their names with the last one', async start => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); await openPrivate(app, hidden('/secret')); await app.send('do select-tab 0'); await app.send('do show-usage'); await app.send('do sleep-tab 1');
      const says = await until('a message', async () => { const said = await app.send('usage'); return said.message && !/Comprobando/.test(said.message) && said; }); assert.match(says.message, /secret/); assert.match(says.rows.find(one => /secret/.test(one.name)).detail, /Privada/);
      await app.send('do select-tab 1'); await app.send('do close-tab'); const after = await app.send('usage'); assert.equal(after.open, true); assert.doesNotMatch(JSON.stringify(after), /secret|Privada/); assert.ok(after.rows.some(one => /plain/.test(one.name)));
    }),
    check('nobody takes one for a normal tab', async start => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); const says = async () => { const s = await app.state(); return [s.addressLabel, s.privateNotice]; };
      assert.deepEqual(await says(), ['Dirección', false]); await app.send('do new-private-tab'); assert.deepEqual(await says(), ['Dirección, pestaña privada', true]);
      await go(app, at('/a')); assert.deepEqual(await says(), ['Dirección, pestaña privada', false]); assert.deepEqual((await app.state()).strip.items.map(tab => tab.private), [false, true]);
      await app.send('do new-tab'); assert.deepEqual(await says(), ['Dirección', false]);
    }),
    check('no group takes one, so that no group names what was private', async start => {
      const app = await start(at('/plain')); await app.loaded(at('/plain')); await app.send('do group-tab 0'); await openPrivate(app, at('/a')); const own = (await app.state()).strip.items.find(one => one.private);
      const { menu } = await app.send(`menu ${own.x + own.width / 2} ${own.y + own.height / 2}`); assert.deepEqual(menu, ['Nueva pestaña privada', 'Fijar pestaña', 'Duplicar pestaña', 'Silenciar pestaña', 'Silenciar localhost', 'Detener sonido y video', 'Cerrar pestaña']);
      await app.send('do group-tab 1').catch(() => {}); const s = await app.state(); assert.equal(s.tabs[1].group, null); assert.equal(s.groups.length, 1);
    }),
  ]);
});
