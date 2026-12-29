// What the history keeps, what it must never keep, and what is left after deleting it. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

const SECRET = 'correct-horse-battery';
const html = {
  '/a': '<title>A</title>a', '/b': '<title>B</title>b', '/c': '<title>C</title>c', '/two': '<title>Two</title>two', '/private': '<title>Hidden title</title>p',
  '/spa': '<title>Spa</title><a name=x>spa</a>', '/song': '<title>La bruma — Canción</title>song',
  '/buy': `<title>Buy</title><form method=post action=/bought?card=${SECRET}><input name=password value=${SECRET}></form>`, [`/bought?card=${SECRET}`]: '<title>Bought</title>thanks',
  '/login': '<title>Login</title><form method=post action=/enter></form>',
  '/blob': '<title>Blob</title><script>const go = () => location = URL.createObjectURL(new Blob(["<title>Made here</title>blob"], { type: "text/html" }))</script>',
};
let server, web;
before(async () => {
  const answer = (q, s) => {
    if (q.url === '/hop') return s.writeHead(302, { location: '/hop2' }).end();
    if (q.url === '/hop2' || q.url === '/enter') return s.writeHead(302, { location: '/two' }).end();
    const body = html[q.url]; body ? s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body) : s.writeHead(404).end();
  };
  server = await listen(answer); web = await proxy(answer);
});
after(() => { server.close(); web.close(); });
const at = p => `http://localhost:${server.port}${p}`;

// Nothing here may touch the home folder of the person, not even by mistake.
const home = process.env.CFFIXED_USER_HOME = temporary('home');
const files = folder => fs.readdirSync(folder, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).map(f => path.join(f.parentPath, f.name));
/** The files that hold `text`, as it is, in UTF-16 or inside something in base64. */
const holding = (folder, text) => files(folder).filter(f => {
  const raw = fs.readFileSync(f), inside = (raw.toString('latin1').match(/[A-Za-z0-9+/]{16,}=*/g) ?? []).map(s => Buffer.from(s, 'base64'));
  return [raw, ...inside].some(b => b.includes(text) || b.includes(Buffer.from(text, 'utf16le')));
}).map(f => path.basename(f));
const databases = names => names.filter(name => name.startsWith('history'));

/** The newest first, as `path title visits`. */
const visits = async (app, text = '') => (await app.send(`history ${text}`.trim())).map(p => `${p.url.replace(at(''), '')} «${p.title}» ${p.visits}`);
const keeps = (app, ...wanted) => until('history', async () => (await visits(app)).join() === wanted.join()).catch(async () => assert.deepEqual(await visits(app), wanted));
const go = async (app, p, end = p) => { await app.send(`do go ${at(p)}`); await app.loaded(at(end)); };
const open = async (app, p) => { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); };
const submit = async (app, end) => { await app.js('document.forms[0].submit(); 0'); await app.loaded(at(end)); };
const error = app => until('error page', async () => { const s = await app.state(), t = s.tabs[s.active]; return !t.loading && t.title && (await app.js('document.body.innerText')).includes('localhost'); });

/** What the page of Bruma in front has in sight. */
const page = async app => (await app.send('inner')).state.rows;
/** Opens Bruma with 450 pages, one for each hour that went by. */
const old = async (start, profile) => {
  const first = await start(); await keeps(first); await first.quit();
  const rows = Array.from({ length: 450 }, (_, i) => `('${at(`/old/${i}`)}', 'Old ${i}', 'old ${i}', 'localhost', 1, ${Date.now()} - ${i} * 3600000)`); execFileSync('sqlite3', [path.join(profile, 'history.db'), `INSERT INTO page (address, title, folded, site, visits, last) VALUES ${rows}`]);
  return start();
};

