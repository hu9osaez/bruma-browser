// What a hostile or odd page can do to a person. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import https from 'node:https'; import path from 'node:path'; import { execFileSync } from 'node:child_process'; import { once } from 'node:events';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

const big = 'style="display:block;width:300px;height:100px"', script = code => `<script>${code}</script>`;
const page = (title, code, body = '') => `<!doctype html><title>${title}</title><button id=go ${big}>go</button>${body}${script(`const go = document.getElementById('go'); ${code}`)}`;
const pages = {
  '/b': '<title>B</title>b',
  '/again': `<title>P</title><a id=go href=/b ${big}>x</a>${script(`const go = document.getElementById('go'); go.onclick = e => { if (e.isTrusted) for (let i = 0; i < 8; i++) go.dispatchEvent(new MouseEvent('click', e)) }`)}`,
  '/flood': page('P', `go.onclick = () => { for (let i = 0; i < 8; i++) window.open('/b?' + i) }`),
  '/late': page('P', `go.onclick = () => { const q = new XMLHttpRequest; q.open('POST', '/slow'); q.onload = () => window.open('/b'); q.send('x') }`),
  '/alone': page('P', `const all = () => { for (let i = 0; i < 6; i++) window.open('/b?' + i) }; onload = () => setTimeout(all, 50); go.onclick = () => setTimeout(all, 50)`),
  '/apps': page('P', `let n = 0; setInterval(() => location = 'bruma-nobody://' + n++, 200)`),
  // Like the pages of a call, it asks once it has loaded.
  '/launch': page('L', `setTimeout(() => location = 'bruma-nobody://typed', 1500)`),
  '/confirm': page('P', `window.ask = () => setTimeout(() => document.title = 'got ' + confirm('¿Seguro?'), 500)`),
  '/names': page('P', '', Array.from({ length: 7 }, (_, i) => `<iframe src=/locked/${i}></iframe>`).join('')),
  '/loop': page('P', `window.ask = () => setTimeout(() => { let n = 0; while (n < 9) { document.title = 'n' + ++n; alert(n) } document.title = 'free' }, 50)`),
  '/frame': page('P', '', `<iframe sandbox="allow-scripts allow-modals" srcdoc="<script>setTimeout(() => alert('Tu clave'), 100)</script>"></iframe>`),
};
let server, router, at, home;
before(async () => {
  server = await listen((q, s) => {
    const url = q.url.split('?')[0], html = { 'content-type': 'text/html' };
    if (url === '/slow') return setTimeout(() => s.end('{}'), 1500);
    if (url.startsWith('/locked/')) { return s.writeHead(401, { ...html, 'www-authenticate': `Basic realm="${url}"` }).end("out"); }
    pages[url] ? s.writeHead(200, html).end(pages[url]) : s.writeHead(404).end();
  });
  at = p => `http://localhost:${server.port}${p}`;
  const folder = temporary('certificate'), [key, cert] = ['key.pem', 'cert.pem'].map(name => path.join(folder, name));
  execFileSync('/usr/bin/openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', key, '-out', cert, '-days', '300', '-subj', '/CN=localhost', '-addext', 'subjectAltName=DNS:localhost'], { stdio: 'ignore' });
  router = https.createServer({ key: fs.readFileSync(key), cert: fs.readFileSync(cert) }, (q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end('<title>Router</title><img src=/x>')).listen(0, 'localhost'); await once(router, 'listening');
  home = `https://localhost:${router.address().port}/`;
  pages['/opener'] = page('P', `let w; go.onclick = () => { w = window.open('${home}'); setInterval(() => w.location = 'bruma-certificate:', 200) }`);
});
after(() => { server.close(); router.closeAllConnections(); router.close(); });

const titles = async app => (await app.state()).tabs.map(t => t.title).join();
const shows = (app, wanted) => until(wanted, async () => await titles(app) === wanted).catch(async () => assert.equal(await titles(app), wanted));
const asked = app => until('question', async () => (await app.state()).dialog);
const ask = app => app.js('ask(); 0');
const open = async (app, p) => { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); };

