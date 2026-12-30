// Hidden pages that WebKit stops without unloading them, and the ones that have to go on. Needs bench/setup.sh and bundle.sh.
// Every page asks the server for something four times a second, so the server knows which ones run.
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { launch, sleep, until } from '../bench/app.mjs'; import { proxy } from '../bench/server.mjs';

/** Half a second without sound, that loops. */
const silence = (() => { const n = 8000, b = Buffer.alloc(44 + n, 128); b.write('RIFF', 0); b.writeUInt32LE(36 + n, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(16000, 24); b.writeUInt32LE(16000, 28); b.writeUInt16LE(1, 32); b.writeUInt16LE(8, 34); b.write('data', 36); b.writeUInt32LE(n, 40); return b; })();
const scripts = {
  chat: `let n = 0; setTimeout(() => setInterval(() => document.title = 'chat ' + ++n, 500), 5500)`,
  opener: `onmessage = e => { document.title = 'got ' + e.data; e.source.postMessage('welcome', '*') }`,
  login: `onmessage = e => document.title = e.data; setTimeout(() => opener.postMessage('token', '*'), 6000)`,
};
let web, beats, sent, got;
before(async () => {
  beats = {}; got = {}; sent = new Set();
  web = await proxy((q, s) => {
    const { host } = q.headers, { pathname } = new URL(q.url, 'http://x'), name = pathname.slice(1);
    if (name === 'beat') { (beats[host] ??= []).push(Date.now()); return s.writeHead(204).end(); }
    if (name === 'silence.wav') return s.writeHead(200, { 'content-type': 'audio/wav', 'content-length': silence.length }).end(silence);
    if (name === 'upload') { q.on('data', part => { got[host] = (got[host] ?? 0) + part.length; q.pause(); setTimeout(() => q.resume(), 40); }); return q.on('end', () => s.end('ok')); }
    if (name === 'stream') { let n = 0; const timer = setInterval(() => { s.write('x'); if (++n === 12) { clearInterval(timer); s.end(); } }, 500); return; }
    if (name === 'sent') { sent.add(host); return s.writeHead(204).end(); }
    const answer = () => s.writeHead(200, { 'content-type': 'text/html' }).end(`<title>${name}</title><input id=f><a id=open href="http://login-${host}/login" target=_blank rel=opener>x</a><script>setInterval(() => fetch('/beat'), 250); ${scripts[name] ?? ''}</script>`);
    if (name === 'slow') setTimeout(answer, 6000); else answer();
  });
});
after(() => web.close());
const runs = host => (beats[host] ?? []).some(time => time > Date.now() - 2000);
const stops = host => until(`${host} stops`, () => beats[host] && !runs(host));
/** Longer than any hidden page needs to stop here. */
const LATER = 9000;
const open = async (app, url) => { await app.send(`do new-tab ${url}`); await app.loaded(url); };

test('Suspended tabs', { concurrency: 4 }, async t => {
  // A site for each test, because the beats are counted by site.
  const check = (name, first, body, more) => t.test(name, async () => { const app = await launch({ proxy: web.port, suspends_s: 1, ...more }, first); try { await app.loaded(first); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('a tab behind stops, and goes on where it was', 'http://plain.test/a', async app => {
      await app.js(`kept = 7; f.focus(); document.execCommand('insertText', false, 'hola'); 0`);
      await open(app, 'http://over-plain.test/b'); await stops('plain.test'); await sleep(2000); assert.equal(runs('plain.test'), false);
      await app.send('do select-tab 0'); assert.equal(await app.js('kept + f.value'), '7hola'); await until('it runs again', () => runs('plain.test'));
      assert.equal((await app.state()).tabs[0].asleep, false);
    }),
    check('it also stops after it was reloaded, and after somebody goes back to it', 'http://again.test/a', async app => {
      await app.send('do reload'); await sleep(1500); await open(app, 'http://over-again.test/b'); await stops('again.test');
      await app.send('do select-tab 0'); await app.send('do go http://next-again.test/c'); await app.loaded('http://next-again.test/c'); await app.send('do back'); await app.loaded('http://again.test/a'); await sleep(500);
      await until('it runs', () => runs('again.test')); await app.send('do select-tab 1'); await stops('again.test');
    }),
    check('the tab in front runs, though nobody sees the window', 'http://front.test/a', async app => {
      await app.send('hide-app'); await until('hidden', async () => await app.js('document.visibilityState') === 'hidden');
      await sleep(2 * LATER); assert.ok(runs('front.test')); await app.send('do reload'); await sleep(LATER); assert.ok(runs('front.test'));
    }),
    check('a site that stays awake runs behind, until the person changes that', 'http://awake.test/a', async app => {
      await app.send('do toggle-rule stays-awake'); await open(app, 'http://over-awake.test/b'); await sleep(LATER); assert.ok(runs('awake.test'));
      await app.send('do select-tab 0'); await app.send('do toggle-rule stays-awake'); await app.send('do select-tab 1'); await stops('awake.test');
      await app.send('do toggle-rule stays-awake awake.test'); await until('it runs', () => runs('awake.test'));
    }),
    check('nothing stops for a person who wants no tab to sleep', 'http://never.test/a', async app => {
      await app.send('do sleep-after never'); await open(app, 'http://over-never.test/b'); await sleep(LATER); assert.ok(runs('never.test'));
      await app.send('do sleep-after 300'); await stops('never.test');
    }),
    check('sound goes on', 'http://sound.test/a', async app => {
      await app.js(`a = new Audio('/silence.wav'); a.loop = true; a.play(); 0`); await sleep(500); await open(app, 'http://over-sound.test/b'); await sleep(LATER); assert.ok(runs('sound.test'));
    }),
    check('a page that counts messages in its title goes on', 'http://chat.test/chat', async app => {
      await sleep(7000); await open(app, 'http://over-chat.test/b'); await sleep(LATER); assert.ok(runs('chat.test'));
    }),
    check('a page that opens behind arrives whole', 'http://over-slow.test/a', async app => {
      await app.send('do new-tab http://slow.test/slow'); await app.send('do select-tab 0');
      await until('it arrived', async () => (await app.state()).tabs[1].title === 'slow'); await stops('slow.test');
    }),
    ...['drop', 'paste'].map(kind => check(`a file that comes with a ${kind} arrives whole, though its page sends it piece by piece`, `http://${kind}.test/a`, async app => {
      await app.js(`addEventListener('${kind}', async () => { for (let n = 0; n < 12; n++) { await fetch('/upload', { method: 'POST', body: new Uint8Array(1e6) }); await new Promise(done => setTimeout(done, 300)); } fetch('/sent'); });
        const files = new DataTransfer(); files.items.add(new File(['x'], 'x.txt')); document.body.dispatchEvent(${kind === 'drop' ? `new DragEvent('drop', { bubbles: true, dataTransfer: files })` : `new ClipboardEvent('paste', { bubbles: true, clipboardData: files })`}); 0`.replaceAll('\n', ' '));
      await open(app, `http://over-${kind}.test/b`); await until('all of it', () => sent.has(`${kind}.test`)); assert.equal(got[`${kind}.test`], 12e6);
      await app.send('do select-tab 0'); await app.send('do reload'); await sleep(1500); await app.send('do select-tab 1'); await stops(`${kind}.test`);
    })),
    check('a tab with a file does not sleep, also when somebody goes back to it, until it goes somewhere else', 'http://keeps.test/a', async app => {
      await app.js(`const files = new DataTransfer(); files.items.add(new File(['x'], 'x.txt')); document.body.dispatchEvent(new DragEvent('drop', { bubbles: true, dataTransfer: files })); kept = 1; 0`);
      await app.send('do go http://next-keeps.test/c'); await app.loaded('http://next-keeps.test/c'); await app.send('do back'); await app.loaded('http://keeps.test/a'); await sleep(500); assert.equal(await app.js('String(kept)'), '1');
      await open(app, 'http://over-keeps.test/b'); await sleep(LATER); assert.ok(runs('keeps.test')); assert.equal((await app.state()).tabs[0].asleep, false);
      await app.send('do select-tab 0'); await app.send('do reload'); await sleep(1500); await app.send('do select-tab 1'); await until('it sleeps', async () => (await app.state()).tabs[0].asleep);
    }, { memory: { idle_ms: 4000 } }),
    check('an answer that comes in pieces is whole when the person is back', 'http://pieces.test/a', async app => {
      await app.js(`got = ''; fetch('/stream').then(async r => { const parts = r.body.getReader(); for (let p; !(p = await parts.read()).done;) got += new TextDecoder().decode(p.value); }); 0`);
      await open(app, 'http://over-pieces.test/b'); await stops('pieces.test'); await sleep(5000); await app.send('do select-tab 0'); await until('all of it', async () => await app.js('got.length + ""') === '12');
    }),
    check('a page and the window that it opened to sign in still talk', 'http://account.test/opener', async app => {
      await app.send('do toggle-rule opens-windows'); await sleep(1000); await app.click('#open');
      await until('both heard', async () => { const titles = (await app.state()).tabs.map(tab => tab.title); return titles[0] === 'got token' && titles[1] === 'welcome'; });
    }),
    check('a tab that stopped can still sleep, but not with something written', 'http://sleeps.test/a', async app => {
      await open(app, 'http://writes.test/b'); await app.js(`f.focus(); document.execCommand('insertText', false, 'hola'); 0`); await open(app, 'http://over-sleeps.test/c');
      await stops('sleeps.test'); await stops('writes.test'); assert.ok((await app.state()).tabs.every(tab => !tab.asleep), 'they stop before any sleeps');
      await until('the first one sleeps', async () => (await app.state()).tabs[0].asleep); await sleep(3000); assert.equal((await app.state()).tabs[1].asleep, false);
      await app.send('do select-tab 1'); assert.equal(await app.js('f.value'), 'hola');
    }, { memory: { idle_ms: 15_000 } }),
  ]);
});

test('A call goes on behind', async () => {
  // Only a site that is secure or local gets a camera, and the simulated one is of WebKit.
  const { listen } = await import('../bench/server.mjs'); let last = 0;
  const local = await listen((q, s) => { if (q.url === '/beat') last = Date.now(); s.writeHead(200, { 'content-type': 'text/html' }).end(`<title>call</title><script>if (location.pathname === '/call') setInterval(() => fetch('/beat'), 250)</script>`); });
  const at = path => `http://localhost:${local.port}${path}`, app = await launch({ suspends_s: 1 }, at('/call'));
  try {
    await app.loaded(at('/call')); await app.js('navigator.mediaDevices.getUserMedia({ audio: true }).then(s => { stream = s; document.title = "on" }); 0'); await until('the call', async () => (await app.state()).tabs[0].title === 'on');
    await open(app, at('/other')); await sleep(LATER); assert.ok(last > Date.now() - 2000);
  } finally { await app.kill(); local.close(); }
});
