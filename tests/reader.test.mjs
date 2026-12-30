// The reading mode: what a person sees, what comes back, and what a hostile page cannot do. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until, usage } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

const prose = (n, word = 'palabra') => Array.from({ length: n }, (_, i) => `<p>Párrafo ${i} del artículo, con ${`${word} y más ${word}, `.repeat(12)}y su final.</p>`).join('');
const article = body => `<!DOCTYPE html><html lang=es><meta charset=utf-8><title>Un artículo</title><nav><a href=/a>Portada</a></nav><article>${body}</article>`;
const html = {
  '/short': '<title>short</title><p>Poca cosa.</p><button id=b>b</button>',
  '/outside-prose': `<title>Reader scope</title><div class=content><article><h2>Selected article</h2>${prose(9, 'inside-marker')}</article>${prose(22, 'outside-marker')}</div>`,
  '/no-article': `<title>No article</title><main>${prose(12, 'no-article-marker')}</main>`,
  '/competing-articles': `<title>Multiple articles</title><section><article>${prose(22, 'related-marker')}</article></section><main><article><h2>Primary article</h2>${prose(9, 'primary-marker')}<section><article>${prose(9, 'nested-marker')}</article></section></article></main>`,
  '/equal-articles': `<title>Equal articles</title><main><article>${prose(9, 'alpha')}</article><article>${prose(9, 'bravo')}</article></main>`,
  '/long': article(`<h1>Un artículo</h1><p class=byline rel=author>Ana Pérez</p><time datetime=2026-12-24T10:00:00Z>ayer</time>${prose(6)}
    <h2>Segunda parte</h2><ul><li>uno</li></ul><table><tr><th>a</th><td>b</td></tr></table><pre><code>let a = 1;\nlet b;</code></pre><blockquote>una cita</blockquote>
    <p>Con <a id=out href=/other>otro sitio</a> y una <a id=note href="#nota">nota</a>.</p><img src=/a.png width=30 height=30>${prose(20)}<p id=nota>La nota del final.</p>
    <style>.wall { display: none }</style><p class=wall>Esto es solo para suscriptores, y la página lo tiene escondido.</p>`) + '<aside><input id=f></aside>',
  '/component': article(`<h1>Con componentes</h1>${prose(8)}<my-code><b slot=name>Ejemplo</b><i>sin sitio</i></my-code>`) + `<script>globalThis.made = 0; customElements.define('my-code', class extends HTMLElement { constructor() { super(); made++;
    this.attachShadow({ mode: 'open' }).innerHTML = '<style>.wall { display: none }</style><p><slot name=name></slot></p><pre>let dentro = 1;</pre><p class=wall>Solo para suscriptores</p>'; } });</script>`,
  '/other': article(`<h1>Otro</h1>${prose(8)}`),
  '/app': `<title>app</title><main id=m></main><script>const show = (path, title, body) => { history.pushState(0, '', path); m.innerHTML = body; document.title = title; }</script>`,
  '/busy': article(prose(8)) + `<script>globalThis.turns = 0; const spin = () => { turns++; const end = performance.now() + 8; while (performance.now() < end); }; setInterval(spin, 10); const paint = () => { spin(); requestAnimationFrame(paint); }; paint()</script>`,
  // A second of silence, over and over.
  '/video': article(prose(8)) + `<video id=v muted loop playsinline></video><script>const n = 8000, wav = new DataView(new ArrayBuffer(44 + n)); [...'RIFF    WAVEfmt '].forEach((c, i) => wav.setUint8(i, c.charCodeAt())); wav.setUint32(4, 36 + n, true); wav.setUint32(16, 16, true); wav.setUint16(20, 1, true); wav.setUint16(22, 1, true); wav.setUint32(24, 8000, true); wav.setUint32(28, 8000, true); wav.setUint16(32, 1, true); wav.setUint16(34, 8, true); [...'data'].forEach((c, i) => wav.setUint8(36 + i, c.charCodeAt())); wav.setUint32(40, n, true); for (let i = 0; i < n; i++) wav.setUint8(44 + i, 128); v.src = URL.createObjectURL(new Blob([wav], { type: 'audio/wav' })); v.play()</script>`,
  '/hostile': `<!DOCTYPE html><title>Hostil</title><style>article { }</style><form action=/stolen name=body><input name=childNodes><input name=firstChild><input name=attributes><input name=getAttribute><article id=article><h1>Hostil</h1>${prose(6)}
    <p id=bad onclick="fetch('/ran?click')" style="position:fixed;inset:0;z-index:9;background:red">Un <a id=js href="javascript:fetch('/ran?link')">enlace malo</a>, <a id=data href="data:text/html,<script>1</script>">otro</a> y <a href=" java&#10;script:fetch('/ran?tab')">otro más</a>.</p>
    <p><img src="/none.png" onerror="fetch('/ran?image')">&lt;script&gt;fetch('/ran?text')&lt;/script&gt;<svg onload="fetch('/ran?svg')"><script>0</script></svg></p>
    <p>Un formulario: <input type=password name=p><button formaction=/stolen>Entrar</button></p><math><mtext><style><img src=x onerror="fetch('/ran?math')"></style></mtext></math>
    <iframe src=/frame></iframe><object data=/frame></object><link rel=stylesheet href=/cover.css><meta http-equiv=refresh content="60;url=/stolen">${prose(4)}</article></form>`,
};
// Text right in a section, with a line break before its only block, and what the page says of itself for machines.
html['/intro'] = article(`<h1>Con entradilla</h1><section>Entradilla suelta del artículo.\n<div>${prose(8)}</div></section>`);
const said = (type, n) => ({ '@type': type, headline: `Titular ${n} de los datos`, author: { name: `Autora ${n}` }, datePublished: '2026-12-24T10:00:00Z' });
const saying = (...all) => article(`<h1>Con datos</h1>${prose(8)}`).replace('<nav>', `${all.map(one => `<script type=application/ld+json>${JSON.stringify(one)}</script>`).join('')}<nav>`);
const context = { '@context': 'https://schema.org' }, list = ['Article', 'BlogPosting'];
Object.assign(html, {
  '/list': saying({ ...context, ...said(list, 1) }), '/list-in-array': saying([{ ...context, ...said(list, 1) }]), '/list-in-graph': saying({ ...context, '@graph': [{ '@type': ['WebPage'] }, said(list, 1)] }),
  '/made-up': saying({ ...context, ...said('ArticleArchive', 0) }, { ...context, ...said('NewsArticle', 1) }), '/type-with-address': saying({ ...context, ...said('https://schema.org/NewsArticle', 1) }),
});
// Two images that the policy of the page lets in or not, one that comes later, and more text than anybody reads.
html['/pictures'] = article(`<h1>Fotos</h1>${prose(6)}<figure><img src=/a.png></figure>${prose(3)}<figure><img src="http://127.0.0.1:PORT/tracker.png"></figure>${prose(3)}<figure><img loading=lazy src=/a.png?late></figure>${prose(40)}`);
html['/endless'] = article(`<h1>Sin fin</h1>${prose(6)}<p id=endless></p><p>El final</p>`) + '<script>endless.textContent = "x".repeat(17e6)</script>';
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAD0lEQVR4nGNowAEYhpYEAILzYAGc7g8kAAAAAElFTkSuQmCC', 'base64');
let server, asked = [];
before(async () => { server = await listen((q, s) => { asked.push(q.url); const name = q.url.split('?')[0], body = html[name]?.replace('PORT', server.port); name === '/a.png' ? s.writeHead(200, { 'content-type': 'image/png' }).end(PNG) : body ? s.writeHead(200, { 'content-type': 'text/html; charset=utf-8', ...(name === '/pictures' && { 'content-security-policy': "img-src 'self'" }) }).end(body) : s.writeHead(404).end(); }); });
after(() => server.close());
const at = p => `http://localhost:${server.port}${p}`;
const times = p => asked.filter(url => url === p).length;