test('The history', { concurrency: 4 }, async t => {
  // `start` opens Bruma as often as a check wants, always on the same profile.
  const check = (name, body, config = {}) => t.test(name, async () => {
    const profile = temporary('profile'), apps = []; const start = async (...urls) => { apps.push(await launch({ profile, ...config }, ...urls)); return apps.at(-1); };
    try { await body(start, profile); } finally { await Promise.all(apps.map(app => app.kill())); }
  });
  await Promise.all([
    check('a visit is a load, the end of a redirect, going back and going forward, but not a reload', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await keeps(app, '/a «A» 1');
      await go(app, '/hop', '/two'); await keeps(app, '/two «Two» 1', '/a «A» 1');
      await app.send('do reload'); await sleep(300); await app.loaded(at('/two')); await keeps(app, '/two «Two» 1', '/a «A» 1');
      await app.send('do back'); await app.loaded(at('/a')); await keeps(app, '/a «A» 2', '/two «Two» 1');
      await app.send('do forward'); await app.loaded(at('/two')); await keeps(app, '/two «Two» 2', '/a «A» 2');
    }),
    check('a page that goes somewhere else without loading counts, with the title that it gets later', async start => {
      const app = await start(at('/spa')); await app.loaded(at('/spa')); await keeps(app, '/spa «Spa» 1');
      await app.js('history.pushState(0, "", "/video"); setTimeout(() => document.title = "Video", 200); 0'); await keeps(app, '/video «Video» 1', '/spa «Spa» 1');
      await app.js('history.replaceState(0, "", "/video?t=5"); document.title = "Video at 5"; 0'); await keeps(app, '/video «Video at 5» 1', '/spa «Spa» 1');
      // Another place in the same entry: the title is not for the one before.
      await app.js('history.replaceState(0, "", "/other"); document.title = "Other"; 0'); await sleep(300); await keeps(app, '/video «Video at 5» 1', '/spa «Spa» 1');
      await app.js('location.hash = "x"; 0'); await keeps(app, '/other#x «Other» 1', '/video «Video at 5» 1', '/spa «Spa» 1');
      await app.js('history.go(-2); 0'); await until('back', async () => (await visits(app))[0].startsWith('/spa') && (await visits(app))[0].endsWith(' 2'));
    }),
    check('waking a tab, reopening it or restoring the session is not a visit', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b'); const wanted = ['/b «B» 1', '/a «A» 1']; await keeps(app, ...wanted);
      await until('A asleep', async () => (await app.state()).tabs[0].asleep); await app.wake(0); await app.loaded(at('/a')); await sleep(300); await keeps(app, ...wanted);
      await app.send('do close-tab'); await app.send('do reopen-tab'); await app.loaded(at('/a')); await sleep(300); await keeps(app, ...wanted);
      await app.quit(); app = await start(); await app.loaded(at('/a')); await app.wake((await app.state()).tabs.findIndex(tab => tab.url === at('/b'))); await app.loaded(at('/b')); await sleep(300); await keeps(app, ...wanted);
      // Nor when it ends before the page is there: WebKit then loads it as a new one.
      await app.quit(); app = await start(); await app.quit(); app = await start(); await app.loaded(at('/b')); await sleep(300); await keeps(app, ...wanted);
      // The tabs that came back count again from there.
      await go(app, '/c'); await app.send('do back'); await app.loaded(at('/b')); await keeps(app, '/b «B» 2', '/c «C» 1', '/a «A» 1');
    }, { memory: { idle_ms: 400 } }),
    check('a tab whose history is not for the disk comes back without a visit', async start => {
      let app = await start(at('/buy')); await app.loaded(at('/buy')); await submit(app, `/bought?card=${SECRET}`); await go(app, '/a'); await keeps(app, '/a «A» 1', '/buy «Buy» 1');
      await app.quit(); app = await start(); await app.loaded(at('/a')); await sleep(300); await keeps(app, '/a «A» 1', '/buy «Buy» 1');
      await go(app, '/b'); await keeps(app, '/b «B» 1', '/a «A» 1', '/buy «Buy» 1');
    }),
    check('a page that cannot load is not a visit until it does', async start => {
      const spare = await listen(() => {}), url = `http://localhost:${spare.port}/later`; spare.close();
      const app = await start(at('/a')); await app.loaded(at('/a')); await app.send(`do go ${url}`); await error(app); await keeps(app, '/a «A» 1');
      const back = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end('<title>Recovered</title>'), spare.port);
      try { await app.send('do reload'); await keeps(app, `${url} «Recovered» 1`, '/a «A» 1'); } finally { back.close(); }
      // It fails again where it was counted, and works again: still the same visit.
      await app.send('do reload'); await error(app); const again = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end('<title>Again</title>'), spare.port);
      try { await app.send('do reload'); await keeps(app, `${url} «Again» 1`, '/a «A» 1'); } finally { again.close(); }
      await app.send('do back'); await app.loaded(at('/a')); await keeps(app, '/a «A» 2', `${url} «Again» 1`);
      await app.send(`do go http://localhost:${spare.port}/dead`); await error(app); await app.send('do back'); await app.loaded(at('/a')); await keeps(app, '/a «A» 3', `${url} «Again» 1`);
    }),
    check('what others wrote, what a form got and who enters never reach the file', async (start, profile) => {
      const app = await start(at('/buy')); await app.loaded(at('/buy')); await submit(app, `/bought?card=${SECRET}`); await app.js('history.pushState(0, "", "/bought/more"); 0'); await sleep(300);
      await go(app, '/a'); await app.send('do back'); await until('back', async () => (await app.state()).address.includes('/bought')); await sleep(500);
      if ((await app.state()).dialog) await app.send('answer Cancelar');
      await go(app, '/login'); await submit(app, '/two');
      await go(app, '/blob'); await app.js('go(); 0'); await until('blob', async () => (await app.state()).address.startsWith('blob:')); await app.send('do go about:blank'); await sleep(300);
      await app.send(`do go ${at('/c').replace('//', `//someone:${SECRET}@`)}`); await until('page', async () => (await visits(app))[0].startsWith('/c'));
      const kept = await visits(app); assert.deepEqual(kept.map(p => p.split(' ')[0]), ['/c', '/blob', '/two', '/login', '/a', '/buy']);
      await app.quit(); for (const text of [SECRET, 'someone', 'bought', 'Made here', 'about:', 'blob:']) assert.deepEqual(databases(holding(profile, text)), [], text);
    }),
    check('a closed tab whose page is deleted does not come back', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a'));
      for (const p of ['/b', '/c']) { await open(app, p); await app.send('do close-tab'); }
      await app.send(`do forget-page ${at('/c')}`); await app.send('do reopen-tab'); await app.loaded(at('/b')); await assert.rejects(app.send('do reopen-tab'), /no closed tab/);
      await app.send('do close-tab'); await app.send('do clear-history hour'); await assert.rejects(app.send('do reopen-tab'), /no closed tab/);
    }),
    check('it is there the next time, and what is deleted is in no file, without touching the tabs', async (start, profile) => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/private'); await app.send('do close-tab'); await app.quit();
      app = await start(); await keeps(app, '/private «Hidden title» 1', '/a «A» 1'); assert.deepEqual(databases(holding(profile, 'Hidden title')).length > 0, true);
      const session = path.join(profile, 'session.json'); await app.quit(); const before = fs.readFileSync(session); app = await start(); await app.loaded(at('/a'));
      await app.send(`do forget-page ${at('/private')}`); await keeps(app, '/a «A» 1'); for (const text of ['/private', 'Hidden title']) assert.deepEqual(holding(profile, text), [], text);
      await app.send('do clear-history hour'); await keeps(app); assert.deepEqual(databases(holding(profile, 'localhost')), []);
      // The title of a page that is still open does not bring it back.
      await app.js('document.title = "Again"; 0'); await sleep(300); await keeps(app); assert.deepEqual(fs.readFileSync(session), before);
      for (const span of ['today', 'all']) { await go(app, '/b'); await go(app, '/a'); assert.equal((await visits(app)).length, 2); await app.send(`do clear-history ${span}`); await keeps(app); assert.deepEqual(databases(holding(profile, 'localhost')), [], span); }
      await app.kill(); assert.deepEqual(databases(holding(profile, 'localhost')), []);
    }),
    check('deleting from the menu asks first, and says what stays', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await keeps(app, '/a «A» 1');
      for (const [answer, left] of [['Cancelar', ['/a «A» 1']], ['Borrar', []]]) {
        await app.send('do ask-to-clear-history'); assert.match((await until('question', async () => (await app.state()).dialog)).detail, /Se quedan las cookies.*las pestañas abiertas/); await app.send(`answer ${answer}`); await until('answered', async () => !(await app.state()).dialog); await keeps(app, ...left);
      }
    }),
    check('a run without a profile leaves nothing and finds nothing', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await keeps(app, '/a «A» 1'); await app.quit(); assert.deepEqual(files(home).filter(f => /history\.db/.test(f)), []);
      app = await start(); await keeps(app);
    }, { profile: undefined }),
    check('a broken file starts a new history', async (start, profile) => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await keeps(app, '/a «A» 1'); await app.quit(); for (const file of databases(files(profile).map(f => path.basename(f)))) fs.writeFileSync(path.join(profile, file), 'nothing that a database has'.repeat(400));
      app = await start(); await keeps(app); await go(app, '/b'); await keeps(app, '/b «B» 1'); await app.quit(); app = await start(); await keeps(app, '/b «B» 1');
    }),
    check('finds words without their accents and in any order', async start => {
      const app = await start(at('/song')); await app.loaded(at('/song')); await go(app, '/a'); await keeps(app, '/a «A» 1', '/song «La bruma — Canción» 1');
      for (const text of ['cancion bruma', 'BRUMA', 'song canción']) assert.deepEqual(await visits(app, text), ['/song «La bruma — Canción» 1'], text);
      assert.deepEqual(await visits(app, 'cancion lluvia'), []);
    }),
    check('the start of a site that somebody visited is enough to go there, and the rest still searches', async start => {
      const site = 'site.test', on = p => `http://${site}${p}`, app = await start(on('/a')); await app.loaded(on('/a')); await app.send(`do go ${on('/song')}`); await app.loaded(on('/song')); const type = text => app.send(`type ${text}`);
      let s = await type('sit'); assert.deepEqual([s.address, s.selected], [site, site.slice(3)]); assert.deepEqual(s.suggestions.map(p => p.url.replace(on(''), '')).sort(), ['/a', '/song']);
      // What was deleted does not come back until something else is typed.
      s = await app.send('key delete'); assert.deepEqual([s.address, s.selected], ['sit', '']); s = await app.send('key delete'); assert.equal(s.address, 'si'); s = await type('t'); assert.equal(s.address, site);
      await app.send('key return'); await app.loaded(on('/'));
      // Escape leaves only what was typed, and once more the address of the page.
      s = await type('sit'); s = await app.send('key escape'); assert.deepEqual([s.address, s.suggestions], ['sit', []]); s = await app.send('key escape'); assert.equal(s.address, on('/'));
      // The arrows go through the pages and back to the text.
      s = await type('cancion'); assert.deepEqual([s.address, s.row, s.suggestions.map(p => p.title)], ['cancion', null, ['La bruma — Canción']]);
      s = await app.send('key down'); assert.deepEqual([s.address, s.row], [on('/song'), 0]); s = await app.send('key down'); assert.deepEqual([s.address, s.row], ['cancion', null]); await app.send('key up'); await app.send('key return'); await app.loaded(on('/song'));
      // Nothing is put after a whole name, a text with spaces or one that nobody visited.
      for (const text of ['site.test', 'sit a', 'nothing like this']) { s = await type(text); assert.deepEqual([s.address, s.selected], [text, '']); await app.send('key escape'); if (s.suggestions.length) await app.send('key escape'); }
      await type('nothing like this'); await app.send('key return'); await until('search', async () => (await app.state()).address === 'https://www.google.com/search?q=nothing%20like%20this');
      await app.send('do clear-history all'); s = await type('sit'); assert.deepEqual([s.address, s.suggestions], ['sit', []]);
    }, { proxy: web.port }),
    check('the page goes down as far as the history does, and its keys open and delete', async (start, profile) => {
      const app = await old(start, profile), tabs = async () => (await app.state()).tabs.map(t => t.url.replace(at(''), '')).join();
      await app.send('do show-history'); assert.equal(await tabs(), 'bruma://history'); await app.send('inner accept'); await app.send('key return command'); await until('new tab', async () => await tabs() === 'bruma://history,/old/0'); assert.equal((await app.state()).active, 0);
      // Its own visit comes with the load, and would bring back what the key deletes.
      await until('loaded', async () => !(await app.state()).tabs[1].loading);
      await app.send('key delete'); assert.equal((await visits(app, 'old'))[0], '/old/1 «Old 1» 1');
      for (let i = 1; i < 420; i++) await app.send('key down');
      assert.deepEqual((await page(app)).filter(r => r.chosen).map(r => r.title), ['Old 420']);
      await app.send('key return'); await until('same tab', async () => await tabs() === '/old/420,/old/0').catch(async () => assert.equal(await tabs(), '/old/420,/old/0'));
      // What the page of the web replaced is one step back.
      await until('loaded', async () => !(await app.state()).tabs[0].loading); await app.send('do back'); await until('back', async () => await tabs() === 'bruma://history,/old/0'); assert.ok((await page(app)).length);
    }),
    check('the page has the days, finds words, and only reads what somebody sees', async (start, profile) => {
      const app = await old(start, profile); await app.send('do show-history'); let { state, texts } = await app.send('inner');
      assert.equal(texts[0], 'Historial'); assert.equal(state.read, 200); assert.ok(state.rows.length < 60, `${state.rows.length} rows`); const days = state.rows.filter(r => r.day).map(r => r.day); assert.equal(days[0], 'Hoy'); assert.equal(days[1] ?? 'Ayer', 'Ayer');
      // The menu asks for the search of the page, not for the one of the web.
      await app.send('do find'); assert.equal((await app.state()).finding, false); ({ state } = await app.send('inner write old 449')); assert.deepEqual(state.rows.filter(r => r.url).map(r => r.title), ['Old 449']); assert.match(state.rows[0].day, /^[A-ZÁÉÍÓÚ].* de /);
      const none = await app.send('inner write lluvia'); assert.deepEqual([none.state.rows, none.texts.at(-1)], [[], 'Ninguna página tiene esas palabras.']);
    }),
    check('the page shows a visit that arrives while it is in front', async (start, profile) => {
      const app = await old(start, profile); await app.send('do show-history'); await app.send('inner press Abrir en otra pestaña: Old 5');
      await until('the new visit first', async () => (await page(app)).find(r => r.url)?.url === at('/old/5'));
    }),
    check('its buttons delete one page or the chosen ones, and open behind', async (start, profile) => {
      const app = await old(start, profile), first = async () => (await page(app)).filter(r => r.url).slice(0, 2).map(r => r.title); await app.send('do show-history'); assert.deepEqual(await first(), ['Old 0', 'Old 1']);
      await app.send('inner press Quitar: Old 0'); assert.deepEqual(await first(), ['Old 1', 'Old 2']);
      for (const n of [1, 3]) await app.send(`inner press Elegir: Old ${n}`); await app.send('inner press Quitar 2 páginas'); assert.deepEqual(await first(), ['Old 2', 'Old 4']); assert.equal((await visits(app, 'old 3')).includes('/old/3 «Old 3» 1'), false);
      await app.send('inner press Abrir en otra pestaña: Old 2'); const s = await until('tab', async () => { const s = await app.state(); return s.tabs.length === 2 && s; }); assert.deepEqual([s.active, s.tabs[1].url], [0, at('/old/2')]);
      await app.send('inner press Borrar historial…'); assert.match((await until('question', async () => (await app.state()).dialog)).title, /Qué parte del historial/);
    }),
    check('a press on a page opens it there, and with Command behind', async (start, profile) => {
      const app = await old(start, profile), press = async (title, more = '') => { const { at: [x, y] } = (await page(app)).find(r => r.title === title); await app.send(`click ${x} ${y}${more}`); }; await app.send('do show-history');
      await press('Old 3', ' command'); let s = await until('behind', async () => { const s = await app.state(); return s.tabs.length === 2 && s; }); assert.deepEqual([s.active, s.tabs[1].url], [0, at('/old/3')]);
      const [day] = await page(app); await app.send(`click ${day.at[0]} ${day.at[1]}`); assert.equal((await app.state()).tabs[0].url, 'bruma://history');
      await press('Old 5'); const here = url => until(url, async () => (await app.state()).tabs[0].url === url); await here(at('/old/5')); await app.loaded(at('/old/5'));
      // The button at the side of the mouse, over a row: it goes where the person was, and does not open the row.
      await app.send('side back 50 100'); await here('bruma://history'); const { at: [x, y] } = (await page(app)).find(r => r.title === 'Old 7'); await app.send(`side forward ${x} ${y}`); await here(at('/old/5')); assert.equal((await app.state()).tabs.length, 2);
    }),
    check('the page is one, and shows what was visited while it was behind', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await app.send('do show-history'); const titles = async () => (await page(app)).filter(r => r.url).map(r => r.title); assert.deepEqual(await titles(), ['A']);
      await open(app, '/b'); await keeps(app, '/b «B» 1', '/a «A» 1'); await app.send('do show-history'); const { tabs, active } = await app.state(); assert.deepEqual([tabs.length, active], [3, 1]); assert.deepEqual(await titles(), ['B', 'A']);
      await app.send('do clear-history all'); assert.deepEqual([(await app.send('inner')).texts.at(-1), await titles()], ['Aquí aparecen las páginas que visitas.', []]);
    }),
  ]);
});
