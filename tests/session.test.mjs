// What comes back when Bruma opens again, and what must never reach the disk. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process';
import { sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs'; import { checks, files, holding } from './shared.mjs';

const SECRET = 'correct-horse-battery';
const form = action => `<form method=post action=${action}><input type=hidden name=password value=${SECRET}></form>`;
const html = {
  '/a': '<title>A</title>a', '/b': '<title>B</title>b', '/c': '<title>C</title>c',
  '/long': '<!doctype html><title>long</title><body style="height:9000px">long',
  '/buy': `<title>buy</title>${form('/bought')}`, '/login': `<title>login</title>${form('/enter')}`,
  '/framed': '<title>framed</title><iframe src=/buy></iframe>',
};
let server, web, posts = 0;
before(async () => {
  server = await listen((q, s) => {
    if (q.method === 'POST') { posts++; if (q.url === '/enter') return s.writeHead(302, { location: '/a' }).end(); }
    const body = q.url === '/bought' ? '<title>bought</title>thanks' : html[q.url]; body ? s.writeHead(200, { 'content-type': 'text/html' }).end(body) : s.writeHead(404).end();
  });
  web = await proxy((q, s) => s.setHeader('content-type', 'text/html').end(`<!doctype html><html><title>${q.headers.host}</title>`));
});
after(() => { server.close(); web.close(); });
const at = p => `http://localhost:${server.port}${p}`;

// Nothing here may touch the home folder of the person, not even by mistake.
const home = process.env.CFFIXED_USER_HOME = temporary('home');

const strip = async app => { const s = await app.state(); return s.tabs.map((t, i) => i === s.active ? `[${t.title}]` : t.asleep ? `(${t.title})` : t.title).join(' '); };
const shows = (app, wanted) => until(wanted, async () => await strip(app) === wanted).catch(async () => assert.equal(await strip(app), wanted));
const go = async (app, p) => { await app.send(`do go ${at(p)}`); await app.loaded(at(p)); };
const open = async (app, p) => { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); };
const submit = async (app, code, p) => { const sent = posts; await app.js(`${code}.forms[0].submit(); 0`); await until('form sent', () => posts > sent); await app.loaded(at(p)); };

