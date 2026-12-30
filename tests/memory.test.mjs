// Tabs that go to sleep to free memory, and what must never be lost by it. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { execFileSync } from 'node:child_process'; import fs from 'node:fs';
import { launch, sleep, temporary, until, usage } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

/** One second of silence that loops, so that the check makes no noise. */
const silence = (() => { const n = 16000, b = Buffer.alloc(44 + n); b.write('RIFF', 0); b.writeUInt32LE(36 + n, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(8000, 24); b.writeUInt32LE(16000, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(n, 40); return b; })();
/** `execCommand` types like a person: the page gets a trusted input event. */
const typing = `const type = (e, text) => { e.focus(); document.execCommand('insertText', false, text); }`;
const html = {
  '/a': '<title>A</title>a', '/b': '<title>B</title>b', '/c': '<title>C</title>c', '/d': '<title>D</title>d', '/e': '<title>E</title>e',
  '/long': '<title>Long</title><p style="height:5000px">long</p>',
  '/input': `<title>input</title><input id=f><script>${typing}</script>`,
  '/textarea': `<title>textarea</title><textarea id=f></textarea><script>${typing}</script>`,
  '/editor': `<title>editor</title><div id=f contenteditable></div><script>${typing}</script>`,
  '/shadow': `<title>shadow</title><div id=host></div><script>${typing}; host.attachShadow({ mode: 'open' }).innerHTML = '<input id=f>'; f = host.shadowRoot.querySelector('input')</script>`,
  '/search': `<title>search</title><input id=f type=search><script>${typing}</script>`,
  '/login': `<title>login</title><form action=/in><input id=user name=user><input id=key name=key type=password><button id=send>x</button></form><script>${typing}</script>`, '/in?user=ana&key=secreto': '<title>in</title>',
  '/typed-frame': `<input id=f><script>f.value = 'hola'; f.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true })); onmessage = () => f.value = ''; parent.postMessage('typed', '*')</script>`,
  '/audio': '<title>audio</title><audio id=f loop src=/silence.wav></audio>',
  ...Object.fromEntries([20, 90, 160].map(mb => [`/${mb}`, `<title>${mb}</title><script>kept = new Uint8Array(${mb} << 20).fill(1)</script>`])),
  '/90-written': `<title>90 written</title><input id=f><script>${typing}; kept = new Uint8Array(90 << 20).fill(1)</script>`,
  '/form': '<title>form</title><form method=post action=/buy></form>',
  '/ads': '<title>ads</title><script src=/ad.js></script>',
};
let server, other, posts, asked, held;
const answer = (q, s) => {
  asked.push(q.url); if (q.method === 'POST') posts++;
  if (q.url === '/slow') return held.push(() => s.end('<title>slow</title>'));
  if (q.url === '/silence.wav') return s.writeHead(200, { 'content-type': 'audio/wav', 'content-length': silence.length }).end(silence);
  if (q.url === '/list.txt') return s.end('[Adblock Plus 2.0]\n/ad.js\n');
  const body = q.url === '/buy' ? '<title>bought</title>' : q.url === '/frame' ? `<title>frame</title><iframe src="http://127.0.0.1:${other.port}/typed-frame"></iframe><script>onmessage = () => document.title = 'typed'</script>` : html[q.url];
  body ? s.writeHead(200, { 'content-type': 'text/html' }).end(body) : s.writeHead(404).end();
};
before(async () => { posts = 0; asked = []; held = []; server = await listen(answer); other = await listen(answer); });
after(() => { server.close(); other.close(); });
const at = p => `http://localhost:${server.port}${p}`;
/** Another site, with a process of its own. */
const elsewhere = p => `http://127.0.0.1:${other.port}${p}`;

const strip = async app => (await app.state()).tabs.map(t => t.asleep ? `(${t.title})` : t.title).join(' ');
const shows = (app, wanted) => { let seen; return until(wanted, async () => (seen = await strip(app)) === wanted).catch(() => assert.equal(seen, wanted)); };
const pages = app => usage(app.pid).procs.filter(p => p.name.includes('WebContent')).map(p => p.pid);
const open = async (app, ...paths) => { for (const p of paths) { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); } };

const EAGER = { idle_ms: 400 };
/** Longer than the policy above needs, checks included. */
const LATER = 2000;
/** The system runs short, and one thing is enough for it. */
const warn = app => Promise.all([app.send('pressure warning'), app.send('pressure none')]);

test('Memory', { concurrency: 4 }, async t => {
  const check = (name, memory, first, body, more = {}) => t.test(name, async () => { const app = await launch({ memory, ...more }, at(first)); try { await app.loaded(at(first)); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('the tabs unused for longest go to sleep first and their processes end', { idle_ms: 4000 }, '/a', async app => {
      const first = pages(app); await open(app, '/b', '/c'); await app.send('do select-tab 0'); await sleep(3000); await open(app, '/d');
      await shows(app, 'A (B) (C) D'); await until('processes gone', () => pages(app).length <= 3);
      assert.ok(first.some(pid => pages(app).includes(pid)), 'the tab used a moment ago keeps its process');
    }),
    check('with 15 tabs open 14 sleep, and only the page in front has a process', { idle_ms: 1500 }, '/a', async app => {
      for (let i = 1; i < 15; i++) await app.send(`do new-tab ${at(`/${'abcde'[i % 5]}`)}`);
      await until('14 asleep', async () => (await app.state()).tabs.filter(tab => tab.asleep).length === 14);
      const { tabs } = await app.state(); assert.equal(tabs.length, 15); assert.equal(tabs.at(-1).asleep, false);
      // WebKit keeps one more process ready for the next page.
      await until('processes gone', () => pages(app).length <= 2);
    }),
    check('nothing sleeps before its time, unless the system runs out of memory', { idle_ms: 60_000 }, '/a', async app => {
      await open(app, '/b', '/c', '/d', '/e'); await sleep(LATER); assert.equal(await strip(app), 'A B C D E');
      await app.send('pressure critical'); assert.equal(await strip(app), '(A) (B) (C) (D) E');
    }),
    check('with little memory the heaviest sleeps first, and the others only while the system still asks', { idle_ms: 60_000 }, '/20', async app => {
      await open(app, '/160', '/90', '/b'); await warn(app); await sleep(LATER); assert.equal(await strip(app), '20 (160) 90 B');
      await warn(app); await sleep(LATER); assert.equal(await strip(app), '20 (160) (90) B');
      await app.send('pressure warning'); await shows(app, '(20) (160) (90) B');
    }),
    check('with little memory all of them sleep at once when it gets worse', { idle_ms: 60_000 }, '/a', async app => {
      await open(app, '/b', '/c', '/d'); await app.send('pressure warning'); await app.send('pressure critical'); assert.equal(await strip(app), '(A) (B) (C) D');
    }),
    check('with little memory the pages that somebody left go before any tab', { idle_ms: 60_000 }, '/a', async app => {
      const [first] = pages(app); await app.send(`do go ${elsewhere('/b')}`); await app.loaded(elsewhere('/b')); await app.send(`do new-tab ${elsewhere('/b')}`); await app.loaded(elsewhere('/b')); assert.ok(pages(app).includes(first), 'it waits for the way back');
      await warn(app); await until('process gone', () => !pages(app).includes(first)); await sleep(LATER); assert.equal(await strip(app), 'B B');
    }),
    check('with little memory a heavy tab with something to lose stays, and the next one sleeps', { idle_ms: 60_000 }, '/20', async app => {
      await open(app, '/90-written'); await app.js(`type(f, 'hola')`); await open(app, '/b'); await app.send('pressure warning');
      await shows(app, '(20) 90 written B'); await app.send('do select-tab 1'); assert.equal(await app.js('f.value'), 'hola');
    }),
    check('the person chooses the time, or that it never comes', undefined, '/a', async app => {
      await app.send('do sleep-after never'); await open(app, '/b'); await sleep(LATER); assert.equal(await strip(app), 'A B');
      await app.send('do sleep-after 1'); await shows(app, '(A) B');
    }),
    check('a window and the page that opened it stay awake while they can talk', EAGER, '/a', async app => {
      await app.send('do toggle-rule opens-windows'); await app.loaded(at('/a'));
      await app.js(`void open(${JSON.stringify(at('/b'))})`); await app.loaded(at('/b')); assert.equal(await app.js('String(opener !== null)'), 'true');
      await open(app, '/c', '/d'); await shows(app, 'A B (C) D'); await sleep(LATER); assert.equal(await strip(app), 'A B (C) D');
      await app.send('do select-tab 1'); await app.js('void (opener = null)'); await app.wake(3); await shows(app, '(A) (B) (C) D');
    }),
    check('a window that cannot talk to the page that opened it sleeps', EAGER, '/a', async app => {
      await app.send('do toggle-rule opens-windows'); await app.loaded(at('/a'));
      await app.js(`void open(${JSON.stringify(at('/b'))}, '_blank', 'noopener')`); await app.loaded(at('/b')); await open(app, '/c'); await shows(app, '(A) (B) C');
    }),
    check('a tab wakes with its address, title, scroll, zoom and history', EAGER, '/a', async app => {
      await app.send(`do go ${at('/long')}`); await app.loaded(at('/long')); await app.js('scrollTo(0, 3000)'); await app.send('do zoom-in'); await sleep(300);
      const before = await app.js('devicePixelRatio + " " + scrollY');
      await open(app, '/b'); await shows(app, '(Long) B'); assert.equal((await app.state()).tabs[0].url, at('/long'));
      await app.wake(0); const waking = (await app.state()); assert.equal(waking.tabs[0].title, 'Long'); assert.equal(waking.address, at('/long'));
      await app.loaded(at('/long')); await until('same place', async () => await app.js('devicePixelRatio + " " + scrollY') === before);
      assert.equal((await app.state()).canGoBack, true); await app.send('do back'); await app.loaded(at('/a'));
    }),
    check('the pages that somebody left end their process after a time, and going back brings them to the same place', { idle_ms: 3000 }, '/long', async app => {
      const [first] = pages(app); await app.js('scrollTo(0, 3000); kept = 1'); await sleep(300);
      await app.send(`do go ${elsewhere('/b')}`); await app.loaded(elsewhere('/b')); assert.ok(pages(app).includes(first), 'it waits for the way back');
      await app.send('do back'); await app.loaded(at('/long')); assert.equal(await app.js('typeof kept'), 'number', 'at first it comes back at once, as it was');
      await app.send('do forward'); await app.loaded(elsewhere('/b')); await until('process gone', () => !pages(app).includes(first));
      await app.send('do back'); await app.loaded(at('/long')); assert.equal(await app.js('typeof kept'), 'undefined'); await until('same place', async () => await app.js('scrollY') === '3000');
    }),
    check('a page with typed text that somebody left stays for the way back', EAGER, '/editor', async app => {
      await app.js('type(f, "hola"); 0'); await app.send(`do go ${elsewhere('/b')}`); await app.loaded(elsewhere('/b')); await sleep(LATER);
      await app.send('do back'); await app.loaded(at('/editor')); assert.equal(await app.js('f.textContent'), 'hola');
    }),
    ...['/input', '/textarea', '/editor', '/shadow'].map(path => check(`typed text keeps a tab awake: ${path}`, EAGER, path, async app => {
      const title = path.slice(1); await app.js('type(f, "hola"); 0'); await open(app, '/a', '/b'); await shows(app, `${title} (A) B`); await sleep(LATER);
      assert.equal(await strip(app), `${title} (A) B`);
      await app.send('do select-tab 0'); assert.equal(await app.js('f.value ?? f.textContent'), 'hola');
      // Sending a message leaves its box empty.
      await app.js('"value" in f ? f.value = "" : f.textContent = ""; 0'); await app.send('do select-tab 2'); await shows(app, `(${title}) (A) B`);
    })),
    check('typed text keeps a tab awake: inside a frame of another site', EAGER, '/frame', async app => {
      await until('typed', async () => await app.js('document.title') === 'typed'); await open(app, '/a', '/b'); await shows(app, 'typed (A) B'); await sleep(LATER); assert.equal(await strip(app), 'typed (A) B');
      await app.send('do select-tab 0'); await app.js('frames[0].postMessage("clear", "*"); 0'); await sleep(200); await app.wake(2); await shows(app, '(typed) (A) B');
    }),
    ...[['of the same site', at], ['of another site', elsewhere]].map(([where, to]) => check(`text on the page before one ${where} keeps the tab awake while the way back has it`, EAGER, '/input', async app => {
      const go = async p => { await app.send(`do go ${to(p)}`); await app.loaded(to(p)); };
      await app.js('type(f, "hola"); 0'); await go('/b'); await open(app, '/a'); await sleep(LATER); assert.equal(await strip(app), 'B A');
      await app.send('do select-tab 0'); await app.send('do back'); await app.loaded(at('/input')); assert.equal(await app.js('f.value'), 'hola');
      for (const p of ['/b', '/c', '/d', '/e']) await go(p); await app.wake(1); await shows(app, '(E) A');
    })),
    check('a search, a form that was sent and what WebKit empties do not keep the tab awake from an earlier page', EAGER, '/search', async app => {
      const go = async p => { await app.send(`do go ${at(p)}`); await app.loaded(at(p)); };
      await app.js('type(f, "zapatos"); 0'); await go('/login'); await app.js('type(user, "ana"); type(key, "secreto"); send.click(); 0'); await app.loaded(at('/in?user=ana&key=secreto'));
      await go('/login'); await app.js('type(key, "secreto"); 0'); await go('/b'); await open(app, '/a'); await shows(app, '(B) A');
    }),
    check('a tab that plays sound stays awake until it stops', EAGER, '/audio', async app => {
      await app.js('f.play(); 0'); await until('sound', async () => await app.js('String(f.currentTime > 0)') === 'true');
      await open(app, '/a', '/b'); await shows(app, 'audio (A) B'); await sleep(LATER); assert.equal(await strip(app), 'audio (A) B');
      await app.send('do select-tab 0'); await app.js('f.pause(); 0'); await app.wake(2); await shows(app, '(audio) (A) B');
    }),
    ...['video', 'audio'].map(kind => check(`a tab that uses the ${kind === 'video' ? 'camera' : 'microphone'} stays awake until it stops`, EAGER, '/a', async app => {
      await app.js(`navigator.mediaDevices.getUserMedia({ ${kind}: true }).then(s => { stream = s; document.title = 'call' }, e => document.title = e.name); 0`);
      await until('call', async () => await app.js('document.title') === 'call'); await open(app, '/b', '/c'); await shows(app, 'call (B) C'); await sleep(LATER); assert.equal(await strip(app), 'call (B) C');
      await app.send('do select-tab 0'); await app.js('stream.getTracks().forEach(track => track.stop()); 0'); await app.wake(2); await shows(app, '(call) (B) C');
    })),
    check('a tab with sound that nobody started, or without volume, goes to sleep', EAGER, '/audio', async app => {
      await open(app, '/a', '/b'); await shows(app, '(audio) (A) B');
      await app.wake(0); await app.loaded(at('/audio')); await app.js('f.muted = true; f.play(); 0'); await until('it plays', async () => await app.js('String(f.currentTime > 0)') === 'true'); await app.wake(2); await shows(app, '(audio) (A) B');
    }),
    check('a tab that plays something that is not in the page stays awake', EAGER, '/audio', async app => {
      await app.js('f.play().then(() => { f.pause(); music = new Audio(f.src); music.loop = true; music.play(); }); 0'); await until('sound', async () => await app.js('String(globalThis.music?.currentTime > 0)') === 'true');
      await open(app, '/a', '/b'); await shows(app, 'audio (A) B'); await sleep(LATER); assert.equal(await strip(app), 'audio (A) B');
    }),
    check('a tab that is still loading stays awake', EAGER, '/a', async app => {
      await app.send(`do new-tab ${at('/slow')}`); await until('request', () => held.length); await open(app, '/b'); await sleep(LATER);
      assert.deepEqual((await app.state()).tabs.map(t => t.asleep), [true, false, false]); held.splice(0).forEach(go => go()); await shows(app, '(A) (slow) B');
    }),
    check('a form that was sent is never sent again by itself', EAGER, '/form', async app => {
      await app.js('document.forms[0].submit()'); await app.loaded(at('/buy')); assert.equal(posts, 1);
      await open(app, '/a', '/b'); await shows(app, 'bought (A) B'); await sleep(LATER); assert.equal(await strip(app), 'bought (A) B');
      await app.send('do select-tab 0'); await app.send('do reload'); await until('question', async () => (await app.state()).dialog); assert.equal(posts, 1, 'reload asks first');
      execFileSync('kill', ['-9', ...pages(app).map(String)]); await sleep(1500); assert.equal(posts, 1, 'a crash does not send it either');
    }),
    check('a hidden tab whose process dies waits asleep', { idle_ms: 60_000 }, '/c', async app => {
      await open(app, '/d'); execFileSync('kill', ['-9', ...pages(app).map(String)]); await shows(app, '(C) D');
      await app.wake(0); await until('page alive', () => Promise.race([app.js('document.body.innerText').then(x => x === 'c', () => false), sleep(1000)]));
    }),
    check('closing the tab in front leaves its neighbour asleep until somebody wakes it', EAGER, '/a', async app => {
      await open(app, '/b'); await shows(app, '(A) B'); await app.send('do close-tab'); await sleep(500); assert.equal(await strip(app), '(A)'); await app.wake(0); await app.loaded(at('/a')); assert.equal(await strip(app), 'A'); assert.equal(await app.js('document.body.innerText'), 'a');
    }),
    t.test('blocking still works in a tab that wakes', async () => {
      const store = temporary('test'), app = await launch({ memory: EAGER, blocking: { store, lists: [at('/list.txt')] } });
      try {
        await app.blocking('on'); await app.send(`do go ${at('/ads')}`); await app.loaded(at('/ads')); await open(app, '/a'); await shows(app, '(ads) A');
        await app.wake(0); await app.loaded(at('/ads')); await sleep(300); assert.ok(!asked.includes('/ad.js')); assert.equal((await app.state()).blocking, 'on');
      } finally { await app.kill(); fs.rmSync(store, { recursive: true, force: true }); }
    }),
  ]);
});
