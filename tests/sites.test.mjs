// What a person decides for a site, on the real app. A local proxy answers for every site, so nothing reaches the network.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { proxy } from '../bench/server.mjs';

const CHAT = 'http://chat.test', NEWS = 'http://news.test', to = (page, url) => `${page}?to=${encodeURIComponent(url)}`;
const browser = agent => / Chrome\/\d+\.0\.0\.0 Safari\/537\.36$/.test(agent) ? 'Chrome' : / Version\/[\d.]+ Safari\/[\d.]+$/.test(agent) ? 'Bruma' : agent;
const box = 'style="display:block;width:200px;height:30px"';
const page = url => `<title>${url.pathname}</title>` + (url.searchParams.has('to') ? `<a id=link ${box} href="${url.searchParams.get('to')}">link</a><a id=blank ${box} target=_blank href="${url.searchParams.get('to')}">blank</a>
  <button id=popup ${box} onclick="window.open('${url.searchParams.get('to')}')">popup</button><form method=post action="${url.searchParams.get('to')}"><button id=send ${box}>send</button></form>` : '') + '<input id=text><script src=/x.js></script>';

test('Rules of a site', { concurrency: 4 }, async t => {
  const check = (name, body) => t.test(name, async () => {
    const asked = [], strict = [], apps = [], profile = temporary('sites');
    const web = await proxy((q, s) => {
      const url = new URL(q.url, `http://${q.headers.host}`), target = url.searchParams.get('to');
      if (url.pathname !== '/favicon.ico') asked.push(`${url.host}${url.pathname} ${browser(q.headers['user-agent'])}`);
      if (q.headers.cookie?.includes('strict')) strict.push(url.pathname);
      if (url.pathname === '/redirect') s.writeHead(302, { location: target }).end();
      else if (url.pathname === '/loop') s.writeHead(302, { location: `${url.host === 'chat.test' ? NEWS : CHAT}/loop` }).end();
      else if (url.pathname === '/file') s.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment' }).end('x');
      else s.writeHead(200, { 'content-type': url.pathname === '/x.js' ? 'text/javascript' : 'text/html', 'cache-control': url.pathname === '/again' ? 'no-store' : 'max-age=0', ...url.pathname === '/account' && { 'set-cookie': 'strict=1; SameSite=Strict' } }).end(url.pathname === '/x.js' ? '' : page(url));
    });
    const start = async (url, config) => { const app = await launch({ proxy: web.port, profile, ...config }, ...url ? [url] : []); apps.push(app); if (url) await app.loaded(url); return app; };
    const go = async (app, url, end = url) => { await app.send(`do go ${url}`); await app.loaded(end); };
    /** What the requests since the last time said, and what the page in front says. */
    const said = async app => { await sleep(150); return { asked: asked.splice(0), page: `${await app.js('location.host')} ${browser(await app.js('navigator.userAgent'))}` }; };
    try { await body({ start, go, said, asked, strict, settings: () => JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))) }); } finally { for (const app of apps) await app.kill(); web.close(); }
  });
  /** What an ordinary visit to `path` says. */
  const visit = (host, path, who) => ({ asked: [`${host}${path} ${who}`, `${host}/x.js ${who}`], page: `${host} ${who}` });
  /** The chat sees Chrome, and the page in front is one of the news. */
  const withRule = async ({ start, go, said }, config) => { const app = await start(`${CHAT}/`, config); await app.send('do toggle-rule sees-chrome'); await until('Chrome', async () => browser(await app.js('navigator.userAgent')) === 'Chrome'); await app.loaded(); await go(app, `${NEWS}/`); await said(app); return app; };

  await Promise.all([
    check('a site sees Chrome from the moment that the person says so, with its subdomains, and no other does', async at => {
      const app = await at.start(`${CHAT}/`); assert.deepEqual(await at.said(app), visit('chat.test', '/', 'Bruma'));
      await app.send('do toggle-rule sees-chrome'); await until('load again', () => at.asked.length === 2); await app.loaded(); assert.deepEqual(await at.said(app), visit('chat.test', '/', 'Chrome'));
      for (const [host, who] of [['news.test', 'Bruma'], ['web.chat.test', 'Chrome'], ['fakechat.test', 'Bruma']]) { await at.go(app, `http://${host}/`); assert.deepEqual(await at.said(app), visit(host, '/', who)); }
      await at.go(app, `${CHAT}/`); await at.said(app); await app.send('do toggle-rule sees-chrome'); await until('load again', () => at.asked.length === 2); await app.loaded(); assert.deepEqual(await at.said(app), visit('chat.test', '/', 'Bruma'));
    }),
    check('links and forms to another site, back and forward', async at => {
      const app = await withRule(at);
      for (const [from, other, who, back] of [[NEWS, CHAT, 'Chrome', 'Bruma'], [CHAT, NEWS, 'Bruma', 'Chrome']]) for (const path of ['/kept', '/again']) {
        const first = to(from + path, other + path), host = url => new URL(url).host; await at.go(app, first); assert.deepEqual(await at.said(app), visit(host(from), path, back));
        await app.click('#link'); await app.loaded(other + path); assert.deepEqual(await at.said(app), visit(host(other), path, who));
        await app.send('do back'); await app.loaded(first); const returned = await at.said(app); assert.equal(returned.page, `${host(from)} ${back}`); assert.ok(returned.asked.every(line => line.endsWith(back)));
        await app.send('do forward'); await app.loaded(other + path); const again = await at.said(app); assert.equal(again.page, `${host(other)} ${who}`); assert.ok(again.asked.every(line => line.endsWith(who)));
        await app.send('do reload'); await until('reload', () => at.asked.length === 2); await app.loaded(); assert.deepEqual(await at.said(app), visit(host(other), path, who));
      }
      await at.go(app, to(`${NEWS}/`, `${CHAT}/sent`)); await at.said(app); await app.click('#send'); await app.loaded(`${CHAT}/sent`); assert.deepEqual(await at.said(app), visit('chat.test', '/sent', 'Chrome'));
    }),
    check('redirects between sites, on the first request', async at => {
      const app = await withRule(at);
      await at.go(app, to(`${NEWS}/redirect`, `${CHAT}/a`), `${CHAT}/a`); let { asked, page } = await at.said(app); assert.deepEqual(asked, ['news.test/redirect Bruma', 'chat.test/a Chrome', 'chat.test/x.js Chrome']); assert.equal(page, 'chat.test Chrome');
      await at.go(app, to(`${CHAT}/redirect`, `${NEWS}/b`), `${NEWS}/b`); ({ asked, page } = await at.said(app)); assert.deepEqual(asked, ['chat.test/redirect Chrome', 'news.test/b Bruma', 'news.test/x.js Bruma']); assert.equal(page, 'news.test Bruma');
      await at.go(app, to(`${NEWS}/redirect`, to(`${CHAT}/redirect`, `${NEWS}/c`)), `${NEWS}/c`); ({ asked } = await at.said(app)); assert.deepEqual(asked, ['news.test/redirect Bruma', 'chat.test/redirect Chrome', 'news.test/c Bruma', 'news.test/x.js Bruma']);
      await app.send('do back'); await app.loaded(`${NEWS}/b`); await app.send('do back'); await app.loaded(`${CHAT}/a`); assert.equal((await at.said(app)).page, 'chat.test Chrome');
    }),
    check('two sites that send each other the browser end in an error', async at => {
      const app = await withRule(at); await app.send(`do go ${NEWS}/loop`); await until('error page', async () => (await app.state()).tabs[0].title === 'No se puede abrir la página');
      await sleep(300); assert.ok(at.asked.length < 60, `${at.asked.length} requests`); await at.go(app, to(`${NEWS}/redirect`, `${CHAT}/a`), `${CHAT}/a`); assert.ok((await at.said(app)).asked.includes('chat.test/a Chrome'));
    }),
    check('a redirect that another site started does not take the cookies that only the own site can send', async at => {
      const app = await withRule(at); await at.go(app, `${CHAT}/account`); await at.go(app, `${CHAT}/typed`);
      const page = to(`${NEWS}/`, to(`${NEWS}/redirect`, `${CHAT}/pay`)); await at.go(app, page); await app.click('#link'); await app.loaded(`${CHAT}/pay`); assert.ok((await at.said(app)).asked.includes('chat.test/pay Chrome'));
      assert.ok(at.strict.includes('/typed')); assert.ok(!at.strict.includes('/pay'));
    }),
    check('new tabs and pop-ups', async at => {
      const app = await withRule(at), first = to(`${NEWS}/`, `${CHAT}/a`); await at.go(app, first); await at.said(app);
      for (const [selector, keys] of [['#link', 'command'], ['#blank', ''], ['#popup', '']]) {
        await app.send('do select-tab 0'); await app.loaded(first); await at.said(app); const { length } = (await app.state()).tabs;
        await app.click(selector, keys); await until('tab', async () => (await app.state()).tabs.length === length + 1); await until('requests', () => at.asked.length === 2);
        await app.send(`do select-tab ${(await app.state()).tabs.findIndex(t => t.url === `${CHAT}/a`)}`); await app.loaded(`${CHAT}/a`); assert.deepEqual(await at.said(app), visit('chat.test', '/a', 'Chrome'), selector); await app.send('do close-tab');
      }
    }),
    check('a page that wakes up', async at => {
      const app = await withRule(at, { memory: { idle_ms: 400 } }); await app.send(`do new-tab ${CHAT}/again`); await app.loaded(`${CHAT}/again`); await app.send('do select-tab 0'); await until('sleep', async () => (await app.state()).tabs[1].asleep); await at.said(app);
      await app.send('do select-tab 1'); await app.loaded(`${CHAT}/again`); const { asked, page } = await at.said(app); assert.equal(asked[0], 'chat.test/again Chrome'); assert.equal(page, 'chat.test Chrome');
    }),
    check('a page that did not leave, because the link was a download, stays the same', async at => {
      const app = await withRule(at); await at.go(app, to(`${NEWS}/`, `${CHAT}/file`)); await at.said(app);
      await app.click('#link'); await until('download', async () => (await app.state()).downloads.length === 1); const said = await at.said(app);
      // WebKit can lose a download, and then Bruma asks again.
      assert.deepEqual({ ...said, asked: [...new Set(said.asked)] }, { asked: ['chat.test/file Chrome'], page: 'news.test Bruma' });
      await app.js('fetch("/later"); 0'); await until('request', () => at.asked.length === 1); assert.deepEqual((await at.said(app)).asked, ['news.test/later Bruma']);
    }),
    check('comes back in the next run, and taking the site away changes its open pages without losing what somebody typed', async at => {
      const first = await withRule(at); await first.quit(); const app = await at.start(`${CHAT}/front`); assert.equal((await at.said(app)).page, 'chat.test Chrome');
      const open = async path => { await app.send(`do new-tab ${CHAT}${path}`); await app.loaded(CHAT + path); };
      await open('/typed'); await app.js('text.focus(); document.execCommand("insertText", false, "hola"); 0'); await open('/behind'); await open('/last'); await at.said(app);
      await app.send('do forget-site chat.test'); await until('load again', () => at.asked.length === 2); await app.loaded(); assert.deepEqual(await at.said(app), visit('chat.test', '/last', 'Bruma'));
      const show = async path => { const { tabs } = await app.state(); await app.send(`do select-tab ${tabs.findIndex(t => t.url === CHAT + path)}`); await app.loaded(CHAT + path); };
      await show('/behind'); assert.deepEqual(await at.said(app), visit('chat.test', '/behind', 'Bruma'));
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
    check('there is nothing to decide where there is no site', async at => {
      const app = await at.start(); for (const rule of ['stays-awake', 'sees-chrome', 'shows-ads']) await assert.rejects(app.send(`do toggle-rule ${rule}`), /no site/);
      await app.send('do go https://closed.test/'); await until('error page', async () => (await app.js('document.body?.innerText ?? ""')).includes('closed.test')); await assert.rejects(app.send('do toggle-rule sees-chrome'), /no site/);
    }),
    check('a change that loads the page again asks before it loses what somebody wrote', async at => {
      const app = await at.start(`${CHAT}/`), written = () => app.js('document.getElementById("text").value'), asked = async () => (await until('question', async () => (await app.state()).dialog)).title;
      await app.js('document.getElementById("text").focus(); document.execCommand("insertText", false, "hola"); 0'); await at.said(app); await app.send('do toggle-rule sees-chrome'); assert.equal(await asked(), '¿Cargar la página otra vez?');
      await app.send('answer Cancelar'); assert.equal(await written(), 'hola'); assert.deepEqual((await at.said(app)).asked, []);
      await app.send('do toggle-rule sees-chrome'); await asked(); await app.send('answer Cargar otra vez'); await until('load again', () => at.asked.length === 2); await app.loaded(); assert.equal(await written(), '');
    }),
  ]);
});