test('Tabs that come back', { concurrency: 4 }, async t => {
  const check = checks(t);
  await Promise.all([
    check('the tabs come back in order, asleep but the one in front, with their scroll and their history', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b'); await go(app, '/long'); await open(app, '/c');
      await app.send('do select-tab 1'); await app.js('scrollTo(0, 3000); 0'); await sleep(500); await app.send('do select-tab 0'); await shows(app, '[A] long C'); await app.quit();
      app = await start(); await shows(app, '[A] (long) (C)'); assert.equal((await app.loaded(at('/a'))).address, at('/a'));
      await app.wake(1); await app.loaded(at('/long')); await until('scroll', async () => await app.js('scrollY') === '3000');
      await app.send('do back'); await app.loaded(at('/b')); await shows(app, 'A [B] (C)');
      // One that nobody visited has to last as many times as Bruma opens.
      await app.quit(); app = await start(); await shows(app, '(A) [B] (C)'); assert.equal((await app.loaded(at('/b'))).canGoForward, true);
    }),
    check('the tabs come back after Bruma dies', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b'); await sleep(7500); await app.kill();
      app = await start(); await shows(app, '(A) [B]');
    }),
    ...['quits', 'closes the last tab'].map(way => check(`a disk that takes long does not stop Bruma, and somebody who ${way} meanwhile loses nothing`, async (start, profile) => {
      // Nobody reads the other end, so what Bruma writes there waits. The second name still finds it when the first one is gone.
      const file = path.join(profile, 'session.new'), end = path.join(profile, 'end'); execFileSync('mkfifo', [file]); fs.linkSync(file, end);
      let app = await start(at('/a')), left = false; app.exited.then(() => left = true); await app.loaded(at('/a')); await sleep(7500);
      assert.equal(await Promise.race([app.js('document.title'), sleep(5000)]), 'A', 'Bruma answers during the write');
      if (way === 'quits') { await open(app, '/b'); app.quit(); } else app.send('do close-tab').catch(() => {});
      await sleep(500); assert.equal(left, false, 'the write has not ended');
      fs.rmSync(file); const reader = fs.openSync(end, fs.constants.O_RDONLY | fs.constants.O_NONBLOCK); assert.equal(await app.exited, 0); fs.closeSync(reader);
      app = await start(); await shows(app, way === 'quits' ? '(A) [B]' : '[]');
    })),
    check('a page that takes Bruma down every time does not come back in front', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b'); await app.quit();
      app = await start(); await shows(app, '(A) [B]'); await app.kill();
      app = await start(); await shows(app, '(A) (B) []'); await app.wake(1); await app.loaded(at('/b')); await app.quit();
      app = await start(); await shows(app, '(A) [B]');
    }),
    check('what a form sent never reaches the disk, and is never sent again without asking', async (start, profile) => {
      let app = await start(at('/buy')); await app.loaded(at('/buy')); await submit(app, 'document', '/bought');
      await open(app, '/buy'); await submit(app, 'document', '/bought'); await go(app, '/b');
      await open(app, '/framed'); await submit(app, 'frames[0].document', '/framed'); await sleep(500);
      await open(app, '/login'); await submit(app, 'document', '/a');
      // The form behind B has to be remembered after B sleeps and wakes.
      await until('B asleep', async () => (await app.state()).tabs[1].asleep); await app.wake(1); await app.loaded(at('/b')); assert.equal((await app.state()).canGoBack, true); await app.wake(3); await app.loaded(at('/a'));
      await sleep(7500); assert.deepEqual(holding(profile, SECRET), []); assert.equal(holding(profile, '/login').filter(f => f.endsWith('session.json')).length, 1, 'the login is in the history of its tab');
      await app.quit(); assert.deepEqual(holding(profile, SECRET), []);
      const sent = posts; app = await start(); await shows(app, '(bought) (B) (framed) [A]');
      assert.equal((await app.loaded(at('/a'))).canGoBack, true, 'a login that leads somewhere else leaves nothing to hide');
      for (const [index, p] of ['/bought', '/b', '/framed'].entries()) { await app.wake(index); await app.loaded(at(p)); }
      assert.equal(posts, sent);
      // A closed tab keeps its history in memory, so there the question is needed.
      await open(app, '/buy'); await submit(app, 'document', '/bought'); await app.send('do close-tab'); await app.send('do reopen-tab');
      assert.match((await until('question', async () => (await app.state()).dialog)).title, /Enviar el formulario otra vez/); assert.equal(posts, sent + 1);
    }, { memory: { idle_ms: 400 } }),
    check('closing the tabs one by one leaves nothing to bring back, and quitting does', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await app.quit();
      app = await start(); await shows(app, '[A]'); await app.loaded(at('/a')); await app.send('do close-tab').catch(() => {}); assert.equal(await app.exited, 0);
      app = await start(); await shows(app, '[]');
      await open(app, '/a'); await app.send('do new-tab'); await app.quit(); app = await start(); await shows(app, '[A]');
    }),
    check('a password in an address or in a field never reaches the disk', async (start, profile) => {
      const app = await start(at('/a')); await app.loaded(at('/a'));
      const url = at('/b').replace('//', `//someone:${SECRET}@`); await app.send(`do go ${url}`); await until('b', async () => await strip(app) === '[B]'); await go(app, '/c');
      await open(app, '/login'); assert.equal(await app.js(`const i = document.body.appendChild(document.createElement('input')); i.type = 'password'; i.focus(); document.execCommand('insertText', false, '${SECRET}2'); i.value`), `${SECRET}2`); await go(app, '/a');
      await sleep(7500); assert.deepEqual(holding(profile, SECRET), []); await app.send('do select-tab 0'); await app.send('do back'); await until('b', async () => await strip(app) === '[B] A');
      await app.quit(); assert.deepEqual(holding(profile, SECRET), []); assert.deepEqual(holding(profile, 'someone'), []);
      const again = await start(); await shows(again, '[B] (A)');
    }),
    check('a second Bruma leaves the tabs to the first one', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b');
      await assert.rejects(start(), /exited: 0/); assert.equal(await strip(app), 'A [B]');
      await app.quit(); app = await start(); await shows(app, '(A) [B]');
    }),
    check('what the person decided for a site comes back, in a file that only they can read', async (start, profile) => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await app.send('do toggle-rule stays-awake'); await app.quit();
      const file = path.join(profile, 'settings.json'); assert.deepEqual(JSON.parse(fs.readFileSync(file)).sites, { localhost: ['stays-awake'] }); assert.equal(fs.statSync(file).mode & 0o777, 0o600);
      app = await start(); await app.send('do select-tab 0'); await app.loaded(at('/a')); await app.send('do toggle-rule stays-awake'); await app.quit(); assert.deepEqual(JSON.parse(fs.readFileSync(file)).sites, {});
      fs.writeFileSync(file, '{"tabs"'); app = await start(); await app.quit(); assert.equal(fs.readFileSync(path.join(profile, 'settings.broken'), 'utf8'), '{"tabs"');
    }),
    check('a session that makes no sense opens an empty Bruma', async (start, profile) => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await app.quit(); const file = path.join(profile, 'session.json'), whole = fs.readFileSync(file);
      for (const broken of [whole.subarray(0, whole.length / 2), '', '{"tabs":[{}],"active":0}', '\0']) { fs.writeFileSync(file, broken); app = await start(); await shows(app, '[]'); assert.equal(fs.readFileSync(path.join(profile, 'session.broken'), 'utf8'), broken.toString()); await app.quit(); }
      // What WebKit kept is no use here, but the address still is.
      const cut = JSON.parse(whole); cut.tabs[0].state = cut.tabs[0].state.slice(0, 40); fs.writeFileSync(file, JSON.stringify(cut)); app = await start(); await app.loaded(at('/a')); await until('page', async () => await app.js('document.body.innerText') === 'a');
    }),
    check('one bad tab does not take the others with it, nor one unknown value the settings', async (start, profile) => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b'); await open(app, '/c'); await app.send('do toggle-column'); await app.send('do toggle-rule stays-awake'); await app.quit();
      const session = path.join(profile, 'session.json'), tabs = JSON.parse(fs.readFileSync(session)); delete tabs.tabs[0].url; tabs.tabs[1].zoom = 'big'; fs.writeFileSync(session, JSON.stringify(tabs));
      const settings = path.join(profile, 'settings.json'), own = JSON.parse(fs.readFileSync(settings)); own.tabs.side = 'bottom'; fs.writeFileSync(settings, JSON.stringify(own));
      app = await start(); await shows(app, '(B) [C]'); await app.send('do toggle-rule shows-ads localhost'); await app.quit(); assert.deepEqual(JSON.parse(fs.readFileSync(settings)).sites.localhost.sort(), ['shows-ads', 'stays-awake']);
    }),
    check('files that cannot be read are still there after a run', async (start, profile) => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await app.send('do toggle-rule stays-awake'); await app.quit();
      const both = ['session.json', 'settings.json'].map(name => path.join(profile, name)), before = both.map(file => fs.readFileSync(file, 'utf8')); both.forEach(file => fs.chmodSync(file, 0));
      app = await start(at('/b')); await app.loaded(at('/b')); await app.send('do toggle-rule stays-awake'); await app.quit(); both.forEach(file => fs.chmodSync(file, 0o600));
      assert.deepEqual(both.map(file => fs.readFileSync(file, 'utf8')), before); app = await start(); await shows(app, '[A]');
    }),
    check('closed tabs come back with their history, the last one first', async start => {
      const app = await start(at('/a')); await app.loaded(at('/a')); await assert.rejects(app.send('do reopen-tab'), /no closed tab/);
      await open(app, '/b'); await go(app, '/long'); await open(app, '/c'); await app.send('do new-tab');
      for (let i = 0; i < 3; i++) await app.send('do close-tab');
      await shows(app, '[A]'); await app.send('do reopen-tab'); await shows(app, 'A [long]'); await app.loaded(at('/long'));
      await app.send('do back'); await app.loaded(at('/b')); await app.send('do select-tab 0');
      await app.send('do reopen-tab'); await shows(app, 'A [C] B'); await assert.rejects(app.send('do reopen-tab'), /no closed tab/);
    }),
    check('a run without a profile leaves nothing and finds nothing', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await sleep(7500); await app.quit(); assert.deepEqual(files(home).filter(f => /session/.test(f)), []);
      app = await start(); await shows(app, '[]');
    }, { profile: undefined }),
    check('addresses open after the tabs of the last time, the first one in front', async start => {
      let app = await start(at('/a')); await app.loaded(at('/a')); await open(app, '/b'); await app.send('do select-tab 0'); await app.quit();
      app = await start(at('/c'), at('/long')); await shows(app, '(A) (B) [C] long');
    }),
    check('extensions act on the page that comes back in front, and it can be one of theirs', async (start, profile) => {
      const folder = path.join(profile, 'package'), zip = path.join(profile, 'mark.zip'); fs.mkdirSync(folder);
      for (const [name, text] of Object.entries({
        'manifest.json': JSON.stringify({ manifest_version: 3, name: 'Mark', version: '1', action: { default_popup: 'popup.html' }, content_scripts: [{ matches: ['*://*/*'], js: ['content.js'] }] }),
        'content.js': 'document.documentElement.dataset.mark = "yes"', 'popup.html': '<!doctype html>pop-up',
        'page.html': '<!doctype html><title>Mark page</title><body><script src=page.js></script>', 'page.js': 'document.body.append(chrome.runtime.getManifest().name)',
      })) fs.writeFileSync(path.join(folder, name), text);
      execFileSync('zip', ['-qr', zip, '.'], { cwd: folder });
      const mark = app => app.js('document.documentElement.dataset.mark ?? "none"');
      let app = await start('http://a.test/'); await app.loaded('http://a.test/'); await app.send(`do install-extension ${zip}`); await until('question', async () => (await app.state()).dialog); await app.send('answer Instalar'); await until('installed', async () => (await app.state()).extensions.some(e => e.on));
      await app.send(`do press-extension ${(await app.state()).extensions[0].id}`); await until('pop-up', () => app.send('popup return typeof chrome.tabs.create').then(r => r.js === 'function', () => false)); await app.send('popup chrome.tabs.create({ url: chrome.runtime.getURL("page.html") }); return 1'); await shows(app, 'a.test [Mark page]');
      await app.send('do select-tab 0'); await app.send('do new-tab http://b.test/'); await app.loaded('http://b.test/'); assert.equal(await mark(app), 'yes'); await app.quit();
      app = await start(); await shows(app, '(a.test) (Mark page) [b.test]'); await app.loaded('http://b.test/'); assert.equal(await mark(app), 'yes');
      await app.wake(0); await app.loaded('http://a.test/'); assert.equal(await mark(app), 'yes');
      // Its own pages do not even exist before it starts.
      await app.wake(1); await app.quit(); app = await start(); await shows(app, '(a.test) [Mark page] (b.test)'); await until('page', async () => await app.js('document.body.innerText') === 'Mark');
    }, { proxy: web.port, extensions: temporary('store') }),
  ]);
});
