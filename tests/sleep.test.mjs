// Corners of sleeping tabs where something could be lost without a sound. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { execFileSync } from 'node:child_process';
import { launch, sleep, temporary, until, usage } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

const typing = `const type = (e, text) => { e.focus(); document.execCommand('insertText', false, text); }`;
const button = code => `<button id=go style="width:100px;height:50px" onclick="${code}">go</button>`;
const html = {
  '/a': '<title>A</title>a',
  // React keeps the default of a field equal to its value.
  '/default': `<title>default</title><input id=f><script>${typing}; f.oninput = () => f.defaultValue = f.value</script>`,
  '/memory': `<title>memory</title><div id=f contenteditable></div><script>${typing}; let persisted; onpageshow = e => persisted = e.persisted</script>`,
  '/opener': `<title>opener</title>${button("const w = window.open(''); w.document.write('<title>receipt</title>thanks'); w.document.close()")}`,
  '/form': '<title>form</title><form method=post action=/buy></form>',
};
let server, dead, posts = 0;
before(async () => {
  server = await listen((q, s) => { if (q.method === 'POST') posts++; const body = q.url === '/buy' ? '<title>bought</title>' : html[q.url]; body ? s.writeHead(200, { 'content-type': 'text/html' }).end(body) : s.writeHead(404).end(); });
  dead = await listen(() => {}); dead.close();
});
after(() => server.close());
const at = p => `http://localhost:${server.port}${p}`;
const strip = async app => (await app.state()).tabs.map(t => t.asleep ? `(${t.title})` : t.title).join(' ');
const LATER = 2000;

test('Sleeping tabs', { concurrency: 4 }, async t => {
  const check = (name, first, body) => t.test(name, async () => { const app = await launch({ memory: { idle_ms: 400 } }, at(first)); try { await app.loaded(at(first)); await body(app); } finally { await app.kill(); } });
  const openA = async app => { await app.send(`do new-tab ${at('/a')}`); await app.loaded(at('/a')); };
  await Promise.all([
    check('typed text counts when the site makes it the default of its field', '/default', async app => {
      await app.js('type(f, "hola"); 0'); assert.equal(await app.js('f.defaultValue'), 'hola'); await openA(app); await sleep(LATER); assert.equal(await strip(app), 'default A');
    }),
    check('typed text counts after leaving the page and going back', '/memory', async app => {
      await app.js('type(f, "hola"); 0'); await app.send(`do go ${at('/a')}`); await app.loaded(at('/a')); await app.send('do back'); await app.loaded(at('/memory'));
      await until('page from memory', async () => await app.js('persisted + f.textContent') === 'truehola'); await openA(app); await sleep(LATER); assert.equal(await strip(app), 'memory A');
    }),
    check('a pop-up written by its opener stays, because no address brings it back, and so does its opener', '/opener', async app => {
      await app.click('#go'); await until('pop-up', async () => (await strip(app)).endsWith(' receipt')); await openA(app); await sleep(LATER); assert.equal(await strip(app), 'opener receipt A');
    }),
    check('a site that stays awake never sleeps, and sleeps again after taking the rule away', '/a', async app => {
      await app.send('do toggle-rule stays-awake'); await app.send(`do new-tab ${at('/form')}`); await app.loaded(at('/form')); await sleep(LATER); assert.equal(await strip(app), 'A form');
      await app.send('do select-tab 0'); await app.send('do toggle-rule stays-awake'); await app.wake(1); await until('sleep', async () => await strip(app) === '(A) form');
    }),
    check('a tab with the inspector open stays, and the inspector takes room from its page only', '/a', async app => {
      const height = async () => +await app.js('innerHeight'), whole = await height(); await app.send('do toggle-inspector'); await until('the inspector', async () => await height() < whole);
      await app.send(`do new-tab ${at('/form')}`); await app.loaded(at('/form')); assert.equal(await height(), whole); await sleep(LATER); assert.equal(await strip(app), 'A form');
      await app.send('do select-tab 0'); await until('the inspector', async () => await height() < whole); await app.send('do toggle-inspector'); await until('all the room', async () => await height() === whole);
      await app.wake(1); await until('sleep', async () => await strip(app) === '(A) form');
    }),
    check('the answer to a form that crashed says why it is not there', '/form', async app => {
      await app.js('document.forms[0].submit()'); await app.loaded(at('/buy')); const sent = posts;
      execFileSync('kill', ['-9', ...usage(app.pid).procs.filter(p => p.name.includes('WebContent')).map(p => String(p.pid))]); await sleep(1500);
      // Leaving the tab refuses the question.
      await openA(app); await app.wake(0); await until('reason', async () => (await app.js('document.body?.innerText ?? ""')).includes('no se volvió a enviar')); assert.equal(posts, sent);
    }),
    check('a page that failed wakes with its address in the bar', '/a', async app => {
      const url = `http://localhost:${dead.port}/x`; await app.send(`do go ${url}`); await until('error page', async () => await strip(app) === 'No se puede abrir la página');
      await openA(app); await until('asleep', async () => await strip(app) === '(No se puede abrir la página) A'); await app.wake(0); assert.equal((await app.state()).address, url);
    }),
  ]);
});

