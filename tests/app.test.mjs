// What a person can observe in the real app. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { execFileSync, spawnSync } from 'node:child_process'; import fs from 'node:fs'; import http from 'node:http';
import { EXE, launch, temporary, until, usage, sleep } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

const pages = {
  '/a': '<title>A</title><a id=blank target=_blank href=/b>new tab</a> <a id=plain href=/b>same tab</a> <button id=own onclick="window.open(\'/b\')">own tab</button>',
  '/b': '<title>B</title>b',
  '/late': '<title>one</title><script>onclick = () => { history.pushState(0, "", "/pushed"); document.title = "two" }</script>',
  '/words': '<!doctype html><title>Words</title><p>Niebla<p style="margin:4000px 0">otra cosa<p>Niebla',
  '/words?again': '<title>Again</title><p>ausente',
  '/clouds': '<!doctype html><title>Clouds</title><p>la nube<p>la niebla uno<p>la niebla dos<p>la niebla tres',
  '/log': `<!doctype html><title>Log</title><script>class Node {}</script><pre>${`${'una línea sin nada que ver '.repeat(5)}\n`.repeat(40_000)}la última aguja</pre>`,
  '/locked': '<title>In</title>',
  '/borrower': `<title>Borrower</title><script>const i = new Image; i.onerror = () => document.title = 'No image'; i.src = location.origin.replace('localhost', '127.0.0.1') + '/locked'</script>`,
  '/receipt': '<title>Receipt</title><h1>Receipt</h1><iframe src=/b></iframe><script>const ask = who => setTimeout(() => { who.print(); document.title += "!"; })</script>',
  '/intruder': '<title>Intruder</title><script>addEventListener("load", () => setTimeout(() => window.open("/b"), 50))</script>',
};
let server, at;
before(async () => {
  const key = `Basic ${Buffer.from('ana:good').toString('base64')}`;
  server = await listen((q, s) => q.url === '/locked' && q.headers.authorization !== key ? s.writeHead(401, { 'www-authenticate': 'Basic realm="x"', 'content-type': 'text/html' }).end('<title>Out</title>') : pages[q.url] ? s.writeHead(200, { 'content-type': 'text/html' }).end(pages[q.url]) : s.writeHead(404).end());
  at = p => `http://localhost:${server.port}${p}`;
});
after(() => server.close());

const titles = async app => (await app.state()).tabs.map(t => t.title);
/** What the find bar painted. Only its own world sees that for sure. */
const painted = async app => (await app.send('own-world return [...CSS.highlights.get("bruma-found") ?? []].join()')).js;
/** The page answers nobody for a while. */
const busy = (app, ms = 600) => app.js(`setTimeout(() => { for (const end = Date.now() + ${ms}; Date.now() < end;); }), 0`);
const active = async app => { const s = await app.state(); return s.tabs[s.active]; };

