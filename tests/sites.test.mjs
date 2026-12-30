// What a person decides for a site, on the real app. A local proxy answers for every site, so nothing reaches the network.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { after, before, test } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

const CHAT = 'http://chat.test', NEWS = 'http://news.test', to = (page, url) => `${page}?to=${encodeURIComponent(url)}`;
const NAME = /^Mozilla\/5\.0 \(Macintosh; Intel Mac OS X 10_15_7; Bruma\/\d+\.\d+\.\d+\) AppleWebKit\/605\.1\.15 \(KHTML, like Gecko\) Version\/[\d.]+ Safari\/605\.1\.15$/, browser = agent => NAME.test(agent) ? 'Bruma' : agent;
const box = 'style="display:block;width:200px;height:30px"';
const page = url => `<title>${url.pathname}</title>` + (url.searchParams.has('to') ? `<a id=link ${box} href="${url.searchParams.get('to')}">link</a><a id=blank ${box} target=_blank href="${url.searchParams.get('to')}">blank</a>
  <button id=popup ${box} onclick="window.open('${url.searchParams.get('to')}')">popup</button><form method=post action="${url.searchParams.get('to')}"><button id=send ${box}>send</button></form>` : '') + '<input id=text><script src=/x.js></script>';

let lists; before(async () => { lists = await listen((q, s) => s.end('[Adblock Plus 2.0]\n||ads.test^\n')); }); after(() => lists.close());