/** What waits in the place of a page that sleeps. `asked` has the paths that the server got, and the ones in `slow` wait in `held`. */
test('The front of a tab that sleeps', { concurrency: 4 }, async t => {
  const long = '<div style="height:9000px">';
  const pages = { '/a': '<title>A</title>a', '/b': '<title>B</title>b', '/c': '<title>C</title>c', '/long': `<title>Long</title>${long}long</div><script>onkeydown = e => { document.title = e.code; }</script>`, '/picture': '<title>Picture</title><p>text</p><img src=/late.png width=50 height=50>', '/beats': '<title>Beats</title><script>setInterval(() => fetch("/beat"), 250)</script>beats' };
  const check = (name, body, config = {}) => t.test(name, async () => {
    const asked = [], held = [], slow = new Set(), broken = new Set(), apps = [];
    const web = await listen((q, s) => {
      asked.push(q.url); if (broken.has(q.url)) return q.socket.destroy();
      const send = () => s.writeHead(200, { 'content-type': 'text/html' }).end(pages[q.url] ?? ''); slow.has(q.url) ? held.push(send) : send();
    });
    const at = path => `http://localhost:${web.port}${path}`, start = async (more, ...paths) => { const app = await launch({ ...config, ...more }, ...paths.map(at)); apps.push(app); if (paths.length) await app.loaded(at(paths[0])); return app; };
    const open = async (app, path) => { await app.send(`do new-tab ${at(path)}`); await app.loaded(at(path)); }, go = async (app, path) => { await app.send(`do go ${at(path)}`); await app.loaded(at(path)); };
    /** Leaves tab 0 asleep in `/long`, after `/a` and at 3000 points from its top, with `/b` in front. */
    const long = async () => { const app = await start({}, '/a'); await go(app, '/long'); await app.js('scrollTo(0, 3000); 0'); await sleep(300); await open(app, '/b'); await rest(app); await app.send('look light'); asked.length = 0; return app; };
    try { await body({ asked, held, slow, broken, at, start, open, go, long }); } finally { for (const app of apps) await app.kill(); web.close(); }
  });
  const rest = async (app, index = 0) => { await app.send(`do sleep-tab ${index}`); await until('asleep', async () => (await app.state()).tabs[index].asleep); };
  const view = async app => (await app.state()).asleepView, gone = app => until('the page in sight', async () => !await view(app));
  const processes = app => usage(app.pid).procs.filter(one => one.name.includes('WebContent')).length;
  const button = { button: 'Despertar', enabled: true, on: false };

  await Promise.all([
    check('showing it loads nothing, and says what is there', async ({ asked, at, long }) => {
      const app = await long(); await until('only the process of B', () => processes(app) === 1); await app.send('do select-tab 0'); await sleep(1500);
      assert.deepEqual(asked, []); assert.equal(processes(app), 1); const s = await app.state(); assert.equal(s.tabs[0].asleep, true); assert.equal(s.active, 0);
      assert.deepEqual(s.asleepView, { name: 'Long. Dormida hace un momento para ahorrar memoria.', texts: ['Así estaba hace un momento', 'Haz clic en cualquier parte'], controls: [button], look: true, fog: 72, waking: false });
      assert.equal(s.address, at('/long')); assert.equal(s.tabs[0].title, 'Long'); assert.equal(s.zoom, null); assert.equal(s.addressLabel, 'Dirección, Dormida');
    }),
    check('what needs its page is off, and what needs its address is not', async ({ asked, at, long }) => {
      const app = await long(); await app.send('do select-tab 0'); assert.equal((await app.state()).canGoBack, false); assert.deepEqual((await app.state()).can, { find: false, print: false, zoom: false, stopSound: false, reload: true, copyAddress: true });
      for (const command of ['back', 'forward', 'stop', 'find', 'print', 'zoom-in', 'actual-size', 'toggle-reader', 'toggle-inspector', 'save-page', 'export-pdf']) await assert.rejects(app.send(`do ${command}`), command);
      await assert.rejects(app.js('1'), /asleep/); await assert.rejects(app.send('own-world return 1'), /asleep/);
      await app.send('do copy-address'); await app.send('do toggle-rule opens-windows'); await app.send('key down'); await sleep(500);
      assert.equal((await app.state()).tabs[0].asleep, true); assert.deepEqual(asked, []); assert.equal((await app.state()).address, at('/long'));
      await app.wake(0); await app.loaded(at('/long')); assert.deepEqual((await app.state()).can, { find: true, print: true, zoom: true, stopSound: true, reload: true, copyAddress: true });
    }),
    ...[['a click', 'click 200 200'], ['the button', 'inner press Despertar'], ['Return', 'key return'], ['the space bar', 'key space'], ['Reload', 'do reload'], ['Reload without cache', 'do reload-without-cache']].map(([name, how]) => check(`${name} wakes it in the same place, and loads it once`, async ({ asked, at, long }) => {
      const app = await long(); await app.send('do select-tab 0'); await app.send(how); await app.loaded(at('/long')); await gone(app);
      await until('scroll', async () => await app.js('scrollY') === '3000'); assert.deepEqual(asked.filter(path => path !== '/favicon.ico'), ['/long']);
      await app.send('key down'); await until('the keys go to the page', async () => await app.js('document.title') === 'ArrowDown'); await app.send('do back'); await app.loaded(at('/a'));
    })),
    check('the fog opens while the pointer is over it', async ({ long }) => {
      const app = await long(); await app.send('do select-tab 0'); await app.send('hover 200 200'); assert.equal((await view(app)).fog, 40); await app.send('hover out'); assert.equal((await view(app)).fog, 72);
      await app.send('look dark'); assert.equal((await view(app)).fog, 80); await app.send('hover 200 200'); assert.equal((await view(app)).fog, 50); assert.equal((await app.state()).tabs[0].asleep, true);
    }),
    check('a private one, and one that sleeps because there is no memory, leave no look', async ({ at, start, open }) => {
      const app = await start({}, '/a'); await app.send(`do new-private-tab ${at('/b')}`); await app.loaded(at('/b')); await app.send('do select-tab 0'); await rest(app, 1); await app.send('do select-tab 1');
      const note = (title, path) => ({ name: `${title}. Dormida hace un momento para ahorrar memoria.`, texts: [title, 'Dormida hace un momento para ahorrar memoria.', at(path), 'o haz clic en cualquier parte'], controls: [button], look: false, fog: null, waking: false });
      assert.deepEqual(await view(app), note('B', '/b')); assert.equal((await app.state()).tabs[1].private, true); assert.equal((await app.state()).addressLabel, 'Dirección, pestaña privada, Dormida');
      await open(app, '/c'); await app.send('pressure warning'); await until('asleep', async () => (await app.state()).tabs[0].asleep); await app.send('do select-tab 0'); assert.deepEqual(await view(app), note('A', '/a'));
    }),
    check('a page that WebKit suspended leaves its look', async ({ asked, at, start, open }) => {
      const app = await start({}, '/beats'); await open(app, '/b');
      const stops = () => { let last; return until('suspended', async () => { const beats = asked.filter(path => path === '/beat').length, same = beats === last; last = beats; await sleep(1000); return same; }); };
      // The other tests can leave a page behind without a processor for longer than Bruma waits for its look.
      const looks = async () => { await stops(); await rest(app); await app.send('do select-tab 0'); return (await view(app)).look; };
      let seen = await looks(); for (let left = 2; left && !seen; left--) { await app.wake(0); await app.loaded(at('/beats')); await app.send('do select-tab 1'); seen = await looks(); }
      assert.equal(seen, true);
    }, { suspends_s: 1 }),
    check('it covers the page until there is something to see, and a second click does nothing', async ({ asked, held, slow, at, long }) => {
      const app = await long(); slow.add('/long'); await app.send('do select-tab 0'); await app.send('click 200 200'); await until('request', () => held.length);
      const waking = { name: 'Long. Despertando…', texts: ['Despertando…'], controls: [], look: true, fog: 72, waking: true }; assert.deepEqual(await view(app), waking); await app.send('click 200 200'); await app.send('key return'); await sleep(1000);
      assert.deepEqual(await view(app), waking); assert.deepEqual(asked, ['/long']); const s = await app.state(); assert.deepEqual([s.tabs[0].asleep, s.tabs[0].loading], [false, true]);
      held.splice(0).forEach(go => go()); await gone(app); await app.loaded(at('/long')); assert.equal((await app.state()).addressLabel, 'Dirección'); await app.send('key down'); await until('the keys go to the page', async () => await app.js('document.title') === 'ArrowDown');
    }),
    check('it goes away with the first thing to see, before the end of the load', async ({ held, slow, start, open }) => {
      const app = await start({}, '/picture'); await open(app, '/b'); await rest(app); slow.add('/late.png'); await app.send('do select-tab 0'); await app.send('click 200 200'); await until('the picture', () => held.length);
      await gone(app); assert.equal((await app.state()).tabs[0].loading, true);
    }),
    check('a load that fails takes it away', async ({ broken, long }) => {
      const app = await long(); broken.add('/long'); await app.send('do select-tab 0'); await app.send('click 200 200'); await gone(app); await until('the reason', async () => (await app.state()).tabs[0].title === 'No se puede abrir la página');
    }),
    check('going to another tab while it wakes leaves it behind', async ({ held, slow, at, long }) => {
      const app = await long(); slow.add('/long'); await app.send('do select-tab 0'); await app.send('click 200 200'); await until('request', () => held.length); await app.send('do select-tab 1'); assert.equal(await view(app), null); assert.equal(await app.js('document.title'), 'B');
      held.splice(0).forEach(go => go()); await until('loaded', async () => !(await app.state()).tabs[0].loading); assert.equal(await app.js('document.title'), 'B'); await app.send('do select-tab 0'); assert.equal(await view(app), null); assert.equal(await app.js('document.title'), 'Long');
    }),
    check('only the front tab of the last session loads, and the others wait without a look', async ({ asked, at, start, open }) => {
      const profile = temporary('profile'), first = await start({ profile }, '/a'); await open(first, '/b'); await first.quit(); asked.length = 0;
      const app = await start({ profile }); await app.loaded(at('/b')); assert.equal(await view(app), null); await app.send('do select-tab 0'); await sleep(500);
      assert.deepEqual(await view(app), { name: 'A. Dormida para ahorrar memoria.', texts: ['A', 'Dormida para ahorrar memoria.', at('/a'), 'o haz clic en cualquier parte'], controls: [button], look: false, fog: null, waking: false }); assert.ok(!asked.includes('/a'));
    }),
    check('a copy of it and a tab that comes back load at once', async ({ at, long }) => {
      const app = await long(); await app.send('do duplicate-tab 0'); await app.loaded(at('/long')); assert.deepEqual((await app.state()).tabs.map(tab => tab.asleep), [true, false, false]);
      await app.send('do select-tab 0'); await app.send('do close-tab'); await app.send('do reopen-tab'); await app.loaded(at('/long'));
    }),
    check('an address over it goes after its history', async ({ at, long }) => {
      const app = await long(); await app.send('do select-tab 0'); await app.send('type local'); await app.send('do toggle-rule stays-awake'); assert.equal((await app.send('type host')).address, 'localhost', 'nothing takes the keys away from who writes'); assert.equal((await app.state()).tabs[0].asleep, true); await app.send('key escape');
      await app.send(`do go ${at('/c')}`); await app.loaded(at('/c')); await gone(app); await app.send('do back'); await app.loaded(at('/long')); await app.send('do back'); await app.loaded(at('/a'));
    }),
    check('closing the tab in front leaves its neighbour as it was', async ({ asked, long }) => {
      const app = await long(); await app.send('do close-tab'); await sleep(500); const s = await app.state(); assert.deepEqual(s.tabs.map(tab => tab.asleep), [true]); assert.equal(s.asleepView.look, true); assert.deepEqual(asked, []);
    }),
    check('a page of Bruma that slept shows itself, because it loads nothing', async ({ at, start }) => {
      const profile = temporary('profile'), first = await start({ profile }, '/a'); await first.send('do show-history'); await first.send('do select-tab 0'); await first.quit();
      const app = await start({ profile }); await app.loaded(at('/a')); assert.equal((await app.state()).tabs[1].asleep, true); await app.send('do select-tab 1'); assert.equal(await view(app), null); assert.equal((await app.send('inner')).page, 'bruma://history');
    }),
  ]);
});
