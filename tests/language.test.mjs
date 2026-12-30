// Every text in the language of the person, the change while everything is open, and that no site hears of it.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { EXE, launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

const home = process.env.CFFIXED_USER_HOME = temporary('home');
const crates = new URL('../crates/', import.meta.url).pathname;

/** The texts of the locale files, as `[{ es, en }]`. Each line is a name, or a language with its text in quotes. */
const texts = fs.readdirSync(crates).flatMap(crate => {
  const folder = path.join(crates, crate, 'locales');
  if (!fs.existsSync(folder)) return [];
  return fs.readdirSync(folder).flatMap(file => {
    const all = []; let now = {};
    for (const line of fs.readFileSync(path.join(folder, file), 'utf8').split('\n')) {
      const [, language, text] = line.match(/^\s+(es|en): (".*")$/) ?? [];
      if (language) now[language] = JSON.parse(text); else now = {};
      if (now.es !== undefined && now.en !== undefined) { all.push(now); now = {}; }
    }
    return all;
  });
});
const shape = text => new RegExp(`^${text.split(/%\{\w+\}/).map(part => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.+')}$`, 's');
const shapes = Object.fromEntries(['es', 'en'].map(one => [one, texts.map(t => t[one]).filter(t => /\p{L}/u.test(t.replace(/%\{\w+\}/g, ''))).map(shape)]));
const says = (language, text) => shapes[language].some(one => one.test(text));
/** The name of a language is in the language itself. The glass of a field that searches is of macOS, in the language that it gave to this run. */
const others = ['Español', 'English', 'Search'];
const foreign = (all, language) => [...new Set(all)].filter(text => !others.includes(text)).filter(text => language === 'en' && /[áéíóúñ¿¡]/i.test(text) || says(language === 'en' ? 'es' : 'en', text) && !says(language, text));

const article = 'The fog comes in through the valley before the sun is up and stays until noon. '.repeat(30);
let web, heard;
before(async () => {
  web = await listen((q, s) => {
    const { pathname } = new URL(q.url, 'http://x');
    if (pathname === '/heard') heard = q.headers['accept-language'];
    if (pathname === '/broken') return q.socket.destroy();
    if (pathname === '/file.zip') return s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': 'attachment; filename="file.zip"' }).end(Buffer.alloc(2000));
    const body = pathname === '/article' ? `<title>Harbour</title><article><h1>Harbour</h1>${`<p>${article}</p>`.repeat(4)}</article>`
      : pathname === '/windows' ? `<title>W</title><script>window.open('/a')</script>` : `<title>A</title><a href=/b style="position:absolute;left:0;top:0;width:200px;height:40px">b</a>`;
    s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(body);
  });
});
after(() => web.close());
const at = p => `http://localhost:${web.port}${p}`;

const extension = () => {
  const folder = temporary('extension');
  fs.writeFileSync(path.join(folder, 'manifest.json'), JSON.stringify({ manifest_version: 3, name: 'Lens', description: 'Zooms', version: '1.4', permissions: ['storage', 'tabs', 'cookies'], action: {} }));
  return folder;
};
const all = async app => { const { menu, windows } = await app.send('texts'); return [...menu, ...windows.flat()]; };
const dialog = app => until('question', async () => (await app.state()).dialog);
const go = async (app, p) => { await app.send(`do go ${at(p)}`); await app.loaded(at(p)); };