test('Rules of a site', { concurrency: 4 }, async t => {
  const check = (name, body) => t.test(name, async () => {
    const asked = [], apps = [], profile = temporary('sites');
    const web = await proxy((q, s) => {
      const url = new URL(q.url, `http://${q.headers.host}`), target = url.searchParams.get('to');
      if (url.pathname !== '/favicon.ico') asked.push(`${url.host}${url.pathname} ${browser(q.headers['user-agent'])}`);
      if (url.pathname === '/locked' && !q.headers.authorization) return s.writeHead(401, { 'www-authenticate': 'Basic realm="x"', 'content-type': 'text/html' }).end('out');
      if (url.pathname === '/redirect') s.writeHead(302, { location: target }).end();
      else if (url.pathname === '/file') s.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment' }).end('x');
      else s.writeHead(200, { 'content-type': url.pathname === '/x.js' ? 'text/javascript' : 'text/html', 'cache-control': url.pathname === '/again' ? 'no-store' : 'max-age=0' }).end(url.pathname === '/x.js' ? '' : page(url));
    });
    const start = async (url, config) => { const app = await launch({ proxy: web.port, profile, ...config }, ...url ? [url] : []); apps.push(app); if (url) await app.loaded(url); return app; };
    const go = async (app, url, end = url) => { await app.send(`do go ${url}`); await app.loaded(end); };
    const said = async app => { await sleep(150); return { asked: asked.splice(0), page: `${await app.js('location.host')} ${browser(await app.js('navigator.userAgent'))}` }; };
    try { const file = path.join(profile, 'settings.json'); await body({ start, go, said, asked, file, store: temporary('lists'), settings: () => JSON.parse(fs.readFileSync(file)) }); } finally { for (const app of apps) await app.kill(); web.close(); }
  });
  const visit = (host, path, who) => ({ asked: [`${host}${path} ${who}`, `${host}/x.js ${who}`], page: `${host} ${who}` });
  const withAds = async ({ start, said, store }) => { const app = await start(`${CHAT}/`, { blocking: { store, lists: [`http://localhost:${lists.port}/list`] } }); await app.blocking('on'); await app.send('do toggle-rule shows-ads'); await app.blocking('off'); await app.loaded(); await said(app); return app; };

  await Promise.all([
    check('Bruma says its own name, the same to every site and however somebody gets there', async at => {
      const app = await at.start(`${CHAT}/`, { memory: { idle_ms: 400 } }), first = to(`${NEWS}/`, `${CHAT}/a`); assert.deepEqual(await at.said(app), visit('chat.test', '/', 'Bruma'));
      await at.go(app, to(`${NEWS}/redirect`, `${CHAT}/again`), `${CHAT}/again`); assert.deepEqual(await at.said(app), { asked: ['news.test/redirect Bruma', 'chat.test/again Bruma', 'chat.test/x.js Bruma'], page: 'chat.test Bruma' });
      await at.go(app, first); await at.said(app); await app.click('#send'); await app.loaded(`${CHAT}/a`); assert.deepEqual(await at.said(app), visit('chat.test', '/a', 'Bruma'));
      await at.go(app, to(`${NEWS}/`, `${CHAT}/file`)); await at.said(app); await app.click('#link'); await until('download', async () => (await app.state()).downloads.length === 1); const lines = (await at.said(app)).asked; assert.ok(lines.length && lines.every(line => line === 'chat.test/file Bruma'), lines.join());
      for (const [selector, keys] of [['#link', 'command'], ['#blank', ''], ['#popup', '']]) {
        await app.wake(0); await at.go(app, first); await at.said(app); const { length } = (await app.state()).tabs;
        await app.click(selector, keys); await until('tab', async () => (await app.state()).tabs.length === length + 1); await until('requests', () => at.asked.length === 2);
        await app.wake((await app.state()).tabs.findIndex(t => t.url === `${CHAT}/a`)); await app.loaded(`${CHAT}/a`); assert.deepEqual(await at.said(app), visit('chat.test', '/a', 'Bruma'), selector); await app.send('do close-tab');
      }
      await app.send(`do new-tab ${CHAT}/again`); await app.loaded(`${CHAT}/again`); await app.send('do select-tab 0'); await until('sleep', async () => (await app.state()).tabs[1].asleep); await at.said(app);
      await app.wake(1); await app.loaded(`${CHAT}/again`); const { asked, page } = await at.said(app); assert.equal(asked[0], 'chat.test/again Bruma'); assert.equal(page, 'chat.test Bruma');
    }),
    // Google refuses a browser whose own functions somebody replaced.
    check('a page finds the navigator as WebKit made it', async at => {
      const app = await at.start(`${CHAT}/`), found = await app.js(`JSON.stringify([navigator.webdriver, Object.getOwnPropertyNames(navigator), ['webdriver', 'userAgent', 'plugins'].map(name => /\\{\\s*\\[native code\\]\\s*\\}$/.test(Function.prototype.toString.call(Object.getOwnPropertyDescriptor(Navigator.prototype, name).get)))])`);
      assert.deepEqual(JSON.parse(found), [false, [], [true, true, true]]);
    }),
    check('a page finds the size of its window, and a private one only its own size', async at => {
      const app = await at.start(`${CHAT}/`), sizes = async () => JSON.parse(await app.js('JSON.stringify([outerWidth, outerHeight, innerWidth, innerHeight])'));
      const [wide, high, width, height] = await sizes(); assert.ok(wide >= width && high > height && width > 0, `${[wide, high, width, height]}`);
      await app.send('do toggle-column'); await until('a narrower page', async () => (await sizes())[2] !== width); assert.deepEqual((await sizes()).slice(0, 2), [wide, high]);
      await app.send('do new-private-tab'); await app.send(`do go ${CHAT}/`); await app.loaded(`${CHAT}/`); const hidden = await sizes(); assert.deepEqual(hidden.slice(0, 2), hidden.slice(2));
    }),
    check('opens with the rules of a version that could say that it was Chrome, and keeps the others', async at => {
      const first = await at.start(`${CHAT}/`); await first.send('do toggle-rule stays-awake'); await first.quit(); const kept = at.settings(); assert.deepEqual(kept.sites, { 'chat.test': ['stays-awake'] });
      fs.writeFileSync(at.file, JSON.stringify({ ...kept, sites: { 'chat.test': ['sees-chrome', 'stays-awake'], 'news.test': ['sees-chrome'], 'web.test': ['sees-bruma'] } })); await at.said({ js: () => '' });
      const app = await at.start(`${NEWS}/`); assert.deepEqual(await at.said(app), visit('news.test', '/', 'Bruma')); await app.send('do toggle-rule opens-windows'); await app.quit();
      assert.deepEqual(at.settings().sites, { 'chat.test': ['stays-awake'], 'news.test': ['opens-windows'] });
    }),
    check('comes back in the next run, and taking the site away changes its open pages without losing what somebody typed', async at => {
      const first = await withAds(at); await first.quit(); const app = await at.start(`${CHAT}/front`, { blocking: { store: at.store, lists: [`http://localhost:${lists.port}/list`] } }); await app.blocking('off'); await at.said(app);
      const open = async path => { await app.send(`do new-tab ${CHAT}${path}`); await app.loaded(CHAT + path); };
      await open('/typed'); await app.js('text.focus(); document.execCommand("insertText", false, "hola"); 0'); await open('/behind'); await open('/last'); await at.said(app);
      await app.send('do forget-site chat.test'); await until('load again', () => at.asked.length === 2); await app.loaded(); assert.deepEqual((await at.said(app)).asked, visit('chat.test', '/last', 'Bruma').asked); await app.blocking('on');
      const show = async path => { const { tabs } = await app.state(); await app.wake(tabs.findIndex(t => t.url === CHAT + path)); await app.loaded(CHAT + path); };
      await show('/behind'); assert.deepEqual((await at.said(app)).asked, visit('chat.test', '/behind', 'Bruma').asked);
      await show('/typed'); assert.equal(await app.js('text.value'), 'hola'); assert.deepEqual((await at.said(app)).asked, []);
    }),
    check('the size of a site is for all its pages, now and in the next run, and 100 % leaves nothing', async at => {
      const first = await at.start(`${NEWS}/`), size = async app => (await app.state()).zoom, ratio = +await first.js('devicePixelRatio'); await first.send('do zoom-in'); await first.send('do zoom-in'); assert.equal(await size(first), 1.21); assert.ok(Math.abs(await first.js('devicePixelRatio') / ratio - 1.21) < 0.01);
      for (const [url, zoom] of [['http://m.news.test/', 1.21], [`${CHAT}/`, 1], [`${NEWS}/b`, 1.21]]) { await at.go(first, url); assert.equal(await size(first), zoom, url); }
      await first.send(`do new-tab ${NEWS}/c`); await first.loaded(`${NEWS}/c`); await first.send('do zoom-out'); await first.send('do select-tab 0'); assert.equal(await size(first), 1.1); await first.quit(); assert.deepEqual(at.settings().zoom, { 'news.test': 1.1 });
      const app = await at.start(`${NEWS}/`); assert.equal(await size(app), 1.1); await app.send('do zoom-out'); assert.equal(await size(app), 1); assert.deepEqual(at.settings().zoom, {});
      await app.send('do zoom-out'); assert.equal(await size(app), 0.909); await app.send('do forget-site news.test'); assert.equal(await size(app), 1); assert.deepEqual(at.settings().zoom, {});
    }),
    check('the data of a site goes away only after a yes, and the ones of the others stay', async at => {
      const app = await at.start(`${NEWS}/`), sites = async () => (await app.send('site-data')).sites, save = 'document.cookie = "who=me; max-age=999"; localStorage.setItem("who", "me"); 0', saved = () => app.js('document.cookie + " " + localStorage.getItem("who")');
      await app.js(save); await at.go(app, `${CHAT}/`); await app.js(save); await until('both', async () => (await sites()).join() === 'chat.test,news.test'); await app.send('do show-settings'); const choices = async () => (await app.state()).settings.dataSites.join(); await until('both to choose', async () => await choices() === 'chat.test,news.test');
      await app.send('do ask-to-clear-data news.test'); const { dialog } = await app.state(); assert.equal(dialog.title, '¿Borrar los datos de news.test?'); assert.deepEqual(dialog.buttons, ['Borrar', 'Cancelar']); await app.send('answer Cancelar'); await sleep(200); assert.equal((await sites()).length, 2);
      await app.send('do ask-to-clear-data news.test'); await app.send('answer Borrar'); await until('only one', async () => (await sites()).join() === 'chat.test'); await until('one to choose', async () => await choices() === 'chat.test'); await at.go(app, `${CHAT}/`); assert.equal(await saved(), 'who=me me'); await at.go(app, `${NEWS}/`); assert.equal(await saved(), ' null');
      await app.js(save); await app.send('do ask-to-clear-data'); assert.equal((await app.state()).dialog.title, '¿Borrar los datos de todos los sitios?'); await app.send('answer Borrar'); await until('none', async () => !(await sites()).length); await at.go(app, `${CHAT}/`); assert.equal(await saved(), ' null');
      assert.ok((await app.send('history')).length >= 2);
    }),
    check('without the data of a site its server asks for the password again', async at => {
      const app = await at.start(`${CHAT}/`), enter = async () => { await app.send(`do go ${NEWS}/locked`); await until('question', async () => (await app.state()).dialog); };
      await enter(); await app.send('fill ana clave'); await app.send('answer Entrar'); await app.loaded(`${NEWS}/locked`); await at.go(app, `${CHAT}/`); await at.go(app, `${NEWS}/locked`); assert.equal((await app.state()).dialog, null);
      await at.go(app, `${CHAT}/`); await app.send('do clear-data news.test'); await until('nothing', async () => !(await app.send('site-data')).sites.includes('news.test')); await enter();
    }),
    check('the settings only make the rows in sight, and Tab goes through all of them', async at => {
      const names = Array.from({ length: 60 }, (_, index) => `site${10 + index}.test`), label = 'Bloquear anuncios en '; fs.writeFileSync(at.file, JSON.stringify({ sites: Object.fromEntries(names.map(name => [name, ['stays-awake']])), zoom: {} }));
      const app = await at.start(); await app.send('do show-settings'); const made = async () => (await app.send('texts')).windows.flat().filter(text => /^Quitar site/.test(text)).length; assert.ok(await made() < 30, `${await made()} rows`);
      const { rows, focus } = await app.send('sites show site40.test'); assert.equal(focus, `${label}site40.test`); assert.ok(rows.length > 0 && rows.length < 30, `${rows.length} rows`); assert.ok(rows.some(row => row.site === 'site40.test')); for (const { site, height } of rows) assert.ok(height >= 44 && height < 60, `${site} is ${height} high`);
      await app.send('sites show site10.test'); const seen = []; for (let at = 0; at < 4 * names.length - 1; at++) seen.push((await app.send('sites tab')).focus);
      assert.deepEqual(seen.filter(text => text.startsWith(label)), names.slice(1).map(name => label + name)); assert.deepEqual(seen.slice(-4), [`${label}site69.test`, 'Mantener despierto en site69.test', 'Permitir ventanas en site69.test', 'Quitar site69.test']);
      assert.equal((await app.send('sites back')).focus, 'Permitir ventanas en site69.test'); await app.send('sites show site30.test'); assert.equal((await app.send('sites back')).focus, 'Quitar site29.test'); assert.ok(await made() < 30, `${await made()} rows`);
    }),
    check('an arrow or a letter in the list of sites chooses no other site', async at => {
      const names = Array.from({ length: 60 }, (_, index) => `site${10 + index}.test`); fs.writeFileSync(at.file, JSON.stringify({ sites: Object.fromEntries(names.map(name => [name, ['stays-awake']])), zoom: {} }));
      const app = await at.start(); await app.send('do show-settings'); const { focus } = await app.send('sites show site40.test'); assert.equal(focus, 'Bloquear anuncios en site40.test');
      for (const key of ['down', 's', 'down']) { const now = await app.send(`sites ${key}`); assert.equal(now.focus, focus, key); assert.ok(now.rows.some(row => row.site === 'site40.test'), key); }
    }),
    check('the rows of the sites stay one after another when the keyboard goes far away and a site goes', async at => {
      const names = Array.from({ length: 100 }, (_, index) => `site${100 + index}.test`); fs.writeFileSync(at.file, JSON.stringify({ sites: Object.fromEntries(names.map(name => [name, ['stays-awake']])), zoom: {} }));
      const app = await at.start(); await app.send('do show-settings');
      const show = name => app.send(`sites show ${name}`), forget = index => app.send(`do forget-site ${names.splice(index, 1)[0]}`);
      for (let step = 0; step < 10; step++) {
        const at = 30 + step * 53 % (names.length - 30), name = names[at]; await show(names[(at + 37) % names.length]); await forget(at - 22); await forget(at - 25); await show(name); await forget(at - 28);
        const { rows } = await app.send('sites'); assert.ok(rows.length > 5, `${rows.length} rows`); for (const { site, y, height } of rows) assert.equal(site, names[y / height], `${site} is at ${y}`); assert.deepEqual(rows.slice(1).map(row => row.y), rows.slice(0, -1).map(row => row.y + row.height));
      }
    }),
    check('the open settings follow a rule that changes and a site that comes or goes away', async at => {
      const names = Array.from({ length: 40 }, (_, index) => `site${10 + index}.test`); fs.writeFileSync(at.file, JSON.stringify({ sites: Object.fromEntries(names.map(name => [name, ['stays-awake']])), zoom: { 'site20.test': 1.21 } }));
      const app = await at.start(), show = async site => (await app.send(`sites show ${site}`)).rows.find(row => row.site === site), press = name => app.send(`texts press ${name}`), listed = async () => { const all = []; for (const name of names) if (await show(name).catch(() => null)) all.push(name); return all; };
      await app.send('do show-settings'); assert.deepEqual({ ...await show('site20.test'), y: 0, height: 0 }, { site: 'site20.test', y: 0, height: 0, rules: [true, true, false], size: 'Tamaño: 121 %' }); assert.deepEqual({ ...await show('site21.test'), y: 0, height: 0 }, { site: 'site21.test', y: 0, height: 0, rules: [true, true, false], size: null });
      await press('Permitir ventanas en site21.test'); assert.deepEqual((await show('site21.test')).rules, [true, true, true]); assert.deepEqual(at.settings().sites['site21.test'], ['stays-awake', 'opens-windows']); assert.deepEqual((await show('site22.test')).rules, [true, true, false]);
      // Without rules it stays, or nobody could change their mind.
      await press('Mantener despierto en site22.test'); assert.equal(at.settings().sites['site22.test'], undefined); assert.deepEqual((await show('site22.test')).rules, [true, false, false]); await press('Mantener despierto en site22.test'); assert.deepEqual(at.settings().sites['site22.test'], ['stays-awake']); await press('Mantener despierto en site22.test');
      await press('Quitar site21.test'); assert.equal(at.settings().sites['site21.test'], undefined); await assert.rejects(show('site21.test')); assert.deepEqual(await listed(), names.filter(name => name !== 'site21.test')); assert.equal((await app.send('sites')).focus, 'Bloquear anuncios en site49.test');
      await press('Quitar site49.test'); const { rows, focus } = await app.send('sites'); assert.equal(focus, null, 'no other site gets the keyboard'); assert.ok(rows.every(row => row.site !== 'site49.test'));
      await app.send('do go http://site15.test/'); await app.loaded('http://site15.test/'); await show('site15.test'); await app.send('do toggle-rule stays-awake'); assert.deepEqual((await show('site15.test')).rules, [true, false, false]);
      await app.send('do go http://a-new.test/'); await app.loaded('http://a-new.test/'); await app.send('do zoom-in'); assert.equal((await show('a-new.test')).size, 'Tamaño: 110 %');
      await app.send('sites close'); await until('closed', async () => !(await app.state()).settings); assert.deepEqual((await app.send('sites')).rows, []); await app.send('do show-settings'); await assert.rejects(show('site22.test')); assert.ok(await show('site23.test'));
      for (const site of Object.keys({ ...at.settings().sites, ...at.settings().zoom })) await app.send(`do forget-site ${site}`); const empty = async () => (await app.send('texts')).windows.flat().some(text => text.startsWith('Ningún sitio tiene ajustes propios')); assert.ok(await empty()); await app.send('do zoom-in'); assert.ok(!await empty()); assert.equal((await show('a-new.test')).size, 'Tamaño: 110 %');
    }),
    check('there is nothing to decide where there is no site', async at => {
      const app = await at.start(); for (const rule of ['stays-awake', 'opens-windows', 'shows-ads']) await assert.rejects(app.send(`do toggle-rule ${rule}`), /no site/);
      await app.send('do go https://closed.test/'); await until('error page', async () => (await app.js('document.body?.innerText ?? ""')).includes('closed.test')); await assert.rejects(app.send('do toggle-rule stays-awake'), /no site/);
    }),
    check('a change that loads the page again asks before it loses what somebody wrote', async at => {
      const app = await withAds(at), written = () => app.js('document.getElementById("text").value'), asked = async () => (await until('question', async () => (await app.state()).dialog)).title;
      await app.js('document.getElementById("text").focus(); document.execCommand("insertText", false, "hola"); 0'); await at.said(app); await app.send('do toggle-rule shows-ads'); assert.equal(await asked(), '¿Cargar la página otra vez?');
      await app.send('answer Cancelar'); assert.equal(await written(), 'hola'); assert.deepEqual((await at.said(app)).asked, []);
      await app.send('do toggle-rule shows-ads'); await asked(); await app.send('answer Cargar otra vez'); await until('load again', () => at.asked.length === 2); await app.loaded(); assert.equal(await written(), '');
    }),
  ]);
});