test('Traps', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => { const app = await launch(config, at(first)); try { await app.loaded(at(first)); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('a command-click opens one tab, whatever the page does with it', '/again', async app => {
      await app.click('#go', 'command'); await sleep(1500); assert.equal(await titles(app), 'P,B');
    }),
    check('a click opens one window, and the rest wait in a notice', '/flood', async app => {
      await app.click('#go'); await sleep(1500); assert.equal(await titles(app), 'P,B');
      await app.send('do select-tab 0'); const { notice } = await app.state(); assert.equal(notice.title, '7 ventanas bloqueadas'); assert.equal(notice.offers.length, 6);
    }),
    check('a window that follows a click after a request opens', '/late', async app => { await app.click('#go'); await shows(app, 'P,B'); assert.equal((await app.state()).notice, null); }),
    check('a page that opens windows alone needs permission, which has a limit and an end', '/alone', async app => {
      const { notice } = await until('notice', async () => { const s = await app.state(); return s.notice?.title === '6 ventanas bloqueadas' && s; }); assert.equal(await titles(app), 'P');
      assert.deepEqual([notice.offers[0], notice.offers.at(-1)], [`Abrir localhost:${server.port}/b?1`, 'Permitir siempre en localhost']);
      await app.send('do open-blocked 0'); await shows(app, 'P,B'); await app.send('do close-tab'); assert.equal((await app.state()).notice.title, '5 ventanas bloqueadas');
      await app.send('do allow-windows'); await shows(app, 'P,B'); await app.send('do close-tab'); assert.equal((await app.state()).notice, null);
      // Each one goes in front of the page, which stops there.
      await app.send('do reload'); await shows(app, 'P,B'); for (const wanted of ['P,B,B', 'P,B,B,B', 'P,B,B,B,B']) { await app.send('do select-tab 0'); await app.send('do reload'); await shows(app, wanted); }
      await app.send('do select-tab 0'); await app.send('do reload'); await until('limit', async () => (await app.state()).notice); assert.equal(await titles(app), 'P,B,B,B,B');
      for (let i = 0; i < 4; i++) { await app.send('do select-tab 1'); await app.send('do close-tab'); } await app.send('do toggle-rule opens-windows'); await app.send('do reload'); await until('blocked again', async () => (await app.state()).notice?.title === '6 ventanas bloqueadas'); assert.equal(await titles(app), 'P');
    }),
    check('a page asks for another app once for each thing that a person does', '/apps', async app => {
      const asks = async () => { await asked(app); await app.send('answer Aceptar'); await sleep(1500); assert.equal((await app.state()).dialog, null); };
      await asks(); await app.click('#go'); await asks(); await app.send(`do go ${at('/launch')}`); assert.equal((await asked(app)).detail, 'bruma-nobody://typed');
    }),
    check('the question of a tab behind waits for the person, awake and with a mark', '/confirm', async app => {
      await ask(app); await open(app, '/b'); await until('mark', async () => (await app.state()).tabs[0].asks); await sleep(4000);
      let s = await app.state(); assert.equal(s.dialog, null); assert.equal(s.tabs[0].asleep, false); assert.equal(await titles(app), 'P,B');
      await app.send('do select-tab 0'); assert.match((await asked(app)).detail, /Seguro/); assert.equal((await app.state()).tabs[0].asks, false);
      await app.send('answer Aceptar'); await shows(app, 'got true,B');
    }, { memory: { awake: 1, idle_ms: 1500 } }),
    check('closing a tab that waits, or Bruma, is a no', '/confirm', async app => {
      await ask(app); await open(app, '/b'); await until('mark', async () => (await app.state()).tabs[0].asks); await open(app, '/confirm'); await ask(app); await app.send('do select-tab 1'); await until('mark', async () => (await app.state()).tabs[2].asks);
      await app.send('do select-tab 0'); await asked(app); await app.send('do close-tab'); await until('closed', async () => (await app.state()).tabs.length === 2); assert.equal((await app.state()).dialog, null); await app.quit(); assert.equal(await app.exited, 0);
    }),
    check('five questions of a tab wait, and no more', '/b', async app => {
      await app.send(`open ${at('/names')}`); await app.send('do select-tab 0'); await until('mark', async () => (await app.state()).tabs[1].asks); await sleep(1500); await app.send('do select-tab 1');
      let seen = 0; for (; seen < 9; seen++) { const dialog = await until('question', async () => (await app.state()).dialog, 2500).catch(() => null); if (!dialog) break; await app.send('answer Cancelar'); await sleep(100); } assert.equal(seen, 5);
    }),
    check('the person can stop a page that does not stop asking', '/loop', async app => {
      await ask(app); assert.deepEqual((await asked(app)).buttons, ['Aceptar']); await app.send('answer Aceptar'); await until('second', async () => (await app.state()).dialog?.detail === '2');
      assert.deepEqual((await app.state()).dialog.buttons, ['Aceptar', 'No mostrar más']); await app.send('answer No mostrar más'); await shows(app, 'free'); assert.equal((await app.state()).covered, false);
    }),
    check('what was meant for the page does not answer a question that just came', '/confirm', async app => {
      await ask(app); await until('sheet', async () => (await app.state()).covered); await assert.rejects(app.send('answer Aceptar'), /no such button/); await asked(app); await app.send('answer Aceptar'); await shows(app, 'got true');
    }),
    check('a frame without an origin does not speak for the page around it', '/frame', async app => assert.equal((await asked(app)).title, `Un contenido incrustado en localhost:${server.port} dice:`)),
    check('a server with its own certificate opens when the person says so, and only for this run', '/b', async app => {
      await app.send(`do go ${home}`); const error = () => until('error page', async () => /certificado/.test(await app.js('document.body?.innerText ?? ""'))); await error(); assert.equal((await app.state()).unsafe, false);
      await app.click('button:last-of-type'); await shows(app, 'Router'); assert.equal((await app.state()).unsafe, true); await app.send('do reload'); await app.loaded(home); assert.equal(await titles(app), 'Router');
      await app.send(`do go ${at('/b')}`); await app.loaded(at('/b')); assert.equal((await app.state()).unsafe, false);
      const other = await launch({}, home); try { await until('error page', async () => /certificado/.test(await other.js('document.body?.innerText ?? ""'))); } finally { await other.kill(); }
    }),
    check('another page cannot let in a server for the person', '/opener', async app => {
      await app.click('#go'); await until('error page', async () => /certificado/.test(await app.js('document.body?.innerText ?? ""'))); await sleep(1500); assert.notEqual(await titles(app), 'P,Router'); assert.equal((await app.state()).unsafe, false);
    }),
  ]);
});