/** Goes everywhere in a run with a home of its own, and returns what each place says. */
async function visit(app) {
  const places = {}, look = async (name, ...more) => { places[name] = [...await all(app), ...more]; };
  const ask = async name => { const { title, detail, buttons } = await dialog(app); await look(name, title, detail, ...buttons); await app.send('close-sheet'); await sleep(100); };
  for (const step of [1, 2, 3]) { await look(`welcome ${step}`); if (step < 3) await app.send(`inner press ${(await app.send('inner')).controls.map(c => c.button).find(b => ['Siguiente', 'Next'].includes(b))}`); }
  await app.send(`do install-extension ${extension()}`);
  const { title, detail, buttons } = await dialog(app); await look('install', title, detail, ...buttons); await app.send(`answer ${buttons[0]}`);
  await until('extension', async () => (await app.state()).extensions.length);
  await app.send('do go bruma://extensions'); await look('extensions');
  await go(app, '/a'); await look('page', ...(await app.state()).bar);
  await app.send('page-menu 20 20'); places.right = await until('menu', async () => { const { menu } = await app.send('page-menu'); return menu.length && menu; });
  await app.send('do show-site'); await look('site'); await app.send('do show-site');
  await app.send('do keep-page'); await look('star'); await app.send('bookmarks done');
  await app.send('do toggle-bookmark-bar'); await app.send('do show-bookmarks'); await look('bookmarks');
  await app.send('do find'); await app.send('find zzz'); await sleep(200); await look('find');
  await app.send('type zz'); await look('suggestions'); await app.send('key escape');
  await app.send('do search-tabs'); await look('switcher'); await app.send('do search-tabs');
  await app.send('do group-tab 0'); await app.send(`do edit-group ${(await app.state()).groups[0].id}`); await look('group');
  await app.send('do show-extensions'); await look('extensions menu'); await app.send('do show-extensions');
  await go(app, '/windows'); await until('notice', async () => (await app.state()).notice); const { notice } = await app.state(); await look('windows', notice.title, ...notice.offers);
  await app.send(`do new-tab ${at('/file.zip')}`); await until('file', async () => (await app.state()).downloads[0]?.state === 'done'); await app.send('do toggle-download-list'); await look('download list'); await app.send('do toggle-download-list');
  await app.send('do go bruma://downloads'); await look('downloads');
  await app.send('do go bruma://history'); await look('history'); await app.send('do ask-to-clear-history'); await ask('clear history');
  await app.send('do new-tab'); await look('new tab'); await app.send('do edit-tile'); await ask('tile');
  await app.send('do new-private-tab'); await look('private');
  await app.send(`do new-tab ${at('/article')}`); await app.loaded(at('/article')); await app.send('do toggle-reader'); await until('article', async () => (await app.state()).reading); await sleep(300);
  await app.send('do show-reader-look'); await look('reader', await app.send('reader document.querySelector("header p").innerText').then(r => r.js));
  await app.send(`do new-tab ${at('/broken')}`); await until('error', async () => (await app.state()).tabs.at(-1).title && await app.js('!!document.querySelector("button")') === '1'); await look('error', ...(await app.js('document.body.innerText')).split('\n'), await app.js('document.title'));
  await app.send('do show-settings'); await look('settings'); await app.send('do show-import'); await look('import'); await app.send('do show-usage'); await sleep(300); await look('usage');
  return places;
}
const everywhere = language => launch({ profile: temporary('profile'), extensions: temporary('extensions'), welcome: true, language });

test('Every place speaks one language', { concurrency: 2 }, async t => {
  await Promise.all(['en', 'es'].map(language => t.test(language, async () => {
    const app = await everywhere(language);
    try {
      const other = language === 'en' ? 'es' : 'en', places = await visit(app); let found = 0;
      for (const [name, said] of Object.entries(places)) {
        assert.deepEqual(foreign(said, language), [], name); found += foreign(said, other).length;
      }
      // The way to look for them finds something: as the other language almost all of it is strange.
      assert.ok(found > 1000, `${found}`);
      assert.ok(places.right.includes(language === 'en' ? 'Copy Link' : 'Copiar enlace'), places.right.join());
      assert.ok(places['new tab'].includes(language === 'en' ? 'New tab' : 'Nueva pestaña')); assert.ok(places.page.includes(language === 'en' ? 'File' : 'Archivo'));
    } finally { await app.kill(); }
  })));
});