test('Bruma', { concurrency: 4 }, async t => {
  const check = (name, first, body) => t.test(name, async () => { const app = await launch({}, at(first)); try { await app.loaded(at(first)); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('a new tab opens in front, after all the others', '/a', async app => {
      await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b'));
      await app.send('do select-tab 0'); await app.send(`do new-tab ${at('/late')}`); await app.loaded(at('/late'));
      assert.deepEqual(await titles(app), ['A', 'B', 'one']); assert.equal((await app.state()).active, 2);
    }),
    check('closing a tab shows its neighbour, and closing the last one quits', '/a', async app => {
      await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b'));
      await app.send('do close-tab'); assert.equal((await active(app)).title, 'A');
      await app.send('do close-tab').catch(() => {}); assert.equal(await app.exited, 0);
    }),
    check('next and previous tab wrap around', '/a', async app => {
      await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b'));
      await app.send('do next-tab'); assert.equal((await app.state()).active, 0);
      await app.send('do previous-tab'); assert.equal((await app.state()).active, 1);
    }),
    check('the address bar, back and forward navigate the current tab', '/a', async app => {
      assert.equal((await app.state()).canGoBack, false);
      await app.send(`do go localhost:${server.port}/b`); const s = await app.loaded(at('/b'));
      assert.equal(s.canGoBack, true); assert.equal(s.address, at('/b')); assert.equal(s.tabs.length, 1);
      await app.send('do back'); assert.equal((await app.loaded(at('/a'))).canGoForward, true);
      await app.send('do forward'); await app.loaded(at('/b'));
    }),
    check('address and title follow a page that changes them without loading', '/late', async app => {
      await app.js('document.body.click()');
      await until('new title', async () => (await active(app)).title === 'two');
      assert.equal((await app.state()).address, at('/pushed'));
    }),
    check('a page that closes the only tab leaves an empty one', '/a', async app => {
      await app.js('window.close(); 0'); await until('empty', async () => !(await app.state()).tabs[0].url); const { tabs } = await app.state(); assert.equal(tabs.length, 1); await app.send(`do go ${at('/b')}`); await app.loaded(at('/b'));
    }),
    check('a link to a new window opens a tab that knows its opener and can close itself', '/a', async app => {
      await app.click('#own'); await app.loaded(at('/b'));
      assert.equal((await app.state()).tabs.length, 2); assert.equal(await app.js('String(!!window.opener)'), 'true');
      await app.js('window.close(); 0'); await until('one tab', async () => (await app.state()).tabs.length === 1);
      await app.click('#blank'); await app.loaded(at('/b'));
      assert.equal((await app.state()).tabs.length, 2);
    }),
    check('a page cannot open tabs on its own', '/intruder', async app => { await sleep(1500); assert.deepEqual(await titles(app), ['Intruder']); }),
    check('command-click opens a tab behind the current one', '/a', async app => {
      await app.click('#plain', 'command');
      await until('second tab', async () => (await titles(app)).join() === 'A,B'); assert.equal((await app.state()).active, 0);
    }),
    check('a page that cannot load says so, and reload recovers', '/a', async app => {
      const spare = await listen(() => {}); const url = `http://localhost:${spare.port}/later`; spare.close();
      await app.send(`do go ${url}`); await until('error page', async () => { const x = await active(app); return x.url === url && !x.loading && x.title; });
      assert.ok((await app.js('document.body.innerText')).includes(`localhost`));
      const back = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end('<title>Recovered</title>'), spare.port);
      try { await app.send('do reload'); await until('recovery', async () => (await active(app)).title === 'Recovered'); } finally { back.close(); }
    }),
    check('a load that fails late does not replace the page opened after it', '/a', async app => {
      const dead = await listen(() => {}); dead.close();
      for (let i = 0; i < 40; i++) {
        await app.send(`do go http://localhost:${dead.port}/`); await sleep(i % 8); await app.send(`do go ${at(i % 2 ? '/a' : '/b')}`);
        const wanted = i % 2 ? 'A' : 'B'; let title;
        await until('page', async () => (title = (await active(app)).title) === wanted).catch(() => assert.fail(`attempt ${i} shows ${title}`));
      }
    }),
    check('a tab whose process dies comes back', '/a', async app => {
      const web = usage(app.pid).procs.filter(p => p.name.includes('WebContent')); execFileSync('kill', ['-9', ...web.map(p => String(p.pid))]);
      await until('page alive', () => Promise.race([app.js('document.title').then(x => x === 'A', () => false), sleep(1000)]));
    }),
    check('a link from another app opens in front, and takes the place of an empty tab', '/a', async app => {
      await app.send(`open ${at('/b')}`); await app.loaded(at('/b')); assert.deepEqual(await titles(app), ['A', 'B']);
      await app.send('do new-tab'); await app.send(`open ${at('/a')}`); await app.loaded(at('/a')); assert.deepEqual(await titles(app), ['A', 'B', 'A']); assert.equal((await app.state()).active, 2);
    }),
    check('the find bar goes from one match to the next, and closes when another page is in front', '/words', async app => {
      const finding = async () => (await app.state()).finding;
      assert.equal(await finding(), false); const height = +await app.js('innerHeight'); await app.send('do find'); assert.equal(await finding(), true);
      await until('room for the bar', async () => +await app.js('innerHeight') < height);
      const press = async (command, below) => { await app.send(command); await until(`${command} ${below ? 'below' : 'above'}`, async () => +await app.js('scrollY') > 4000 === below); };
      await press('find niebla', false); await sleep(300); await press('do find-next', true); await press('do find-next', false); await press('do find-previous', true); await app.send('find otra'); await until('otra', async () => await app.js('String(getSelection())') === 'otra');
      await app.send('find ausente'); await until('nothing', async () => (await app.state()).foundNothing); await app.send('find niebla'); await until('something', async () => !(await app.state()).foundNothing);
      await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b')); assert.equal(await finding(), false); 
      await app.send('do close-tab'); await until('all the room', async () => +await app.js('innerHeight') >= height); await app.send('do new-tab'); await assert.rejects(app.send('do find-next'), /no page/);
      for (const page of ['newtab', 'downloads', 'extensions']) {
        await app.send(`do go bruma://${page}`); assert.equal((await app.send('inner')).page, `bruma://${page}`);
        const find = app.send('do find'); await (page === 'extensions' ? assert.rejects(find, /no page to look in/) : find); assert.equal(await finding(), false, `no bar over ${page}`);
      }
    }),
    check('the arrows of the find bar work as soon as there is something to look for', '/words', async app => {
      const can = async () => (await app.state()).canStep; await app.send('do find'); assert.equal(await can(), false, 'nothing written');
      await app.send('find niebla'); await until('a match', can); await app.send(`do new-tab ${at('/b')}`); await app.loaded(at('/b')); await app.send('do close-tab');
      await app.send('do find'); assert.equal(await can(), true, 'the text of the last time'); await app.send('find ausente'); await until('nothing', async () => !(await can()));
      await app.send(`do go ${at('/words?again')}`); await app.loaded(at('/words?again')); await until('another page can have it', can);
      await app.send('do find-next'); await until('it has it', async () => await app.js('String(getSelection())') === 'ausente');
    }),
    check('letters that wait for a busy page end at the last text, and a step goes on from its match', '/clouds', async app => {
      const at = 'getSelection().rangeCount ? getSelection() + " in " + getSelection().getRangeAt(0).startContainer.data : ""', ends = where => until(where, async () => await app.js(at) === where);
      await app.send('do find');
      const write = async (...commands) => { await busy(app); for (const command of commands) await app.send(command); };
      await write('find n', 'find ni', 'find nie', 'find nieb', 'find niebla'); await ends('niebla in la niebla uno');
      await app.send('find nube'); await ends('nube in la nube'); await write('find n', 'find ni', 'find niebla', 'do find-next'); await ends('niebla in la niebla dos'); await until('painted', async () => await painted(app) === 'niebla'); assert.equal((await app.state()).canStep, true);
      await write('find nieb', 'find niebl', 'do find-previous', 'find niebla'); await ends('niebla in la niebla uno'); await write('find n', 'find nada'); await until('nothing', async () => (await app.state()).foundNothing);
      await write('find n', 'find ni', 'find niebla', 'key escape'); await ends('niebla in la niebla uno'); assert.equal((await app.state()).finding, false); assert.equal(await painted(app), ''); await app.send('do find');
      await app.send('find niebla'); await until('something', async () => await painted(app) === 'niebla'); await write('find n', 'find'); await until('nothing painted', async () => await painted(app) === ''); assert.equal(await app.js('`${getSelection()}`'), ''); assert.equal((await app.state()).foundNothing, false);
    }),
    check('letters do not wait for a search that nobody will answer', '/clouds', async app => {
      const finds = () => until('painted', async () => await painted(app) === 'niebla', 10_000), search = async ms => { await app.send('do find'); await busy(app, ms); await app.send('find nie'); await app.send('find niebl'); };
      // Only the process of this page: if it dies twice in a row, Bruma does not load the page again.
      await search(20_000); await sleep(1000); const [web] = usage(app.pid).procs.filter(p => p.name.includes('WebContent')).sort((a, b) => b.cpu_s - a.cpu_s); execFileSync('kill', ['-9', String(web.pid)]);
      await until('page alive', () => Promise.race([app.js('document.title').then(x => x === 'Clouds', () => false), sleep(1000)])); await app.send('find niebla'); await finds();
      await search(600); await app.send(`do new-tab ${at('/b')}`); await app.send('do close-tab'); await app.send('do find'); await app.send('find niebla'); await finds();
      await search(20_000); const there = at('/clouds').replace('localhost', '127.0.0.1'); await app.send(`do go ${there}`); await app.loaded(there); await app.send('find niebla'); await finds();
    }),
    check('a very long page is not read again for every letter', '/log', async app => {
      // The processor that the page spends, and not the time: a slow computer answers late. The letters go at once, or it could end each search before the next one comes.
      const spent = () => Math.max(...usage(app.pid).procs.filter(p => p.name.includes('WebContent')).map(p => p.cpu_s));
      const nothing = async () => (await app.state()).foundNothing, cost = async (done, ...texts) => { const before = spent(); await Promise.all(texts.map(text => app.send(`find ${text}`))); await until(texts.at(-1), done, 60_000); return spent() - before; };
      const absent = async (...texts) => { await app.send('find'); await until('nothing to look for', async () => !await nothing()); return cost(nothing, ...texts); }, selected = text => async () => await app.js('`${getSelection()}`') === text;
      await app.send('do find'); const one = Math.min(await absent('ausente'), await absent('ausente')), burst = await absent(...Array.from({ length: 12 }, (_, i) => `ausente${i}`)); assert.ok(burst < one * 6, `12 texts at once: ${burst} s, and one: ${one} s`);
      await cost(selected('agu'), 'agu'); const more = Math.min(await cost(selected('aguj'), 'aguj'), await cost(selected('aguja'), 'aguja')); assert.ok(more < one / 2, `one letter more: ${more} s, and the whole page: ${one} s`);
    }),
    check('the address says which pages Bruma wrote, and where the keys go', '/a', async app => {
      const label = async () => (await app.state()).addressLabel, ring = async () => (await app.state()).addressRing;
      await app.send('do edit-address'); assert.equal(await ring(), true); await app.send('key escape'); assert.equal(await ring(), false);
      const late = http.createServer((q, s) => { s.writeHead(200, { 'content-type': 'text/html' }); s.write(`<p>Hola${' '.repeat(4000)}`); }); await new Promise(r => late.listen(0, 'localhost', r)); const { port } = late.address(); await new Promise(r => late.close(r));
      await app.send(`do go http://localhost:${port}/`); await until('the error', async () => await label() === 'Dirección, Página de Bruma'); await new Promise(r => late.listen(port, 'localhost', r));
      try { await app.send('do reload'); await until('the page', async () => (await app.js('document.body?.innerText ?? ""')).trim() === 'Hola'); assert.equal(await label(), 'Dirección'); } finally { late.closeAllConnections(); late.close(); }
    }),
    check('a site that asks for a password gets the one that a person writes', '/a', async app => {
      const asked = detail => until(`a question ${detail}`, async () => { const { dialog } = await app.state(); return dialog && detail.test(dialog.detail) && dialog; });
      await app.send(`do go ${at('/locked')}`); assert.match((await asked(/no es segura/)).title, /^localhost /);
      await app.send('fill ana bad'); await app.send('answer Entrar'); await asked(/no sirvieron/);
      await app.send('answer Cancelar'); await until('the page of who has no password', async () => (await active(app)).title === 'Out');
      await app.send('do reload'); await asked(/no es segura/); await app.send('fill ana good'); await app.send('answer Entrar');
      await until('the page', async () => (await active(app)).title === 'In'); await app.send('do reload'); await app.loaded(at('/locked')); assert.equal((await active(app)).title, 'In');
    }),
    check('a question of a page does not keep Bruma open', '/a', async app => {
      await app.js('setTimeout(() => confirm("stay?")); 0'); await until('question', async () => (await app.state()).dialog); await app.quit(); assert.equal(await app.exited, 0);
    }),
    check('an image from another site cannot ask for a password', '/borrower', async app => {
      await until('no image', async () => (await active(app)).title === 'No image'); assert.equal((await app.state()).dialog, null);
    }),
    check('a page prints, by itself or from one of its frames, and waits until that ends', '/receipt', async app => {
      const covered = is => until(`print panel ${is}`, async () => (await app.state()).covered === is);
      await app.send('do print'); await covered(true); await app.send('close-sheet'); await covered(false);
      for (const [who, title] of [['window', 'Receipt!'], ['frames[0]', 'Receipt!!']]) {
        const before = (await active(app)).title; await app.js(`ask(${who}); 0`); await covered(true); await sleep(200); assert.equal((await active(app)).title, before);
        await app.send('close-sheet'); await until(title, async () => (await active(app)).title === title); await covered(false);
      }
    }),
    check('the last tab does not close while it prints', '/a', async app => {
      await app.send('do print'); await until('print panel', async () => (await app.state()).covered); await app.send('do close-tab'); assert.equal((await app.state()).covered, true);
      await app.send('close-sheet'); await until('no panel', async () => !(await app.state()).covered); await app.send('do close-tab').catch(() => {}); assert.equal(await app.exited, 0);
    }),
    check('sites see Safari', '/a', async app => assert.match(await app.js('navigator.userAgent'), /Version\/\d+[\d.]* Safari\/[\d.]+$/)),
  ]);
});

test('a run of the tests has nothing in sight, and no app that gives it the front', async () => {
  const app = await launch({}, at('/a'));
  try {
    await app.loaded(at('/a')); const said = execFileSync('/usr/bin/lsappinfo', ['info', '-app', String(app.pid)], { encoding: 'utf8' });
    assert.match(said, /type="UIElement"/); assert.doesNotMatch(said, /parentASN/);
  } finally { await app.kill(); }
});

test('an option that Bruma does not know opens nothing', () => {
  const home = temporary('home'), run = option => spawnSync(EXE, [option], { env: { ...process.env, CFFIXED_USER_HOME: home }, timeout: 5000, encoding: 'utf8' });
  const version = run('--version'), other = run('--verison');
  assert.deepEqual([version.status, version.stdout.startsWith('Bruma ')], [0, true]); assert.deepEqual([other.status, other.stderr.startsWith('bruma [--automation')], [1, true]);
  assert.deepEqual(fs.readdirSync(home), []);
});
