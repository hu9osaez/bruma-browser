// Corners of sleeping tabs where something could be lost without a sound. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { execFileSync } from 'node:child_process';
import { launch, sleep, until, usage } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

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
      await app.send('do select-tab 0'); await app.send('do toggle-rule stays-awake'); await app.send('do select-tab 1'); await until('sleep', async () => await strip(app) === '(A) form');
    }),
    check('a tab with the inspector open stays, and the inspector takes room from its page only', '/a', async app => {
      const height = async () => +await app.js('innerHeight'), whole = await height(); await app.send('do toggle-inspector'); await until('the inspector', async () => await height() < whole);
      await app.send(`do new-tab ${at('/form')}`); await app.loaded(at('/form')); assert.equal(await height(), whole); await sleep(LATER); assert.equal(await strip(app), 'A form');
      await app.send('do select-tab 0'); await until('the inspector', async () => await height() < whole); await app.send('do toggle-inspector'); await until('all the room', async () => await height() === whole);
      await app.send('do select-tab 1'); await until('sleep', async () => await strip(app) === '(A) form');
    }),
    check('the answer to a form that crashed says why it is not there', '/form', async app => {
      await app.js('document.forms[0].submit()'); await app.loaded(at('/buy')); const sent = posts;
      execFileSync('kill', ['-9', ...usage(app.pid).procs.filter(p => p.name.includes('WebContent')).map(p => String(p.pid))]); await sleep(1500);
      // Leaving the tab refuses the question.
      await openA(app); await app.send('do select-tab 0'); await until('reason', async () => (await app.js('document.body?.innerText ?? ""')).includes('no se volvió a enviar')); assert.equal(posts, sent);
    }),
    check('a page that failed wakes with its address in the bar', '/a', async app => {
      const url = `http://localhost:${dead.port}/x`; await app.send(`do go ${url}`); await until('error page', async () => await strip(app) === 'No se puede abrir la página');
      await openA(app); await until('asleep', async () => await strip(app) === '(No se puede abrir la página) A'); await app.send('do select-tab 0'); assert.equal((await app.state()).address, url);
    }),
  ]);
});