test('Reading mode', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => { const app = await launch(config, at(first)); try { await app.loaded(at(first)); await body(app, code => app.send(`reader ${code}`).then(r => r.js)); } finally { await app.kill(); } });
  const has = (app, what, value = true) => until(`${what} ${value}`, async () => (await app.state())[what] === value);
  const read = async app => { await app.send('do toggle-reader'); await has(app, 'reading'); await until('the article', async () => (await app.send('reader document.querySelector("main") && document.readyState')).js === 'complete'); };
  const press = async (app, inside, selector, keys = '') => { await inside(`document.querySelector(${JSON.stringify(selector)}).scrollIntoView({ block: "center" }); 0`); const place = await inside(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return (r.x + r.width / 2) + " " + (r.y + r.height / 2) })()`); await app.send(`click ${place} ${keys}`.trim()); };
  await Promise.all([
    check('shows the article and nothing else, and gives back the same page', '/long?same', async (app, inside) => {
      await has(app, 'article'); const loads = times('/long?same');
      await app.js('f.focus(); document.execCommand("insertText", false, "hola"); scrollTo(0, 700); 0'); const y = await app.js('scrollY');
      await read(app);
      const text = await inside('document.body.innerText');
      for (const part of ['24 de diciembre de 2026', 'minutos de lectura', 'Segunda parte', 'una cita', 'La nota del final']) assert.ok(text.includes(part), part);
      for (const part of ['Portada', 'suscriptores']) assert.ok(!text.includes(part), part);
      assert.equal(await inside('[..."h1 table pre ul blockquote img".split(" ")].map(s => document.querySelectorAll(s).length).join()'), '1,1,1,1,1,1');
      assert.equal(await inside('document.querySelector("pre").textContent'), 'let a = 1;\nlet b;');
      assert.equal((await app.state()).address, at('/long?same'));
      await app.send('do toggle-reader'); await has(app, 'reading', false);
      assert.deepEqual([await app.js('f.value'), await app.js('scrollY'), times('/long?same')], ['hola', y, loads]);
    }),
    check('is only offered where there is an article', '/short', async app => {
      await sleep(500); assert.equal((await app.state()).article, false); await app.send('do toggle-reader'); await sleep(500); assert.equal((await app.state()).reading, false);
      await app.send(`do go ${at('/long')}`); await has(app, 'article'); await app.send('do back'); await app.loaded(at('/short')); await has(app, 'article', false);
    }),
    check('keeps the text right in a section before its only block', '/intro', async (app, inside) => {
      await has(app, 'article'); await read(app);
      assert.match(await inside('document.querySelector("main").innerText'), /Entradilla suelta del artículo\.\s+Párrafo 0/);
    }),
    ...['/list', '/list-in-array', '/list-in-graph', '/made-up', '/type-with-address'].map(page => check(`takes the title, the author and the date from the article that the page describes: ${page}`, page, async (app, inside) => {
      await has(app, 'article'); await read(app);
      const text = await inside('document.querySelector("header").innerText');
      for (const part of ['Titular 1 de los datos', 'Autora 1', '24 de diciembre de 2026']) assert.ok(text.includes(part), `${part}: ${text}`);
    })),
    check('does not extract competing prose outside the article', '/outside-prose', async (app, inside) => {
      await has(app, 'article'); await read(app);
      const text = await inside('document.querySelector("main").innerText');
      assert.deepEqual([text.includes('inside-marker'), text.includes('outside-marker')], [true, false]);
    }),
    ...[['does not offer or open the reader for long pages without an article', '/no-article'], ['does not guess between equally eligible articles', '/equal-articles']].map(([name, first]) => check(name, first, async app => {
      await sleep(900); await app.send('do toggle-reader'); await sleep(500);
      const { article, reading } = await app.state();
      assert.deepEqual({ article, reading }, { article: false, reading: false });
    })),
    check('chooses the primary outer article over nested and related candidates', '/competing-articles', async (app, inside) => {
      await has(app, 'article'); await read(app);
      const text = await inside('document.querySelector("main").innerText');
      assert.deepEqual([text.includes('primary-marker'), text.includes('related-marker')], [true, false]);
    }),
    check('nothing of a hostile page runs, covers the window, or asks for anything', '/hostile', async (app, inside) => {
      // What the page itself does is not of the reading mode, so everything is counted from here.
      await has(app, 'article'); await sleep(300); const before = asked.length; await read(app);
      const left = await inside(`[...document.querySelectorAll('script, iframe, object, embed, form, input, button, svg, link, base, main style, [style]:not(html), [href^=javascript], [href^=data], [http-equiv=refresh]')].map(e => e.localName).join()`); assert.equal(left, '');
      assert.equal(await inside(`[...document.querySelectorAll('main *')].flatMap(e => [...e.attributes].map(a => a.name)).filter(name => !['id', 'href', 'src', 'alt', 'width', 'height', 'class'].includes(name)).join()`), '');
      const text = await inside('document.body.innerText'); for (const part of ['Párrafo 3', 'enlace malo', 'otro más', "<script>fetch('/ran?text')</script>"]) assert.ok(text.includes(part), part);
      // The two walls behind that one: with all of it inside, nothing runs and nothing loads.
      await inside(`document.body.insertAdjacentHTML('beforeend', '<div id=in onclick="fetch(\\'/ran?in\\')">x</div><img src=/none.png onerror="fetch(\\'/ran?onerror\\')"><iframe src=/frame></iframe><form action=/stolen><button id=send>x</button></form>'); const s = document.createElement('script'); s.textContent = 'fetch("/ran?script")'; document.body.append(s); 0`);
      await press(app, inside, '#in'); await press(app, inside, '#send'); await sleep(700);
      assert.deepEqual(asked.slice(before).filter(url => /ran|stolen|frame|cover/.test(url)), []); assert.equal((await app.state()).reading, true);
    }),
    check('an image that the page may not have is not asked for by its article', '/pictures', async (app, inside) => {
      await has(app, 'article'); await read(app); await sleep(300); assert.deepEqual([await inside('[...document.images].map(i => new URL(i.src).pathname).join()'), times('/tracker.png')], ['/a.png,/a.png', 0]);
    }),
    check('an article without an end is cut', '/endless', async (app, inside) => {
      await read(app); const text = await inside('document.body.textContent.length + " " + document.body.innerText.includes("El final")'); assert.match(text, /^\d{4,5} true$/);
    }),
    check('a link with Command opens a tab and stays in the article; alone it goes on in the tab and ends the mode, and back returns to the page', '/long', async (app, inside) => {
      await read(app); await press(app, inside, 'a[href$="/other"]', 'command'); const s = await until('a tab behind', async () => { const s = await app.state(); return s.tabs[1]?.url === at('/other') && !s.tabs[1].loading && s; }); assert.deepEqual([s.active, s.reading, s.tabs.map(t => t.url)], [0, true, [at('/long'), at('/other')]]);
      await press(app, inside, 'a[href$="/other"]'); await app.loaded(at('/other')); await has(app, 'reading', false);
      await app.send('do back'); await app.loaded(at('/long')); assert.equal((await app.state()).reading, false); assert.equal(await app.js('document.title'), 'Un artículo');
    }),
    check('a note is inside of the article, and back returns to where it was', '/long', async (app, inside) => {
      await read(app); await press(app, inside, 'a[href="#nota"]'); const y = async () => +await inside('scrollY'); await until('the note', async () => await inside('location.hash') === '#nota');
      const there = await y(); assert.ok((await app.state()).canGoBack); await app.send('do back'); await until('back', async () => await y() < there); assert.equal((await app.state()).reading, true);
    }),
    check('back leaves the article for the page before', '/short', async app => {
      await app.send(`do go ${at('/long')}`); await app.loaded(at('/long')); await read(app); await app.send('do back'); await has(app, 'reading', false); await app.loaded(at('/short'));
    }),
    check('follows a site that changes the article without a load', '/app', async (app, inside) => {
      const show = (p, title, body) => app.js(`show(${JSON.stringify(p)}, ${JSON.stringify(title)}, ${JSON.stringify(body)}); 0`);
      await show('/one', 'Uno', article(prose(8, 'primero'))); await has(app, 'article'); await read(app); assert.match(await inside('document.body.innerText'), /primero/);
      await show('/two', 'Dos', article(prose(8, 'segundo'))); await has(app, 'reading', false); await read(app); assert.match(await inside('document.body.innerText'), /segundo/);
    }),
    check('the page behind stops', '/busy', async app => {
      const turns = async () => +await app.js('turns');
      await app.send('look light'); await sleep(300); const first = await turns(); await sleep(1000); const inFront = await turns() - first; await read(app); await sleep(500); const second = await turns(); await sleep(3000); const behind = (await turns() - second) / 3;
      t.diagnostic(`${inFront} turns in a second in front, and ${behind} behind`); assert.ok(inFront > 2 && behind <= 2, `${inFront} turns in a second, then ${behind}`);
    }),
    check('a silent video waits for the person to come back', '/video', async app => {
      const moves = async () => { const now = () => app.js('v.currentTime'); const first = await now(); await sleep(350); return await now() !== first; };
      await app.send('look light'); await until('playing', moves); await read(app); await until('waiting', async () => !await moves()); await app.send('do toggle-reader'); await until('playing again', moves);
    }),
    check('the article stays when the process of its page dies, and the page comes back', '/long?crash', async (app, inside) => {
      // Its process is the biggest one.
      await has(app, 'article'); await app.js('globalThis.weight = new Uint8Array(3e8).fill(1); 0'); const loads = times('/long?crash'); await read(app);
      const biggest = usage(app.pid).procs.filter(p => p.name.includes('WebContent')).sort((a, b) => b.mb - a.mb)[0]; assert.ok(biggest.mb > 280); execFileSync('kill', ['-9', String(biggest.pid)]); await sleep(1000);
      assert.match(await inside('document.body.innerText'), /Segunda parte/); assert.equal(times('/long?crash'), loads); await app.send('do toggle-reader');
      await until('the page', async () => await app.js('document.title').catch(() => '') === 'Un artículo'); assert.equal((await app.state()).reading, false);
    }),
    check('reads what the components of the page draw, and only what they show', '/component', async (app, inside) => {
      await read(app); const text = await inside('document.body.innerText');
      for (const part of ['Ejemplo', 'let dentro = 1;']) assert.ok(text.includes(part), part);
      for (const part of ['suscriptores', 'sin sitio']) assert.ok(!text.includes(part), part);
      assert.equal(await app.js('made'), '1');
    }),
    check('a tab that slept while reading wakes up in its page', '/long', async app => {
      await read(app); await app.send(`do new-tab ${at('/short')}`); await until('asleep', async () => (await app.state()).tabs[0].asleep);
      await app.wake(0); await app.loaded(at('/long')); assert.equal((await app.state()).reading, false); assert.equal(await app.js('document.title'), 'Un artículo'); await has(app, 'article'); await read(app);
    }, { memory: { awake: 1, idle_ms: 400 } }),
    check('finds a text in the article', '/long', async (app, inside) => {
      await read(app); await app.send('do find'); await app.send('find la nota del final'); await until('found', async () => (await inside('getSelection().toString()')).toLowerCase() === 'la nota del final');
      await app.send('do toggle-reader'); assert.equal((await app.state()).finding, false);
    }),
    check('the address of the link under the pointer shows in the article too, and leaves with it', '/long', async (app, inside) => {
      await read(app); await inside('document.querySelector(`a[href$="/other"]`).scrollIntoView({ block: "center" }); 0');
      const place = await inside('(() => { const r = document.querySelector(`a[href$="/other"]`).getBoundingClientRect(); return (r.x + r.width / 2) + " " + (r.y + r.height / 2) })()');
      const link = await until('the address', async () => { await app.send(`hover ${place}`); await sleep(100); return (await app.state()).link; }); assert.equal(link.text, at('/other'));
      await app.send('do toggle-reader'); await has(app, 'reading', false); assert.equal((await app.state()).link, null);
    }),
  ]);
  await t.test('looks as the person left it, in the next run too', async () => {
    const profile = temporary('reader'); const looks = `(() => { const s = getComputedStyle(document.documentElement); return [s.backgroundColor, s.fontSize, s.fontFamily.includes('serif') && !s.fontFamily.includes('sans')].join(' ') })()`;
    const run = async body => { const app = await launch({ profile }, at('/long')); try { await app.loaded(at('/long')); await read(app); await body(app, async () => (await app.send(`reader ${looks}`)).js); await app.quit(); } finally { await app.kill().catch(() => {}); } };
    await run(async (app, look) => {
      await app.send('look dark'); await until('dark', async () => (await look()).startsWith('rgb(42, 45, 48) 19px')); await app.send('look light'); await until('light', async () => (await look()) === 'rgb(247, 248, 248) 19px true');
      for (const line of ['do change-reader sepia', 'do change-reader sans', 'do zoom-in', 'do zoom-in', 'do zoom-out', 'do zoom-in']) await app.send(line);
      await until('sepia', async () => await look() === 'rgb(243, 237, 225) 23px false'); assert.equal(await app.js('visualViewport.scale'), '1');
      await app.send('do show-reader-look');
    });
    assert.deepEqual(JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))).reader, { look: 'sepia', size: 23, serif: false });
    await run(async (app, look) => assert.equal(await look(), 'rgb(243, 237, 225) 23px false'));
  });
});
