// The button of the Chrome Web Store as a person uses it, with a store made here that asks its pages what the real one asks. Nothing reaches the network.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { createHash, generateKeyPairSync, sign } from 'node:crypto'; import { execFileSync } from 'node:child_process';
import { launch, sleep, temporary, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

const work = temporary('store-work'), sha256 = data => createHash('sha256').update(data).digest(), spki = key => key.export({ type: 'spki', format: 'der' });
const publisher = generateKeyPairSync('ec', { namedCurve: 'P-256' });

const number = n => { const bytes = []; for (; n > 127; n = Math.floor(n / 128)) bytes.push(n % 128 | 128); return Buffer.from([...bytes, n]); };
/** A field with bytes, as Protocol Buffers writes it. */
const field = (which, bytes) => Buffer.concat([number(which * 8 + 2), number(bytes.length), bytes]);
const start = header => { const b = Buffer.alloc(12); b.write('Cr24'); b.writeUInt32LE(3, 4); b.writeUInt32LE(header.length, 8); return b; };
const crx = (zip, id, author, by = publisher) => {
  const own = field(1, id), length = Buffer.alloc(4); length.writeUInt32LE(own.length); const signed = Buffer.concat([Buffer.from('CRX3 SignedData\0'), length, own, zip]);
  const proof = ({ publicKey, privateKey }) => Buffer.concat([field(1, spki(publicKey)), field(2, sign('sha256', signed, privateKey))]);
  const header = Buffer.concat([field(2, proof(author)), ...by ? [field(3, proof(by))] : [], field(10000, own)]); return Buffer.concat([start(header), header, zip]);
};
const extension = name => {
  const author = generateKeyPairSync('rsa', { modulusLength: 2048 }), bytes = sha256(spki(author.publicKey)).subarray(0, 16);
  const zip = version => {
    const d = fs.mkdtempSync(path.join(work, 'files-')); fs.writeFileSync(path.join(d, 'content.js'), 'document.documentElement.dataset.mark = chrome.runtime.getManifest().version;');
    fs.writeFileSync(path.join(d, 'manifest.json'), JSON.stringify({ manifest_version: 3, name, version, permissions: ['tabs'], host_permissions: ['*://*/*'], content_scripts: [{ matches: ['*://*/*'], js: ['content.js'], run_at: 'document_end' }] }));
    execFileSync('zip', ['-qr', `${d}.zip`, '.'], { cwd: d }); return fs.readFileSync(`${d}.zip`);
  };
  return { name, id: [...bytes.toString('hex')].map(digit => String.fromCharCode(97 + parseInt(digit, 16))).join(''), bytes, author, pack: (version, by) => crx(zip(version), bytes, author, by) };
};

const offered = new Map(), asked = []; let web, google;
const offer = ({ id }, version, bytes) => { offered.set(id, { version, bytes }); };
const requests = ({ id }) => asked.filter(url => url.includes(id)).length;
const answer = (q, s) => {
  asked.push(q.url); const url = new URL(q.url, 'http://x'), [, host, ...rest] = url.pathname.split('/');
  if (host === 'clients2.google.com') {
    const id = /^id=([a-p]{32})&uc$/.exec(url.searchParams.get('x'))?.[1], now = offered.get(id); s.setHeader('content-type', 'text/xml');
    return s.end(`<?xml version="1.0" encoding="UTF-8"?><gupdate xmlns="http://www.google.com/update2/response" protocol="2.0" server="prod"><daystart elapsed_days="7000" elapsed_seconds="1"/>${now ? `<app appid="${id}" status="ok"><updatecheck codebase="https://clients2.googleusercontent.com/crx/${id}/${now.version}.crx" hash_sha256="${sha256(now.bytes).toString('hex')}" size="${now.bytes.length}" status="ok" version="${now.version}"/></app>` : `<app appid="${id}" status="error-unknownApplication"/>`}</gupdate>`);
  }
  const now = offered.get(rest[1]); if (host !== 'clients2.googleusercontent.com' || !now?.bytes || now.isGone) return s.writeHead(404).end(); s.end(now.bytes);
};

/** As the real page: it needs the API to turn its button on, asks what is installed to choose which one shows, and reads `lastError` in the callback. */
const page = (body = '') => `<!doctype html><title>store</title><body><button id=add disabled style="width:200px;height:50px">Add</button><button id=remove hidden style="width:200px;height:50px">Remove</button><p id=said></p>${body}<script>
  const id = location.pathname.split('/').pop(), $ = name => document.getElementById(name), say = text => { $('said').textContent = text; }, store = window.chrome?.webstorePrivate, all = window.chrome?.management;
  const look = () => all.getAll(list => { window.list = list; const has = list.some(one => one.id === id && one.enabled); $('add').hidden = has; $('remove').hidden = !has; });
  if (store) {
    store.isInIncognitoMode(is => { window.incognito = is; $('add').disabled = is; }); look(); all.onInstalled.addListener(look); all.onUninstalled.addListener(look);
    $('add').onclick = () => store.beginInstallWithManifest3({ id, manifest: '{}', localizedName: 'x' }, result => { if (result === '' || result === 'success') store.completeInstall(id, () => { say('added'); look(); }); else say(result + ' | Download error: ' + chrome.runtime.lastError.message); });
    $('remove').onclick = () => all.uninstall(id, { showConfirmDialog: true }, () => { say(chrome.runtime.lastError ? 'kept' : 'removed'); look(); });
  }</script>`;
const EAGER = `<script>document.dispatchEvent(new CustomEvent('bruma-store-ask', { detail: JSON.stringify({ number: 1, call: 'install', id }) })); window.webkit?.messageHandlers?.store?.postMessage(JSON.stringify({ call: 'install', id }));</script>`;
const ARTICLE = `<article><h1>About</h1>${'<p>The long words of somebody who explains, with commas, what this extension does for whoever reads it, one day after the other, until there is enough to read.</p>'.repeat(20)}</article>`;
before(async () => {
  google = await listen(answer);
  web = await proxy((q, s) => {
    s.setHeader('content-type', 'text/html'); const { host } = q.headers; if (host === 'store.test') return s.end(page(q.url.startsWith('/detail/long/') ? ARTICLE : '') + (q.url.startsWith('/detail/eager/') ? EAGER : ''));
    s.end(`<!doctype html><title>${host}</title><body>hola${q.url.length > 1 ? `<iframe src="http://store.test${q.url}"></iframe>` : ''}`);
  });
});
after(() => { web.close(); google.close(); });

const ADD = 'Instalar esta extensión en Bruma';
const at = ({ id }, name = 'some-name') => `http://store.test/detail/${name}/${id}`;
const visit = async (app, url, how = 'new-tab') => { await app.send(`do ${how} ${url}`); await app.loaded(url); };
const dialog = app => until('dialog', async () => (await app.state()).dialog);
const answers = (app, title) => until(`button ${title}`, () => app.send(`answer ${title}`).then(() => true, () => false));
const said = (app, what) => until(`the page says ${what}`, async () => { const text = await app.js('document.getElementById("said").textContent'); return what.test(text) && text; });
const installed = async app => (await app.state()).extensions.map(({ id, version }) => [id, version]);
const press = async (app, which = 'add') => { await until(`button ${which}`, () => app.js(`String(!document.getElementById("${which}").disabled && !document.getElementById("${which}").hidden)`).then(on => on === 'true')); await app.click(`#${which}`); };
const has = async (app, text) => (await app.send('texts')).windows.flat().includes(text);
const packages = store => fs.existsSync(store) ? fs.readdirSync(store).filter(name => name.startsWith('package-')) : [];
const nothing = async (app, one, why) => { await sleep(700); assert.equal((await app.state()).dialog, null, `${why}: no question`); assert.equal(requests(one), 0, `${why}: nobody asked the store`); };
const own = (app, call, frame = 'window') => app.send(`own-world return await Promise.race([${frame}.webkit.messageHandlers.store.postMessage(JSON.stringify(${JSON.stringify(call)})), new Promise(r => setTimeout(r, 1500, "it waits for the person"))])`).then(({ js }) => js);

test('Chrome Web Store', { concurrency: 3 }, async t => {
  const check = (name, body, config = {}) => t.test(name, async () => {
    const store = temporary('store'); let app;
    try { app = await launch({ proxy: web.port, answers: google.port, extensions: store, store: { origin: 'http://store.test', publisher: sha256(spki(publisher.publicKey)).toString('hex') }, ...config }, 'http://a.test/'); await app.loaded('http://a.test/'); await body(app, store); } finally { await app?.kill(); }
  });
  const put = async (app, one, version) => { offer(one, version, one.pack(version)); await visit(app, at(one)); await press(app); await answers(app, 'Instalar'); await said(app, /added/); };
  await Promise.all([
    check('its button installs, and then removes', async (app, store) => {
      const one = extension('Faro'); offer(one, '1.2', one.pack('1.2')); await visit(app, at(one)); assert.equal(await app.js('window.list.length + String(window.incognito)'), '0false'); await press(app);
      const question = await dialog(app); assert.match(question.title, /Instalar «Faro»/); assert.match(question.detail, /1\.2/); assert.match(question.detail, /Viene de la Chrome Web Store, y Bruma comprobó su firma/); assert.match(question.detail, /todos los sitios/i); assert.doesNotMatch(question.detail, /no puede comprobar/);
      assert.deepEqual(await installed(app), [], 'not before the answer'); await answers(app, 'Instalar'); await said(app, /^added$/); assert.deepEqual(await installed(app), [[one.id, '1.2']]);
      assert.equal(packages(store).length, 1, 'the downloaded file is gone'); assert.deepEqual(JSON.parse(await app.js('JSON.stringify(window.list)')), [{ id: one.id, enabled: true, type: 'extension', name: 'Faro', version: '1.2', installType: 'normal', mayDisable: true }]);
      await visit(app, 'http://b.test/'); await until('it acts', async () => await app.js('document.documentElement.dataset.mark') === '1.2');
      await app.send('do sleep-tab 1'); await until('asleep', async () => (await app.state()).tabs[1].asleep); await app.wake(1); await app.loaded(at(one)); await until('it says so again after it slept', async () => await app.js('String(window.list?.length)') === '1');
      await press(app, 'remove'); assert.match((await dialog(app)).title, /Quitar «Faro»/); await answers(app, 'Cancelar'); await said(app, /^kept$/); assert.equal((await installed(app)).length, 1);
      await press(app, 'remove'); await answers(app, 'Quitar'); await said(app, /^removed$/); assert.deepEqual(await installed(app), []); await until('nothing left', () => !packages(store).length); assert.equal(await app.js('String(window.list.length)'), '0');
    }),
    check('no means no', async (app, store) => {
      const one = extension('Nada'); offer(one, '1.0', one.pack('1.0')); await visit(app, at(one)); await press(app); await dialog(app); assert.equal(packages(store).length, 1, 'what is there while it asks'); await answers(app, 'Cancelar');
      assert.match(await said(app, /user_cancelled/), /Download error: Cancelaste la instalación/); assert.deepEqual(await installed(app), []); assert.deepEqual(packages(store), []); assert.equal(await app.js('String(chrome.runtime.lastError)'), 'undefined', 'only while the callback runs');
      await app.js(`chrome.webstorePrivate.beginInstallWithManifest3({ id: "${one.id}", manifest: "{}" }).then(() => { window.got = "yes"; }, e => { window.got = e.message; }); 0`); await answers(app, 'Cancelar'); await until('a promise', async () => await app.js('window.got') === 'Cancelaste la instalación.');
      await press(app); await answers(app, 'Instalar'); await said(app, /added/); assert.equal((await installed(app)).length, 1);
    }),
    check('leaving the page while it asks is a no', async (app, store) => {
      const one = extension('Adiós'); offer(one, '1.0', one.pack('1.0')); await visit(app, at(one)); await press(app); await dialog(app); await app.send('do close-tab');
      await until('no question', async () => !(await app.state()).dialog); await until('no package', () => !packages(store).length); assert.deepEqual(await installed(app), []);
    }),
    ...[
      ['one that changed on its way', (one, bytes) => { bytes[bytes.length - 30] ^= 1; return bytes; }],
      ['one that the store did not sign', one => one.pack('1.0', null)],
      ['one that somebody else signed as the store', one => one.pack('1.0', generateKeyPairSync('ec', { namedCurve: 'P-256' }))],
      ['the one of another extension', () => extension('Otra').pack('1.0')],
    ].map(([what, bad]) => check(`refuses ${what}`, async (app, store) => {
      const one = extension('Trampa'), good = one.pack('1.0'); offer(one, '1.0', bad(one, Buffer.from(good))); await visit(app, at(one)); await press(app);
      assert.match(await said(app, /install_error/), /Download error: El paquete no es el que publicó la Chrome Web Store/); assert.equal((await app.state()).dialog, null, 'the page says it, and nobody else'); assert.deepEqual(await installed(app), []); assert.deepEqual(packages(store), []);
      offer(one, '1.0', good); await press(app); await answers(app, 'Instalar'); await said(app, /added/); assert.deepEqual(await installed(app), [[one.id, '1.0']]);
    })),
    check('says when the store has nothing to give', async app => {
      const one = extension('Nadie'); await visit(app, at(one)); await press(app); assert.match(await said(app, /install_error/), /La Chrome Web Store no conoce esta extensión/);
      offered.set(one.id, { version: '1.0', bytes: Buffer.from('x'), isGone: true }); await visit(app, at(one)); await press(app); assert.match(await said(app, /install_error/), /La Chrome Web Store no respondió/); assert.deepEqual(await installed(app), []);
    }),
    check('takes a newer version and refuses an older one', async (app, store) => {
      const one = extension('Reloj'), begin = () => app.js(`document.getElementById("add").onclick(); 0`); await put(app, one, '2.0'); offer(one, '1.9', one.pack('1.9')); await begin();
      assert.match(await said(app, /install_error/), /más antigua que la 2\.0/); assert.deepEqual(await installed(app), [[one.id, '2.0']]); assert.equal(packages(store).length, 1);
      offer(one, '2.0.1', one.pack('2.0.1')); await begin(); const question = await dialog(app); assert.match(question.title, /Actualizar «Reloj»/); assert.doesNotMatch(question.detail, /no puede comprobar/); await answers(app, 'Actualizar'); await said(app, /added/); assert.deepEqual(await installed(app), [[one.id, '2.0.1']]);
    }),
    check('only the store can ask', async app => {
      const one = extension('Puerta'), install = { call: 'install', id: one.id }; offer(one, '1.0', one.pack('1.0')); await visit(app, 'http://evil.test/');
      assert.equal(await app.js('typeof window.chrome?.webstorePrivate + typeof window.chrome?.management + typeof window.webkit?.messageHandlers?.store'), 'undefinedundefinedundefined');
      const shout = `document.addEventListener("bruma-store-answer", e => { window.heard = e.detail; }); document.dispatchEvent(new CustomEvent("bruma-store-ask", { detail: ${JSON.stringify(JSON.stringify({ number: 1, ...install }))} })); 0`;
      await app.js(shout); await nothing(app, one, 'an event'); assert.equal(await app.js('String(window.heard)'), 'undefined'); assert.match(await own(app, install), /only the store/); await nothing(app, one, 'even from the world of Bruma');
      assert.match(await own(app, { call: 'all' }), /only the store/); assert.equal(await has(app, ADD), false);
      await visit(app, at(one)); assert.equal(await app.js('typeof window.webkit?.messageHandlers?.store'), 'undefined', 'the store has no way of its own either'); await app.js(shout); await dialog(app); assert.equal(requests(one), 2, 'the same from the store does ask'); await answers(app, 'Cancelar'); await until('an answer', async () => /user_cancelled/.test(await app.js('String(window.heard)')));
    }),
    check('a frame cannot ask, wherever it is', async app => {
      const one = extension('Marco'), install = { call: 'install', id: one.id }, inside = 'document.querySelector("iframe").contentWindow'; offer(one, '1.0', one.pack('1.0'));
      await visit(app, `http://evil.test/detail/eager/${one.id}`); await nothing(app, one, 'the store inside another site');
      await visit(app, at(one)); await app.js(`document.body.insertAdjacentHTML("beforeend", '<iframe src="${at(one)}"></iframe>'); 0`); await until('the frame', () => app.js(`String(${inside}.document.getElementById("add") !== null)`).then(is => is === 'true'));
      assert.equal(await app.js(`typeof ${inside}.chrome?.webstorePrivate + typeof ${inside}.webkit?.messageHandlers?.store`), 'undefinedundefined');
      await app.js(`${inside}.document.dispatchEvent(new CustomEvent("bruma-store-ask", { detail: ${JSON.stringify(JSON.stringify({ number: 1, ...install }))} })); 0`); await nothing(app, one, 'an event in the frame');
      assert.match(await own(app, install, inside), /only the store/); await nothing(app, one, 'a frame of the store, even from the world of Bruma'); assert.equal(await own(app, install), 'it waits for the person'); await dialog(app); assert.equal(requests(one), 2, 'the page around it does ask'); await answers(app, 'Cancelar');
      await visit(app, at(one, 'eager')); await dialog(app); assert.equal(requests(one), 4, 'the same page on its own does ask');
    }),
    check('a page only learns about its own extension', async app => {
      const [one, other] = [extension('Una'), extension('Otra')], status = ({ id }) => app.js(`chrome.webstorePrivate.getExtensionStatus("${id}", "{}", s => { window.status1 = s; }); 0`).then(() => until('status', () => app.js('window.status1 ?? ""'))).finally(() => app.js('delete window.status1; 0'));
      await put(app, one, '1.0'); assert.equal(await status(one), 'enabled'); await visit(app, at(other)); assert.equal(await app.js('JSON.stringify(window.list)'), '[]'); assert.equal(await status(one), 'installable'); assert.equal(await status(other), 'installable');
      await app.js(`chrome.management.uninstall("${one.id}", {}, () => { window.got = chrome.runtime.lastError?.message ?? "removed"; }); 0`); assert.match(await until('an answer', () => app.js('window.got ?? ""')), /not installed/); assert.equal((await app.state()).dialog, null); assert.equal((await installed(app)).length, 1);
      await app.send(`do toggle-extension ${one.id}`); await visit(app, at(one)); assert.equal(await status(one), 'disabled'); assert.equal(await app.js('window.list.map(e => e.id + e.enabled).join()'), `${one.id}false`);
    }),
    check('a private tab installs nothing and learns nothing', async app => {
      const [one, other] = [extension('Sombra'), extension('Luz')]; await put(app, one, '1.0'); offer(other, '1.0', other.pack('1.0')); await visit(app, at(one), 'new-private-tab'); await until('incognito', async () => await app.js('String(window.incognito)') === 'true'); assert.equal(await app.js('JSON.stringify(window.list)'), '[]');
      await visit(app, at(other), 'new-private-tab'); assert.equal(await app.js('String(document.getElementById("add").disabled)'), 'true'); assert.equal(await has(app, ADD), false); await app.js('document.getElementById("add").onclick(); 0'); assert.match(await said(app, /install_error/), /no funcionan en las pestañas privadas/); await nothing(app, other, 'private');
      await assert.rejects(app.send('do install-shown-extension')); await visit(app, at(other)); assert.equal(await app.js('String(window.incognito)'), 'false'); assert.equal(await has(app, ADD), true); await press(app); assert.match((await dialog(app)).title, /Luz/);
    }),
    check('the button of Bruma does the same when the one of the page does not', async (app, store) => {
      const one = extension('Ancla'), good = one.pack('1.0'), bad = Buffer.from(good); bad[bad.length - 30] ^= 1; await visit(app, 'http://store.test/category/extensions'); assert.equal(await has(app, ADD), false); await assert.rejects(app.send('do install-shown-extension'));
      offer(one, '1.0', bad); await visit(app, at(one, 'long')); await until('with the one of the reader', async () => await has(app, ADD) && await has(app, 'Modo lectura'));
      await app.send('do install-shown-extension'); const why = await dialog(app); assert.match(why.title, /No se pudo instalar/); assert.match(why.detail, /no es el que publicó la Chrome Web Store/); assert.deepEqual(await installed(app), []); assert.deepEqual(packages(store), []); await answers(app, 'Aceptar');
      offer(one, '1.0', good); assert.equal(await has(app, ADD), true); await app.send('do install-shown-extension'); assert.match((await dialog(app)).detail, /comprobó su firma/); await answers(app, 'Cancelar'); await until('no question', async () => !(await app.state()).dialog); assert.deepEqual(await installed(app), []);
      await app.send('do install-shown-extension'); await answers(app, 'Instalar'); await until('installed', async () => (await installed(app)).length === 1); await until('it goes away', async () => !await has(app, ADD)); assert.equal(await has(app, 'Modo lectura'), true);
      await until('the page knows', async () => await app.js('String(document.getElementById("add").hidden)') === 'true'); await app.send(`do remove-extension ${one.id}`); await answers(app, 'Quitar'); await until('it comes back', () => has(app, ADD)); await until('the page knows that too', async () => await app.js('String(document.getElementById("add").hidden)') === 'false');
    }),
    check('two presses at once install once', async app => {
      const one = extension('Doble'); offer(one, '1.0', one.pack('1.0')); await visit(app, at(one));
      await app.js(`window.got = []; for (let i = 0; i < 2; i++) chrome.webstorePrivate.beginInstallWithManifest3({ id: "${one.id}", manifest: "{}" }, r => window.got.push(r)); 0`); await dialog(app); assert.equal(await app.js('window.got.join()'), 'install_in_progress');
      await answers(app, 'Instalar'); await until('both', async () => await app.js('window.got.join()') === 'install_in_progress,'); await sleep(500); assert.equal((await app.state()).dialog, null); assert.equal((await installed(app)).length, 1); assert.equal(requests(one), 2, 'one question and one download');
    }),
    check('closing the page of the store gives up the installation, and it can be asked again', async app => {
      const one = extension('Cierre'); offer(one, '1.0', one.pack('1.0'));
      await visit(app, at(one)); await press(app); await dialog(app); await app.send('do close-tab'); await until('no question', async () => !(await app.state()).dialog); assert.deepEqual(await installed(app), []);
      await visit(app, at(one)); await press(app); assert.match((await dialog(app)).title, /Cierre/); await answers(app, 'Instalar'); await until('installed', async () => (await installed(app)).length === 1);
    }),
  ]);
});