test('It changes with everything open, and stays the next time', async t => {
  const profile = temporary('profile'), app = await launch({ profile }, at('/a')); t.after(() => app.kill());
  await app.loaded(at('/a'));
  await app.send('do keep-page'); await app.send('bookmarks done'); await app.send('do toggle-bookmark-bar');
  await app.send(`do new-tab ${at('/broken')}`); await until('error', () => app.js('!!document.querySelector("button")').then(has => has === '1', () => false));
  await app.send(`do new-tab ${at('/article')}`); await app.loaded(at('/article')); await app.send('do toggle-reader'); await until('article', async () => (await app.state()).reading); await sleep(300);
  for (const page of ['downloads', 'history']) await app.send(`do go bruma://${page}`);
  await app.send('do new-private-tab'); await app.send('do new-tab');
  for (const window of ['bookmarks', 'usage', 'import', 'settings']) await app.send(`do show-${window}`);
  const open = (await app.send('texts')).windows.length;
  assert.deepEqual(foreign(await all(app), 'es'), []);
  const check = async (language, tabs) => {
    const { windows } = await app.send('texts'); assert.equal(windows.length, open, 'the same windows');
    // The page that did not open says it again once it fails again. The window with the usage does not read while another one covers it.
    let strange; await until('everything', async () => await app.send('do show-usage') && !(strange = foreign(await all(app), language)).length, 5000).catch(() => assert.deepEqual(strange, []));
    const now = await app.state(); const said = await all(app); for (const title of tabs) assert.ok(said.includes(title), title); const met = [];
    for (let index = 0; index < now.tabs.length; index++) {
      await app.send(`do select-tab ${index}`); assert.deepEqual(foreign(await all(app), language), [], `tab ${index}`);
      if (now.tabs[index].url === at('/broken')) met.push('broken') && await until('error again', async () => foreign([await app.js('document.title'), ...(await app.js('document.body.innerText')).split('\n')], language).length === 0 && (await app.js('document.body.innerText')).length > 20);
      if ((await app.state()).reading) met.push('reader') && await until('the reader', async () => (language === 'en' ? /min read/ : /minutos de lectura/).test((await app.send('reader document.querySelector("header p").innerText')).js));
    }
    assert.deepEqual(met, ['broken', 'reader']);
    await app.send(`do select-tab ${now.tabs.length - 1}`);
  };
  await app.send('texts press English'); await sleep(200); await check('en', ['History', 'Downloads', 'New tab']);
  await app.send('texts press Same as system'); await sleep(200); await check('es', ['Historial', 'Descargas', 'Nueva pestaña']);
  await app.send('texts press English'); await sleep(200); await check('en', ['History']); await app.quit();
  assert.equal(JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))).language, 'en');
  const again = await launch({ profile });
  try { assert.deepEqual(foreign(await all(again), 'en'), []); assert.ok((await all(again)).includes('File')); } finally { await again.kill(); }
});

test('Sites hear the languages of the system, whatever Bruma speaks', async () => {
  // With another name its preferences are not the ones of the person. The language is one that this Mac does not have.
  const name = 'app.bruma.language-test', folder = temporary('app'), app = path.join(folder, 'Bruma.app');
  execFileSync('/bin/cp', ['-R', EXE.replace(/\/Contents\/.*/, ''), app]);
  execFileSync('/usr/bin/plutil', ['-replace', 'CFBundleIdentifier', '-string', name, path.join(app, 'Contents/Info.plist')]);
  execFileSync('/usr/bin/codesign', ['--force', '--sign', '-', app], { stdio: 'ignore' });
  const exe = path.join(app, 'Contents/MacOS/bruma'), { CFFIXED_USER_HOME, ...env } = process.env;
  const system = JSON.parse(execFileSync('/bin/sh', ['-c', 'defaults export -g - | plutil -extract AppleLanguages json -o - -'], { env })), base = tag => tag.trim().split(/[-;]/)[0];
  const other = ['fr-FR', 'it-IT', 'de-DE', 'pt-BR', 'ja-JP', 'ko-KR'].find(tag => !system.some(own => base(own) === base(tag)));
  const ask = async config => {
    delete process.env.CFFIXED_USER_HOME; const starts = launch(config); process.env.CFFIXED_USER_HOME = home; const run = await starts;
    try { await go(run, '/heard'); return { header: heard, own: await run.js('navigator.language'), all: await run.js('navigator.languages.join()') }; } finally { await run.kill(); }
  };
  execFileSync('/usr/bin/defaults', ['write', name, 'AppleLanguages', '-array', other], { env });
  try {
    const [spanish, english] = [await ask({ exe, language: 'es' }), await ask({ exe, language: 'en' })];
    assert.deepEqual(spanish, english); assert.ok(!Object.values(spanish).join().split(',').map(base).includes(base(other)), JSON.stringify(spanish));
    assert.equal(spanish.own.split('-')[0], system[0].split('-')[0]); assert.ok(spanish.header.startsWith(spanish.own.split('-')[0]), spanish.header);
  } finally { execFileSync('/usr/bin/defaults', ['delete', name], { env }); }
});
