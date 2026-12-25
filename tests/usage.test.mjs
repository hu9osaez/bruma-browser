// What the window with the consumption says, in the real app. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until, usage } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

const html = {
  '/a': '<title>A</title>a', '/b': '<title>B</title>b', '/same': '<title>A</title>another a',
  // Random, because macOS compresses what repeats.
  '/heavy': '<title>heavy</title><script>kept = []; for (let i = 0; i < 1600; i++) kept.push(crypto.getRandomValues(new Uint8Array(65536)))</script>',
  '/busy': `<title>busy</title><script>new Worker(URL.createObjectURL(new Blob(['for (;;);'])))</script>`,
  '/input': `<title>input</title><input id=f><script>const type = (e, text) => { e.focus(); document.execCommand('insertText', false, text); }</script>`,
  '/opener': `<title>opener</title><button id=go style="width:100px;height:50px" onclick="const w = window.open(''); w.document.write('<title>receipt</title>thanks'); w.document.close()">go</button>`,
  '/link': '<title>link</title><a id=go href=/file style="display:block;width:100px;height:50px">file</a>',
};
let server, held = [];
before(async () => {
  server = await listen((q, s) => {
    if (q.url === '/file') { s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': 'attachment; filename=file.zip', 'content-length': 2000 }); s.write(Buffer.alloc(1000)); return held.push(() => s.end(Buffer.alloc(1000))); }
    html[q.url] ? s.writeHead(200, { 'content-type': 'text/html' }).end(html[q.url]) : s.writeHead(404).end();
  });
});
after(() => server.close());
const at = (p, host = 'localhost') => `http://${host}:${server.port}${p}`;
const open = async (app, ...urls) => { for (const url of urls) { await app.send(`do new-tab ${url}`); await app.loaded(url); } };
const shown = app => app.send('usage');
const row = async (app, name) => (await shown(app)).rows.find(r => r.name === name);
const figure = text => Number(text.replace(',', '.').split(' ')[0]);
const megabytes = rows => rows.reduce((sum, r) => sum + (r.memory ? figure(r.memory) : 0), 0);
const says = (app, wanted) => until(`the window says ${wanted}`, async () => wanted.test((await shown(app)).message), 10_000);
const spent = app => usage(app.pid).procs.find(p => p.pid === app.pid).cpu_s;

test('Consumption', { concurrency: 3 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => { const app = await launch(config, at(first)); try { await app.loaded(at(first)); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('the page that uses the most memory is the first, and one that sleeps uses nothing until it wakes', '/heavy', async app => {
      await open(app, at('/a')); await app.send('do show-usage'); const [first] = (await shown(app)).rows; assert.equal(first.name, 'heavy'); assert.ok(figure(first.memory) >= 100, first.memory);
      const before = megabytes((await shown(app)).rows); await app.send('do sleep-tab 0'); await says(app, /«heavy» duerme/);
      await until('its memory is free', async () => megabytes((await shown(app)).rows) < before - 90, 10_000);
      const asleep = await row(app, 'heavy'); assert.deepEqual([asleep.detail, asleep.memory, asleep.cpu], ['Dormida', '0 MB', '0 %']); assert.match((await shown(app)).summary, /2 pestañas, 1 dormida/);
      await app.send('do select-tab 0'); await app.loaded(at('/heavy')); await until('it uses memory again', async () => figure((await row(app, 'heavy')).memory) >= 100, 10_000);
    }),
    check('a page that keeps a core busy shows it, and an idle one almost nothing', '/a', async app => {
      await open(app, at('/busy', '127.0.0.1')); await app.send('do show-usage'); assert.equal((await row(app, 'busy')).cpu, '–', 'one reading says nothing');
      await until('most of a core', async () => figure((await row(app, 'busy')).cpu) > 60, 20_000); assert.ok(figure((await row(app, 'A')).cpu) < 5);
    }),
    check('a tab with something that would be lost stays awake, and the window says why', '/input', async app => {
      await app.js('type(f, "hola"); 0'); await open(app, at('/a')); await app.send('do show-usage'); await app.send('do sleep-tab 0'); await says(app, /«input» sigue despierta: tiene texto/);
      assert.equal((await app.state()).tabs[0].asleep, false); await app.send('do sleep-tab 1'); await says(app, /«A» sigue despierta: la estás usando/);
      await assert.rejects(app.send('do sleep-tab 7'), /no such tab/); await app.send('do select-tab 0'); assert.equal(await app.js('f.value'), 'hola');
    }),
    check('a page that is stuck with typed text stays awake', '/input', async app => {
      await app.js('type(f, "hola"); setTimeout(() => { for (;;); }, 1500); 0'); await open(app, at('/a', '127.0.0.1')); await sleep(2500); await app.send('do show-usage'); await app.send('do sleep-tab 0'); await says(app, /Comprobando/); await sleep(1000);
      assert.match((await shown(app)).message, /Comprobando/); assert.equal((await app.state()).tabs[0].asleep, false);
    }),
    check('a tab of a site that stays awake sleeps when somebody asks for it', '/a', async app => {
      await app.send('do toggle-rule stays-awake'); await open(app, at('/b')); await app.send('do show-usage'); await app.send('do sleep-tab 0'); await says(app, /«A» duerme/); assert.equal((await app.state()).tabs[0].asleep, true);
    }),
    check('two tabs in one process count once, and the total is the one of the system', '/opener', async app => {
      await app.click('#go'); await until('pop-up', async () => (await app.state()).tabs[1]?.title === 'receipt'); await app.send('do show-usage');
      const { rows } = await shown(app), [opener, receipt] = ['opener', 'receipt'].map(name => rows.find(r => r.name === name));
      assert.match(opener.detail, /Incluye «receipt»/); assert.match(receipt.detail, /Se cuenta en «opener»/); assert.deepEqual([receipt.memory, receipt.cpu], ['', '']); assert.ok(figure(opener.memory) > 0);
      await until('the same as the system', async () => { const s = await shown(app), real = usage(app.pid).mb; return Math.abs(megabytes(s.rows) - real) < real * 0.05 && !s.missing; }, 10_000);
    }),
    check('the keyboard chooses a row and shows its tab, and equal titles come with their site', '/a', async app => {
      await open(app, at('/same', '127.0.0.1')); await app.send('do show-usage'); const mine = (await shown(app)).rows.filter(r => r.name === 'A').map(r => r.detail).sort();
      assert.deepEqual(mine, [`127.0.0.1:${server.port} · Al frente`, `localhost:${server.port}`]);
      for (let i = 0; i < 9 && !(await shown(app)).rows.find(r => r.chosen)?.detail.startsWith('localhost'); i++) await app.send('key down');
      assert.equal((await shown(app)).canSleep, true); await app.send('key return'); assert.equal((await app.state()).active, 0); await until('the one in front cannot sleep', async () => !(await shown(app)).canSleep, 5000);
    }),
    check('a download goes on when its tab sleeps', '/link', async app => {
      await app.click('#go'); await until('download', async () => (await app.state()).downloads[0]?.received >= 1000); await open(app, at('/a')); await app.send('do show-usage'); await app.send('do sleep-tab 0'); await says(app, /«link» duerme/);
      await sleep(500); held.splice(0).forEach(end => end()); const done = await until('the whole file', async () => (await app.state()).downloads.find(d => d.state !== 'running')); assert.equal(done.state, 'done'); assert.equal(fs.statSync(done.path).size, 2000);
    }, { profile: temporary('usage') }),
    check('a closed window costs nothing', '/a', async app => {
      const during = async () => { const start = spent(app); await sleep(5000); return spent(app) - start; };
      await sleep(3000); const before = await during(); await app.send('do show-usage'); await sleep(3000); await app.send('close-usage'); assert.deepEqual(await shown(app), { open: false });
      await sleep(1000); const later = await during(); assert.ok(later < before + 0.02, `${later} s of CPU in 5 s, and ${before} s before`);
    }),
  ]);
});
