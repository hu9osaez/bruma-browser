// Chrome extensions as a person uses them, with a small extension made here. Nothing reaches the network.
// Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process'; import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { launch, sleep, temporary, until, usage } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

const manifest = version => ({
  manifest_version: 3, name: '__MSG_name__', description: 'Test extension', version, default_locale: 'en',
  permissions: ['storage', 'tabs', 'scripting', 'declarativeNetRequest', 'notifications'], optional_permissions: ['cookies'], host_permissions: ['*://*/*'],
  background: { service_worker: 'worker.js' }, action: { default_popup: 'popup.html', default_title: 'Control' }, options_ui: { page: 'page.html', open_in_tab: true },
  content_scripts: [{ matches: ['*://*/*'], js: ['content.js'], run_at: 'document_end' }],
  web_accessible_resources: [{ resources: ['offered/*.html'], matches: ['*://*/*'] }],
  declarative_net_request: { rule_resources: [{ id: 'rules', enabled: true, path: 'rules.json' }] },
});
const files = version => ({
  'manifest.json': JSON.stringify(manifest(version)),
  '_locales/en/messages.json': JSON.stringify({ name: { message: version === '3.0' ? 'Mando' : 'Control' } }),
  'rules.json': JSON.stringify([{ id: 1, priority: 1, action: { type: 'block' }, condition: { urlFilter: '||rules.test^', resourceTypes: ['script'] } }, { id: 2, priority: 1, action: { type: 'redirect', redirect: { extensionPath: '/offered/stop.html' } }, condition: { urlFilter: '||stopped.test^', resourceTypes: ['main_frame'] } }]),
  'content.js': 'document.documentElement.dataset.control = chrome.runtime.getManifest().version;',
  'popup.html': '<!doctype html><title>pop-up</title><body style="width:200px;height:120px">hola', 'page.html': '<!doctype html><title>Control page</title><body><script src=page.js></script>', 'page.js': 'document.body.append("page " + typeof Symbol.dispose)',
  'offered/stop.html': '<!doctype html><title>Offered page</title><body>offered',
  'worker.js': `
    const own = 'w' + Math.random(), events = [], socket = new Promise(ok => { const s = new WebSocket('ws://localhost:9'); s.onclose = e => ok(e.code); });
    // Holding the windows of its own pages is what makes WebKit crash when a page is announced too early.
    const look = () => chrome.extension.getViews().map(w => { try { return w.location.href; } catch { return ''; } });
    for (const name of ['onCreated', 'onActivated', 'onRemoved', 'onUpdated']) chrome.tabs[name].addListener(() => { events.push(name); look(); });
    chrome.runtime.onInstalled.addListener(async () => { const { installs = 0 } = await chrome.storage.local.get('installs'); chrome.storage.local.set({ installs: installs + 1 }); });
    chrome.runtime.onMessage.addListener((m, from, answer) => { (async () => {
      if (m === 'who') return answer(own);
      if (m.addRules) return answer(await chrome.declarativeNetRequest.updateSessionRules(m).then(() => chrome.declarativeNetRequest.getSessionRules()));
      let garbage; for (let i = 0; i < 3e6; i++) garbage = { i };
      await new Promise(r => setTimeout(r, 300));
      answer({ socket: await socket, dispose: typeof Symbol.dispose, world: chrome.scripting.ExecutionWorld?.MAIN, agent: navigator.userAgent, events, views: look().length });
    })(); return true; });`,
});

const work = temporary('extensions');
const folder = version => { const d = path.join(work, `control-${version}`); for (const [name, text] of Object.entries(files(version))) { fs.mkdirSync(path.dirname(path.join(d, name)), { recursive: true }); fs.writeFileSync(path.join(d, name), text); } return d; };
const zip = version => { const f = path.join(work, `control-${version}.zip`); if (!fs.existsSync(f)) execFileSync('zip', ['-qr', f, '.'], { cwd: folder(version) }); return f; };
const keys = [1, 2].map(() => generateKeyPairSync('rsa', { modulusLength: 2048, publicKeyEncoding: { type: 'spki', format: 'der' }, privateKeyEncoding: { type: 'pkcs8', format: 'pem' } }));
const hash = key => createHash('sha256').update(key.publicKey).digest().subarray(0, 16);
/** As the Chrome Web Store writes it: the identity is the hash of the key that signs the package. */
const identity = [...hash(keys[0]).toString('hex')].map(digit => 'abcdefghijklmnop'[parseInt(digit, 16)]).join('');
const field = (number, data) => { const bytes = []; for (let value of [number * 8 + 2, data.length]) { for (; value > 127; value >>= 7) bytes.push(value & 127 | 128); bytes.push(value); } return Buffer.concat([Buffer.from(bytes), data]); };
const uint = value => { const b = Buffer.alloc(4); b.writeUInt32LE(value); return b; };
/** `by` signs it, and it always says that it is the one of the first key. */
const crx = (version, by = keys[0]) => {
  const signed = field(1, hash(keys[0])), archive = fs.readFileSync(zip(version)), whole = Buffer.concat([Buffer.from('CRX3 SignedData\0'), uint(signed.length), signed, archive]);
  const proof = Buffer.concat([field(1, by.publicKey), field(2, sign('sha256', whole, by.privateKey))]), header = Buffer.concat([field(2, proof), field(10000, signed)]);
  const f = path.join(work, `control-${version}-${keys.indexOf(by)}.crx`); fs.writeFileSync(f, Buffer.concat([Buffer.from('Cr24'), uint(3), uint(header.length), header, archive])); return f;
};

const html = (title, body = '') => `<!doctype html><html><title>${title}</title><body>${body}`;
let web, lists;
before(async () => {
  zip('1.0'); zip('2.0');
  web = await proxy((q, s) => q.url.startsWith('/late') ? s.setHeader('cache-control', 'max-age=999').end('late') : /\.js$/.test(q.url) ? s.setHeader('content-type', 'text/javascript').end(`document.body.dataset[${JSON.stringify(q.headers.host.split('.')[0])}] = 1`) : s.setHeader('content-type', 'text/html').end(html(q.headers.host, ['ads', 'rules', 'cdn'].map(h => `<script src="http://${h}.test/x.js"></script>`).join(''))));
  lists = await listen((q, s) => s.end('[Adblock Plus 2.0]\n||ads.test^\n'));
});
after(() => { web.close(); lists.close(); });

const only = async app => { const { extensions } = await app.state(); assert.equal(extensions.length, 1); return extensions[0]; };
const dialog = app => until('dialog', async () => (await app.state()).dialog);
const install = async (app, file) => { await app.send(`do install-extension ${file}`); await dialog(app); await app.send('answer Instalar'); await until('installed', async () => (await app.state()).extensions.some(e => e.on)); return only(app); };
const popup = async (app, code) => (await app.send(`popup ${code}`)).js;
const press = async (app, id) => { await app.send(`do press-extension ${id}`); await until('pop-up', async () => { try { return await popup(app, 'return document.readyState') === 'complete'; } catch { return false; } }); };
/** The name that the worker gave itself, another one each time that it starts. */
const who = app => popup(app, 'return Promise.race([chrome.runtime.sendMessage("who"), new Promise(r => setTimeout(r, 2000, "nobody"))])');
const restart = async (app, id) => {
  // The pop-up may go before it answers.
  const was = await who(app); assert.match(was, /^w/); await popup(app, 'chrome.runtime.reload(); return 1').catch(() => 0);
  await until('another worker', async () => { await sleep(500); try { await app.send('close-popup'); await press(app, id); const now = await who(app); return /^w/.test(now) && now !== was; } catch { return false; } });
};
const mark = app => app.js('document.documentElement.dataset.control ?? "none"');
const visit = async (app, host) => { await app.send(`do new-tab http://${host}/`); await app.loaded(`http://${host}/`); };

const make = (name, permissions, worker, more = {}) => {
  const d = fs.mkdtempSync(path.join(work, `${name}-`)), all = { 'worker.js': worker, 'popup.html': '<!doctype html><title>pop-up</title><body>hola', 'hidden.html': '<!doctype html><title>Hidden</title><body><script src=hidden.js></script>', 'hidden.js': 'localStorage.hidden = "was here";' };
  all['manifest.json'] = JSON.stringify({ manifest_version: 3, name, version: '1.0', permissions, background: { service_worker: 'worker.js' }, action: { default_popup: 'popup.html' }, ...more });
  for (const [file, text] of Object.entries(all)) fs.writeFileSync(path.join(d, file), text);
  return d;
};
const BELL = `const note = what => chrome.storage.local.get({ heard: [] }).then(({ heard }) => chrome.storage.local.set({ heard: [...heard, what] }));
  let last = Promise.resolve(); const hear = (...what) => { last = last.then(() => note(what.join(' '))); };
  chrome.notifications.onClicked.addListener(id => hear('clicked', id)); chrome.notifications.onButtonClicked.addListener((id, n) => hear('button', id, n)); chrome.notifications.onClosed.addListener((id, byUser) => hear('closed', id, byUser));`;
const heard = app => popup(app, 'return (await chrome.storage.local.get({ heard: [] })).heard.join(", ")');
const notify = (app, id, options) => popup(app, `return chrome.notifications.create("${id}", ${JSON.stringify({ type: 'basic', title: 'Hola', message: 'Llegó algo', iconUrl: 'icon.png', ...options })})`);
const bar = app => app.send('extensions-menu');
const buttons = panel => panel.controls.map(c => c.button);
const pick = (app, name) => app.send(`inner press ${name}`), choose = (app, name) => app.send(`extensions-menu ${name}`);
const add = async (app, name, more = {}) => { const { length } = (await app.state()).extensions; await app.send(`do install-extension ${make(name, ['tabs'], '', more)}`); await dialog(app); await app.send('answer Instalar'); await until(name, async () => (await app.state()).extensions.length > length); return (await app.state()).extensions.at(-1).id; };
const notices = async app => (await app.state()).notices;

// A worker hands the copy to its hidden document, after the action's user gesture is gone.
const copyWorker = `
  chrome.runtime.onMessage.addListener((message, sender, reply) => {
    if (message !== 'start') return;
    chrome.offscreen.createDocument({ url: 'hidden.html', reasons: ['CLIPBOARD'], justification: 'Copy HTML' })
      .then(() => chrome.runtime.sendMessage('copy'))
      .then(reply, e => reply({ error: e.message }));
    return true;
  });`;

function copyInHiddenPage(html) {
  chrome.runtime.onMessage.addListener((message, sender, reply) => {
    if (message !== 'copy') return;
    const results = [];
    for (const text of [' ', '  ', '', 'x']) {
      const box = document.createElement('div');
      box.contentEditable = 'true';
      box.textContent = text;
      if (text === '  ') box.style.color = 'red';
      document.body.append(box);
      const selection = getSelection(), range = document.createRange();
      range.selectNodeContents(box);
      selection.removeAllRanges();
      selection.addRange(range);
      const row = { text, active: navigator.userActivation.isActive, events: 0, left: null };
      const copy = event => {
        event.preventDefault();
        if (text === ' ') { event.clipboardData.setData('text/html', html); event.clipboardData.setData('text/plain', 'plain'); }
        if (text === '  ') box.style.color = 'blue';
        if (event.isTrusted && event.clipboardData) row.events++;
      };
      // After everybody else: what is left for WebKit to write.
      const last = event => { row.left = [...event.clipboardData.types].join(); };
      document.addEventListener('copy', copy);
      window.addEventListener('copy', last);
      row.ok = document.execCommand('copy');
      document.removeEventListener('copy', copy);
      window.removeEventListener('copy', last);
      selection.removeAllRanges();
      box.remove();
      queueMicrotask(() => { row.style = box.getAttribute('style'); });
      results.push(row);
    }
    queueMicrotask(() => reply(results));
    return true;
  });
}

// What WebKit changes when it writes the HTML itself: a custom tag at the start, an empty first block, a percentage, a comment, a handler and a letter outside ASCII.
// The end is half of a pair of UTF-16, which no clipboard can hold.
const COPIED = '<design-fragment><div style="height: 20px;"></div><div style="width: 100%; padding: 14px;" onclick="0"><!-- kept --><b>Administración</b></div></design-fragment>', HALF = '\ud83d';
for (const write of [false, true]) {
  test('offscreen copy ' + (write ? 'gives other apps the HTML as the extension wrote it' : 'still needs clipboardWrite'), async () => {
    const d = make('Copy', write ? ['offscreen', 'clipboardWrite'] : ['offscreen'], copyWorker);
    // The page of the fixture names no charset, so its script is ASCII.
    const ascii = JSON.stringify(COPIED + HALF).replace(/[^\x20-\x7e]/g, letter => '\\u' + letter.charCodeAt().toString(16).padStart(4, '0'));
    fs.writeFileSync(path.join(d, 'hidden.js'), '(' + copyInHiddenPage + ')(' + ascii + ')');
    // The run has a clipboard of its own, so this never touches the one of the Mac.
    const app = await launch({ extensions: temporary('copy') }, 'about:blank');
    try {
      const { id } = await install(app, d);
      await press(app, id);
      await app.send('clipboard before');
      const rows = JSON.parse(await popup(app, 'return JSON.stringify(await chrome.runtime.sendMessage("start"))'));
      assert.deepEqual(rows, [' ', '  ', '', 'x'].map(text => {
        const ok = write && text !== '';
        const style = text === '  ' ? (write ? 'color: blue;' : 'color: red;') : null;
        return { text, active: false, ok, events: Number(ok), left: ok ? '' : null, style };
      }));
      const copied = async () => { const { text, html } = await app.send('clipboard'); return { text, html }; };
      if (write) await until('the copy', async () => (await copied()).html);
      assert.deepEqual(await copied(), write ? { text: 'plain', html: "<meta charset='utf-8'>" + COPIED + '\ufffd' } : { text: 'before', html: null });
    } finally { await app.kill(); }
  });
}

test('Extensions', { concurrency: 3 }, async t => {
  const check = (name, body, config = {}) => t.test(name, async () => {
    const store = temporary('store'), own = { ...config }; let app; const open = async (...urls) => app = await launch({ proxy: web.port, extensions: store, ...own }, ...(urls.length ? urls : ['http://a.test/']));
    try { await open(); await app.loaded('http://a.test/'); await body(app, { store, profile: own.profile, again: async () => { await app.kill(); return open(); } }); } finally { await app?.kill(); }
  });
  await Promise.all([
    check('says what it will be able to do before it installs, and no means no', async (app, { store }) => {
      await app.send(`do install-extension ${zip('1.0')}`); const asked = await dialog(app);
      assert.match(asked.title, /Instalar «Control»/); assert.match(asked.detail, /todos los sitios/i); assert.match(asked.detail, /pestañas/i); assert.deepEqual(asked.buttons, ['Instalar', 'Cancelar']);
      assert.match(asked.detail, /Mostrarte notificaciones/);
      await app.send('answer Cancelar'); await sleep(300); const s = await app.state(); assert.deepEqual([s.extensions, s.dialog], [[], null]);
      assert.deepEqual(fs.readdirSync(store, { recursive: true }).filter(f => /worker\.js$/.test(f)), [], 'nothing of the package stays');
      const e = await install(app, zip('1.0')); assert.deepEqual([e.name, e.version, e.on], ['Control', '1.0', true]);
      await visit(app, 'b.test'); assert.equal(await mark(app), '1.0');
    }),
    check('a file that takes the place of another extension says so, with what it inherits', async app => {
      const key = Buffer.from('the same people, or so it says').toString('base64');
      const first = make('Banco', ['tabs'], '', { key }); await install(app, first); const { id } = await only(app);
      await app.send(`do install-extension ${make('Juego', [], '', { key })}`); const asked = await dialog(app);
      assert.match(asked.title, /Reemplazar «Banco» por «Juego»/); assert.match(asked.detail, /pestañas/i); assert.match(asked.detail, /sus datos y sus permisos/); assert.deepEqual(asked.buttons, ['Reemplazar', 'Cancelar']);
      await app.send('answer Cancelar'); await until('no question', async () => !(await app.state()).dialog); assert.deepEqual([(await only(app)).name, (await only(app)).id], ['Banco', id]);
      await app.send(`do install-extension ${first}`); assert.match((await dialog(app)).title, /Actualizar «Banco»/); await app.send('answer Cancelar');
    }),
    check('the question stays when a tab opens behind it', async app => {
      await app.send(`do install-extension ${zip('1.0')}`); await dialog(app); await app.send('do new-tab http://b.test/'); await app.loaded('http://b.test/');
      assert.match((await dialog(app)).title, /Control/); await app.send('answer Instalar'); await until('installed', async () => (await app.state()).extensions.length === 1);
    }),
    check('its button opens its pop-up, shows its badge, and its worker finds what WebKit lacks', async app => {
      const { id } = await install(app, folder('1.0')); await press(app, id); assert.equal(await popup(app, 'return document.body.innerText.trim()'), 'hola');
      await popup(app, 'return chrome.action.setBadgeText({ text: "7" })'); await until('badge', async () => (await only(app)).badge === '7');
      const r = JSON.parse(await popup(app, 'return JSON.stringify(await chrome.runtime.sendMessage(1))'));
      assert.deepEqual([r.socket, r.dispose, r.world], [1006, 'symbol', 'MAIN']); assert.match(r.agent, /Chrome\/\d+/);
      assert.deepEqual(JSON.parse(await popup(app, 'return JSON.stringify([typeof Symbol.dispose, chrome.scripting.ExecutionWorld?.MAIN])')), ['symbol', 'MAIN']);
      assert.ok((await only(app)).memory_mb > 1); assert.doesNotMatch(await app.js('navigator.userAgent'), /Chrome/, 'only extensions say Chrome');
      await app.send('close-popup'); await assert.rejects(popup(app, 'return 1'), /no pop-up is open/); await press(app, id);
    }),
    check('it neither runs in a private tab nor knows that there is one', async app => {
      const { id } = await install(app, zip('1.0')); await visit(app, 'b.test'); await until('it runs', async () => await mark(app) === '1.0');
      await app.send('do new-private-tab http://hidden.test/'); await app.loaded('http://hidden.test/'); await sleep(500); assert.equal(await app.js('document.documentElement.dataset.control ?? "nothing"'), 'nothing');
      await assert.rejects(app.send(`do press-extension ${id}`), /cannot be pressed now/); await app.send('do select-tab 1'); await press(app, id);
      const all = JSON.parse(await popup(app, 'return JSON.stringify((await chrome.tabs.query({})).map(t => [t.url, t.index, t.active]))'));
      assert.deepEqual(all, [['http://a.test/', 0, false], ['http://b.test/', 1, true]]);
    }),
    check('a permission that WebKit does not know is one that it does not have', async app => {
      const { id } = await install(app, zip('1.0')); await press(app, id); const has = name => popup(app, `const wanted = { permissions: ["${name}"] }; return [await chrome.permissions.contains(wanted), await new Promise(answer => chrome.permissions.contains(wanted, answer))].join()`);
      assert.equal(await has('privacy'), 'false,false'); assert.equal(await has('tabs'), 'true,true');
    }),
    check('shows notifications with its name, and hears what the person does with them', async app => {
      const { id } = await install(app, make('Campana', ['notifications', 'storage'], BELL)); await press(app, id); assert.equal((await notices(app)).asked, false, 'macOS does not ask before the first one');
      assert.equal(await notify(app, 'one', { buttons: [{ title: 'Abrir' }, { title: 'Luego' }] }), 'one'); const { asked, open: [first] } = await notices(app);
      assert.deepEqual([asked, first.title, first.from, first.body, first.buttons], [true, 'Hola', 'Campana', 'Llegó algo', ['Abrir', 'Luego']]);
      assert.equal(await popup(app, 'return String(await chrome.notifications.update("one", { message: "Otra cosa" })) + await chrome.notifications.update("none", { message: "x" })'), 'truefalse'); assert.equal((await notices(app)).open[0].body, 'Otra cosa');
      await notify(app, 'two'); await notify(app, 'three'); assert.equal(await popup(app, 'return Object.keys(await chrome.notifications.getAll()).sort().join()'), 'one,three,two');
      await app.send(`notice 1 ${id}/one`); await app.send(`notice close ${id}/two`); assert.equal(await popup(app, 'return String(await chrome.notifications.clear("three"))'), 'true');
      await until('what it heard', async () => (await heard(app)).split(', ').length >= 4); const all = await heard(app);
      assert.match(all, /button one 1/); assert.match(all, /closed one true/); assert.match(all, /closed two true/); assert.match(all, /closed three false/); assert.deepEqual((await notices(app)).open, []);
      await notify(app, 'four'); await app.send('close-popup'); await app.send(`do toggle-extension ${id}`); await until('no notices', async () => !(await notices(app)).open.length);
    }),
    check('an extension has an end for its notifications', async app => {
      const { id } = await install(app, make('Campana', ['notifications', 'storage'], BELL)); await press(app, id);
      assert.equal(await popup(app, 'for (let n = 0; n < 55; n++) await chrome.notifications.create("n" + n, { type: "basic", title: "x".repeat(5000), message: "m" }); return Object.keys(await chrome.notifications.getAll()).length'), '50');
      const { open } = await notices(app); assert.deepEqual([open[0].key, open.at(-1).key, open[0].title.length], [`${id}/n5`, `${id}/n54`, 1000]); await until('what it heard', async () => /closed n4 false/.test(await heard(app)));
      assert.match(await popup(app, 'return chrome.notifications.create("x".repeat(501), { type: "basic", title: "t", message: "m" }).then(() => "open", e => e.message)'), /500 characters/);
    }),
    check('hears a click on a notification after it went to rest', async app => {
      const { id } = await install(app, make('Campana', ['notifications', 'storage'], BELL)); await press(app, id); await notify(app, 'late'); await app.send('close-popup');
      await until('rest', async () => (await only(app)).memory_mb == null, 100_000); await app.send(`notice click ${id}/late`); await sleep(1000); await press(app, id);
      await until('the click', async () => /clicked late/.test(await heard(app)));
    }),
    check('opens one hidden page of its own, which counts in its memory', async app => {
      const { id } = await install(app, make('Taller', ['offscreen'], '')); await press(app, id); const open = url => popup(app, `return Promise.race([chrome.offscreen.createDocument({ url: ${JSON.stringify(url)}, reasons: ["DOM_PARSER"], justification: "x" }).then(() => "open", e => e.message), new Promise(r => setTimeout(r, 5000, "no answer"))])`);
      const has = () => popup(app, 'return String(await chrome.offscreen.hasDocument())'); assert.equal(await has(), 'false');
      for (const foreign of ['http://b.test/', `webkit-extension://${'a'.repeat(32)}/hidden.html`]) { assert.match(await open(foreign), /has to be a page of the extension/); assert.equal(await has(), 'false', foreign); }
      assert.equal(await open('hidden.html'), 'open'); assert.match(await open('hidden.html'), /single offscreen/); assert.equal(await has(), 'true'); assert.equal(await popup(app, 'return localStorage.hidden'), 'was here', 'it has the storage of the extension');
      assert.equal(await popup(app, 'return (await chrome.runtime.getContexts({ contextTypes: ["OFFSCREEN_DOCUMENT"] })).map(c => c.documentUrl).join()'), `webkit-extension://${id}/hidden.html`); assert.equal((await app.state()).tabs.length, 1, 'nobody sees it');
      await app.send('close-popup'); await sleep(65_000); assert.ok((await only(app)).memory_mb > 1, 'also while the worker rests');
      await press(app, id); await popup(app, 'return chrome.offscreen.closeDocument()'); assert.equal(await has(), 'false'); await app.send('close-popup'); await until('rest', async () => (await only(app)).memory_mb == null, 100_000);
    }),
    check('its hidden page cannot leave it', async app => {
      const d = make('Taller', ['offscreen'], ''); fs.writeFileSync(path.join(d, 'hidden.js'), 'localStorage.tries = (+localStorage.tries || 0) + 1; location.href = "http://b.test/";'); const { id } = await install(app, d); await press(app, id);
      await popup(app, 'return chrome.offscreen.createDocument({ url: "hidden.html", reasons: ["DOM_PARSER"], justification: "x" })'); await sleep(1000);
      assert.equal(await popup(app, 'return localStorage.tries + (await chrome.runtime.getContexts({ contextTypes: ["OFFSCREEN_DOCUMENT"] })).map(c => c.documentUrl).join()'), `1webkit-extension://${id}/hidden.html`);
    }),
    check('works with what WebKit does not have, and does not see what Bruma uses', async app => {
      const { id } = await install(app, make('Curiosa', ['tabs', 'webNavigation'], `chrome.runtime.onUpdateAvailable.addListener(() => 0); chrome.webNavigation.onReferenceFragmentUpdated.addListener(() => 0); chrome.action.setBadgeTextColor({ color: '#fff' });
        const moves = []; chrome.webNavigation.onHistoryStateUpdated.addListener(({ url }) => moves.push(url), { url: [{ hostSuffix: '.test', pathPrefix: '/here' }] }); chrome.runtime.onMessage.addListener((m, from, answer) => { answer(moves.join()); });
        setTimeout(() => { globalThis.browser = new Proxy({}, { get() {} }); });`, { host_permissions: ['*://*/*'] })); await sleep(500);
      await app.js('history.pushState(null, "", "/other"); 1'); await sleep(300); await app.js('history.pushState(null, "", "/here/2"); 1'); await sleep(500); await press(app, id);
      assert.equal(await popup(app, 'return chrome.runtime.sendMessage(1)'), 'http://a.test/here/2'); assert.equal(await popup(app, 'return (await chrome.tabs.query({})).map(tab => tab.groupId).join()'), '-1');
      assert.equal(await popup(app, 'return typeof chrome.notifications + typeof chrome.offscreen'), 'undefinedundefined', 'only who asked for them'); const messages = '{ permissions: ["nativeMessaging"] }';
      assert.equal(await popup(app, `return [await chrome.permissions.contains(${messages}), await chrome.permissions.request(${messages}), (await chrome.permissions.getAll()).permissions.includes("nativeMessaging")].join()`), 'false,false,false');
      assert.equal(await popup(app, 'return chrome.runtime.sendNativeMessage("com.other", {}).then(() => "found", () => "none")'), 'none');
    }),
    check('without a worker there is no background, also with its hidden page open', async app => {
      const { id } = await install(app, make('Quieta', ['offscreen'], '', { background: undefined })); await press(app, id);
      await popup(app, 'return chrome.offscreen.createDocument({ url: "hidden.html", reasons: ["DOM_PARSER"], justification: "x" })');
      const contexts = () => popup(app, 'return (await chrome.runtime.getContexts({})).map(c => c.contextType).sort().join()'); await until('the hidden page', async () => (await contexts()).includes('OFFSCREEN_DOCUMENT')); await sleep(1000); assert.doesNotMatch(await contexts(), /BACKGROUND/);
    }),
    check('what Bruma does not offer yet stays in its details after a new permission', async app => {
      const { id } = await install(app, make('Historia', ['storage', 'history'], '', { optional_permissions: ['cookies'] })), says = async () => (await app.send('inner')).texts.some(text => /todavía no ofrece:.*historial/s.test(text));
      await app.send('do manage-extensions'); await app.send('inner press Detalles de Historia'); assert.ok(await says()); await press(app, id);
      await popup(app, 'chrome.permissions.request({ permissions: ["cookies"] }); return 1'); await dialog(app); await app.send('answer Permitir');
      // The question may close the pop-up, and a press closes one that is open.
      await until('cookies', async () => { try { return await popup(app, 'return chrome.permissions.contains({ permissions: ["cookies"] })'); } catch { await app.send(`do press-extension ${id}`); await sleep(500); } });
      await app.send('close-popup').catch(() => 0); assert.ok(await says());
    }),
    check('an extension that cannot be taken off the list stays as it was', async (app, { store, again }) => {
      const { id } = await install(app, zip('1.0')), wall = path.join(store, 'extensions.new'); fs.mkdirSync(wall); await app.send(`do remove-extension ${id}`); await dialog(app); await app.send('answer Quitar'); await sleep(1000);
      const { on } = await only(app); assert.equal(on, true); assert.ok(fs.readdirSync(store, { recursive: true }).some(f => /^package-.*worker\.js$/.test(f)));
      fs.rmdirSync(wall); app = await again(); await app.loaded('http://a.test/'); assert.equal((await only(app)).id, id); assert.equal(await mark(app), '1.0');
    }),
    check('one that was updated while it was off opens at once', async app => {
      const { id } = await install(app, crx('1.0')); await app.send(`do toggle-extension ${id}`); await app.send(`do install-extension ${crx('2.0')}`); await dialog(app); await app.send('answer Actualizar');
      await until('the new version', async () => (await only(app)).version === '2.0'); const then = Date.now(); await app.send(`do toggle-extension ${id}`); await press(app, id); assert.ok(Date.now() - then < 2500, `${Date.now() - then} ms`);
    }),
    check('its button also closes its pop-up', async app => {
      const { id } = await install(app, zip('1.0')); const isOpen = () => popup(app, 'return 1').then(() => true, e => /no pop-up is open/.test(e.message) ? false : e);
      for (const open of [true, false, true]) { await app.send(`do press-extension ${id}`); await until(`open: ${open}`, async () => await isOpen() === open); }
    }),
    check('keeps its data when it restarts itself and when Bruma restarts', async (app, { again }) => {
      const { id } = await install(app, zip('1.0')); await press(app, id); await popup(app, 'return chrome.storage.local.set({ mark: "kept" })');
      await restart(app, id); assert.equal(await popup(app, 'return (await chrome.storage.local.get("mark")).mark'), 'kept');
      app = await again(); await app.loaded('http://a.test/'); assert.equal((await app.state()).dialog, null); assert.equal((await only(app)).id, id); assert.equal(await mark(app), '1.0', 'it is there for the first page');
      await press(app, id); assert.equal(await popup(app, 'return (await chrome.storage.local.get("mark")).mark'), 'kept');
    }),
    check('keeps its data when the person deletes the one of all sites', async app => {
      const databases = 'return (await indexedDB.databases()).map(d => d.name).join()', make = 'await new Promise(ok => { const q = indexedDB.open("notes"); q.onsuccess = () => { q.result.close(); ok(); }; }); localStorage.setItem("mark", "kept"); return 1';
      const { id } = await install(app, zip('1.0')); await press(app, id); await popup(app, make); await app.js('localStorage.setItem("mark", "gone"); document.cookie = "a=1; max-age=999"; 0');
      const sites = async () => (await app.send('site-data')).sites; await until('the data of the site', async () => (await sites()).join() === 'a.test');
      await app.send('do clear-data'); await until('nothing', async () => !(await sites()).length); await app.send('close-popup'); await visit(app, 'a.test'); assert.equal(await app.js('localStorage.getItem("mark") + document.cookie'), 'null');
      await press(app, id); assert.equal(await popup(app, databases), 'notes'); assert.equal(await popup(app, 'return localStorage.getItem("mark")'), 'kept');
    }, { keeps_data: true }),
    check('removing one deletes what its pages kept too, and installing it again starts from nothing', async app => {
      const kept = 'return localStorage.getItem("mark") + " " + (await indexedDB.databases()).length';
      const { id } = await install(app, zip('1.0')); await press(app, id); await popup(app, 'await new Promise(ok => { const q = indexedDB.open("notes"); q.onsuccess = () => { q.result.close(); ok(); }; }); localStorage.setItem("mark", "kept"); return 1');
      assert.equal(await popup(app, kept), 'kept 1'); await app.send('close-popup'); await app.send(`do remove-extension ${id}`); await dialog(app); await app.send('answer Quitar'); await until('removed', async () => !(await app.state()).extensions.length);
      await sleep(1500); await install(app, zip('1.0')); await press(app, id); assert.equal(await popup(app, kept), 'null 0');
    }, { keeps_data: true }),
    check('what its pages kept is not in any file after it is removed, not even what WebKit had deleted', async (app, { store }) => {
      const { id } = await install(app, zip('1.0')); await press(app, id);
      await popup(app, `const all = kind => (kind + "-mark! ").repeat(300); localStorage.setItem("a", all("text")); localStorage.setItem("b", all("text")); localStorage.removeItem("b"); await chrome.storage.local.set({ a: all("own") });
        const db = await new Promise(ok => { const q = indexedDB.open("notes"); q.onupgradeneeded = () => q.result.createObjectStore("all"); q.onsuccess = () => ok(q.result); }), t = db.transaction("all", "readwrite"); t.objectStore("all").put(all("base"), "a"); await new Promise(ok => { t.oncomplete = ok; }); db.close();
        await (await caches.open("kept")).put("https://a.test/", new Response(all("cache"))); return 1`.replaceAll('\n', ' '));
      const kinds = ['text', 'own', 'base', 'cache'], has = (bytes, kind) => ['utf8', 'utf16le'].some(as => bytes.includes(Buffer.from(`${kind}-mark!`, as)));
      const left = () => { const found = new Set(); for (const f of fs.readdirSync(store, { recursive: true, withFileTypes: true })) if (f.isFile()) try { const bytes = fs.readFileSync(path.join(f.parentPath, f.name)); kinds.filter(kind => has(bytes, kind)).forEach(kind => found.add(kind)); } catch (e) { if (e.code !== 'ENOENT') throw e; /* WebKit is removing it */ } return [...found].sort(); };
      await until('the marks', () => left().length === kinds.length); await app.send('close-popup'); await app.send(`do remove-extension ${id}`); await dialog(app); await app.send('answer Quitar'); await until('removed', async () => !(await app.state()).extensions.length);
      // Less than what the page that cleans can live, and then as a person who closes Bruma.
      await sleep(3000); await app.quit(); assert.deepEqual(left(), []);
    }, { keeps_data: true }),
    check('the data that a site wrote just before the person deletes it goes away too', async app => {
      const sites = async () => (await app.send('site-data')).sites.length;
      // WebKit writes the copy of a file a second after it comes, or more. By the fourth second it is there, and the last pass is for it.
      for (let i = 0; i < 4; i++) {
        await visit(app, 'a.test'); await app.js(`localStorage.setItem("mark", "gone"); document.cookie = "a=1; max-age=999"; setTimeout(() => fetch('/late${i}'), 1200); 0`);
        await app.send('do clear-data'); await sleep(4000); await until('nothing left', async () => !await sites()); await sleep(1000); assert.equal(await sites(), 0);
      }
    }, { keeps_data: true }),
    check('the rules of an extension leave no memory behind when Bruma starts', async (app, { again }) => {
      const rules = Array.from({ length: 30_000 }, (_, i) => ({ id: i + 1, priority: 1, action: { type: 'block' }, condition: { urlFilter: `||ads${i}.test^`, initiatorDomains: [`a${i}.test`, `b${i}.test`], resourceTypes: ['script', 'image', 'xmlhttprequest'] } }));
      const own = () => usage(app.pid).procs.find(p => p.pid === app.pid).mb;
      const folder = make('Many', ['declarativeNetRequest'], '', { declarative_net_request: { rule_resources: [{ id: 'many', enabled: true, path: 'many.json' }] } }); fs.writeFileSync(path.join(folder, 'many.json'), JSON.stringify(rules));
      await sleep(3000); const before = own(); await install(app, folder); app = await again(); await app.loaded('http://a.test/'); await sleep(12_000); assert.equal((await only(app)).on, true);
      const after = own(); assert.ok(after - before < 15, `${Math.round(after - before)} MB more`);
    }),
    check('hears only once that it was installed', async app => {
      // WebKit takes what loads in its first seconds for something that was there before.
      await sleep(6000); const { id } = await install(app, zip('1.0')); const installs = async () => { await until('pop-up', async () => { await app.send('close-popup'); await press(app, id); return await popup(app, 'return 1').catch(() => ''); }); await sleep(500); return popup(app, 'return (await chrome.storage.local.get("installs")).installs'); };
      assert.equal(await installs(), '1'); await restart(app, id); await sleep(1500); assert.equal(await installs(), '1', 'after it started again');
      await app.send('close-popup'); await app.send(`do toggle-extension ${id}`); await app.send(`do toggle-extension ${id}`); await sleep(1500); assert.equal(await installs(), '1', 'after it was turned on');
    }),
    check('off means off, on brings its data back, and removing leaves nothing', async (app, { store, again }) => {
      const { id } = await install(app, zip('1.0')); await press(app, id); await popup(app, 'return chrome.storage.local.set({ mark: "secret-mark" })'); await app.send('close-popup');
      await app.send(`do toggle-extension ${id}`); assert.equal((await only(app)).on, false); await visit(app, 'b.test'); assert.equal(await mark(app), 'none'); await assert.rejects(app.send(`do press-extension ${id}`));
      app = await again(); await app.loaded('http://a.test/'); assert.equal((await only(app)).on, false, 'off survives a restart'); assert.equal(await mark(app), 'none');
      await app.send(`do toggle-extension ${id}`); await press(app, id); assert.equal(await popup(app, 'return (await chrome.storage.local.get("mark")).mark'), 'secret-mark'); await app.send('close-popup');
      await app.send(`do remove-extension ${id}`); assert.match((await dialog(app)).title, /Quitar «Control»/); await app.send('answer Quitar'); await until('removed', async () => !(await app.state()).extensions.length);
      await visit(app, 'c.test'); assert.equal(await mark(app), 'none');
      const left = () => fs.readdirSync(store, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).filter(f => { const file = path.join(f.parentPath, f.name); try { return /worker\.js$/.test(f.name) || fs.readFileSync(file).includes('secret-mark'); } catch (e) { if (e.code === 'ENOENT') return false; throw e; /* WebKit is still removing files */ } }).map(f => f.name);
      await until(`nothing left: ${left()}`, () => !left().length);
    }),
    check('sees and moves the tabs, asleep ones too', async app => {
      const { id } = await install(app, zip('1.0')); await app.send('do zoom-in'); const { zoom } = await app.state(); assert.ok(zoom > 1); await visit(app, 'b.test'); await visit(app, 'c.test'); await until('a.test asleep', async () => (await app.state()).tabs[0].asleep); await press(app, id);
      const tabs = async () => JSON.parse(await popup(app, 'return JSON.stringify((await chrome.tabs.query({})).map(t => [t.id, t.url, t.active, t.title]))'));
      const all = await tabs(); assert.deepEqual(all.map(t => t.slice(1)), [['http://a.test/', false, 'a.test'], ['http://b.test/', false, 'b.test'], ['http://c.test/', true, 'c.test']]);
      assert.equal(+await popup(app, `return String(await chrome.tabs.getZoom(${all[0][0]}))`), zoom, 'the zoom of one that sleeps');
      await popup(app, `await chrome.tabs.update(${all[0][0]}, { active: true }); return 1`); await until('a.test in front', async () => (await app.state()).active === 0); assert.ok((await app.state()).tabs[0].asleep, 'an extension wakes nothing by showing it');
      await app.wake(0); await app.loaded('http://a.test/'); assert.equal((await tabs())[0][0], all[0][0], 'a tab is the same one after waking up');
      await popup(app, `await chrome.tabs.remove(${all[1][0]}); return 1`); await until('b.test closed', async () => (await app.state()).tabs.length === 2); assert.deepEqual((await tabs()).map(t => t[0]), [all[0][0], all[2][0]]);
      await popup(app, 'await chrome.tabs.create({ url: "http://d.test/" }); return 1'); await until('d.test', async () => (await app.state()).tabs.some(t => t.url === 'http://d.test/'));
      const { events } = JSON.parse(await popup(app, 'return JSON.stringify(await chrome.runtime.sendMessage(1))')); for (const name of ['onCreated', 'onActivated', 'onRemoved', 'onUpdated']) assert.ok(events.includes(name), name);
    }, { memory: { idle_ms: 400 } }),
    // Bruma does not give all the tabs when WebKit only checks which one is in front. An extension must never get that short answer.
    check('every list has all the tabs, whatever an extension asked before', async app => {
      const { id } = await install(app, zip('1.0')); for (const host of ['b.test', 'c.test', 'd.test', 'e.test']) await visit(app, host); await press(app, id);
      const seen = async () => JSON.parse(await popup(app, `
        const query = wanted => () => chrome.tabs.query(wanted), front = query({ active: true }), windows = chrome.windows, inside = { populate: true };
        const lists = { front, all: query({}), others: query({ active: false }), here: query({ currentWindow: true }), windows: async () => (await windows.getAll(inside)).flatMap(w => w.tabs), last: async () => (await windows.getLastFocused(inside)).tabs, current: async () => (await windows.getCurrent(inside)).tabs };
        const got = [], ask = async (when, name) => got.push([when, name, (await lists[name]()).map(t => [t.index, t.url, t.active])]);
        for (const name in lists) { await front(); await ask("after the front", name); await ask("again", name); await windows.getAll(); await ask("after the windows", name); }
        await Promise.all(Object.keys(lists).flatMap(name => [front(), ask("at the same time", name), ask("at the same time", name)]));
        return JSON.stringify(got)`.replace(/\n\s*/g, ' ')));
      const right = async when => {
        const s = await app.state(), all = s.tabs.map((t, i) => [t, i === s.active]).filter(([t]) => !t.private).map(([t, front], i) => [i, t.url, front]), want = { front: all.filter(t => t[2]), others: all.filter(t => !t[2]) };
        const got = await seen(); assert.equal(got.length, 35); for (const [order, name, list] of got) {
          // With a private tab in front WebKit gives no list at all.
          if (s.tabs[s.active].private && !list.length) continue;
          assert.deepEqual(list, want[name] ?? all, `${when}: ${name}, ${order}`);
        }
      };
      await right('the last in front'); await app.send('do select-tab 0'); await right('the first in front'); await app.send('do move-tab 0 3'); await right('moved');
      await app.send('do new-private-tab http://hidden.test/'); await app.loaded('http://hidden.test/'); await right('a private one in front');
      await app.send('do select-tab 1'); await right('a private one behind'); await app.send('do close-tab'); await right('one less');
    }, { memory: { idle_ms: 400 } }),
    check('its own pages live in tabs, sleep, wake up and go away with it', async app => {
      const { id } = await install(app, zip('1.0')); await press(app, id); await popup(app, 'chrome.tabs.create({ url: chrome.runtime.getURL("page.html") }); return 1'); await app.send('close-popup');
      const front = async () => { const s = await app.state(); return s.tabs[s.active]; }; const shown = () => until('Control page', async () => (await front()).title === 'Control page' && await app.js('document.body.innerText') === 'page symbol'); await shown();
      await app.send('do reload'); await shown(); await visit(app, 'b.test'); await until('asleep', async () => (await app.state()).tabs.some(t => t.asleep && t.title === 'Control page'));
      const at = (await app.state()).tabs.findIndex(t => t.title === 'Control page'); await app.wake(at); await shown(); assert.equal(await app.js('typeof chrome.runtime.sendMessage'), 'function', 'still a page of the extension');
      await app.send(`do toggle-extension ${id}`); await until('page closed', async () => !(await app.state()).tabs.some(t => t.title === 'Control page')); assert.ok((await app.state()).tabs.length);
    }, { memory: { idle_ms: 400 } }),
    check('a page of the web only opens what an extension offers', async app => {
      const { id } = await install(app, zip('1.0')); const own = page => `webkit-extension://${id}/${page}`; const titles = async () => (await app.state()).tabs.map(t => t.title);
      for (const code of ['location.href = u', 'open(u)', 'Object.assign(document.body.appendChild(document.createElement("a")), { href: u, target: "_blank" }).click()']) { await visit(app, 'b.test'); await app.js(`{ const u = "${own('page.html')}"; ${code}; } 0`); await sleep(500); assert.ok(!(await titles()).includes('Control page'), code); }
      await visit(app, 'b.test'); await app.js(`document.body.insertAdjacentHTML("afterbegin", '<a id=go style="display:block;width:99px;height:50px" href="${own('page.html')}">go</a>'); 0`); await app.click('#go', 'command'); await sleep(500); assert.ok(!(await titles()).includes('Control page'), 'Command and click');
      await visit(app, 'b.test'); await app.js(`location.href = "${own('offered/stop.html')}"; 0`); await until('offered', async () => (await titles()).includes('Offered page'));
      // WebKit applies the rules some time after it says that the extension is on, so a page can come before them.
      await until('redirected by a rule', async () => { await app.send('do new-tab http://stopped.test/'); await sleep(300); const s = await app.state(); return s.tabs[s.active].title === 'Offered page'; });
    }),
    check('a rule for some sites leaves the others alone', async app => {
      const { id } = await install(app, zip('1.0')); await press(app, id); const rules = [
        { id: 1, action: { type: 'block' }, condition: { regexFilter: '\\.js$', requestDomains: ['none.test'], resourceTypes: ['script'] } },
        { id: 2, action: { type: 'redirect', redirect: { regexSubstitution: `webkit-extension://${id}/offered/stop.html#\\0` } }, condition: { regexFilter: '^https?://.*', requestDomains: ['warned.test'], resourceTypes: ['main_frame'] } }];
      assert.equal(await popup(app, `await chrome.declarativeNetRequest.updateDynamicRules({ addRules: ${JSON.stringify([rules[0]])} }); return (await chrome.declarativeNetRequest.getDynamicRules()).length`), '0');
      // WebKit loses a message that comes while the worker starts.
      await until('worker', async () => await popup(app, 'return String(Array.isArray(await chrome.runtime.sendMessage({ addRules: [] })))') === 'true');
      assert.equal(await popup(app, `return JSON.stringify((await chrome.runtime.sendMessage({ addRules: ${JSON.stringify(rules)} })).map(r => r.id))`), '[2]', 'in the worker too');
      await app.send('close-popup'); await app.send('do new-tab http://www.warned.test/'); await until('warned', async () => { const s = await app.state(); return s.tabs[s.active].url.endsWith('/offered/stop.html#http://www.warned.test/'); });
      await app.send('do new-tab about:blank'); await visit(app, 'b.test'); assert.equal(await app.js('JSON.stringify(document.body.dataset)'), '{"ads":"1","cdn":"1"}');
    }),
    check('blocks together with Bruma', async app => {
      await app.blocking('on'); await install(app, zip('1.0')); await until('both', async () => { await visit(app, 'b.test'); return await app.js('JSON.stringify(document.body.dataset)') === '{"cdn":"1"}'; }, 20_000);
      await app.send('do toggle-rule shows-ads'); await until('only the extension', async () => { await app.loaded(); return await app.js('JSON.stringify(document.body.dataset)') === '{"ads":"1","cdn":"1"}'; });
    }, { get blocking() { return { store: temporary('rules'), lists: [`http://localhost:${lists.port}/`] }; } }),
    check('asks before it gets more than it had', async app => {
      const { id } = await install(app, zip('1.0')); await press(app, id); const request = () => popup(app, 'window.got = "waiting"; chrome.permissions.request({ permissions: ["cookies"] }).then(v => window.got = v, e => window.got = e.message); return 1'); const got = value => until(`permission ${value}`, async () => await popup(app, 'return String(window.got)') === value);
      await request(); assert.match((await dialog(app)).title, /Control/); await app.send('answer Cancelar'); await got('false'); await request(); await dialog(app); await app.send('answer Permitir'); await got('true');
    }),
    check('an update keeps its place and its data', async app => {
      const { id } = await install(app, crx('1.0')); assert.equal(id, identity); await press(app, id); await popup(app, 'return chrome.storage.local.set({ mark: "kept" })'); await app.send('close-popup');
      await app.send(`do install-extension ${crx('2.0')}`); assert.match((await dialog(app)).title, /Actualizar «Control»/); await app.send('answer Actualizar'); await until('2.0', async () => (await only(app)).version === '2.0');
      await press(app, id); assert.equal(await popup(app, 'return (await chrome.storage.local.get("mark")).mark'), 'kept'); await visit(app, 'b.test'); assert.equal(await mark(app), '2.0');
    }),
    check('a package that its signature does not prove is refused, and one without signature does not replace one that has it', async app => {
      const refused = async (file, why) => { await app.send(`do install-extension ${file}`); const said = await dialog(app); assert.match(said.title, /No se pudo instalar/); assert.match(said.detail, why); assert.deepEqual(said.buttons, ['Aceptar']); await app.send('answer Aceptar'); await until('no question', async () => !(await app.state()).dialog); };
      const changed = path.join(work, 'changed.crx'), bytes = fs.readFileSync(crx('1.0')); bytes[bytes.length - 30] ^= 1; fs.writeFileSync(changed, bytes);
      await refused(changed, /su firma no es válida/); await refused(crx('1.0', keys[1]), /su firma no es válida/); assert.deepEqual((await app.state()).extensions, []);
      const { id } = await install(app, crx('1.0')), claims = make('Control', ['tabs'], '', { key: keys[0].publicKey.toString('base64') });
      await refused(claims, /«Control» tiene la firma de su autor, y este archivo no/); assert.deepEqual([(await only(app)).id, (await only(app)).version], [id, '1.0']);
    }),
    check('every site does not have the files of this Mac', async app => {
      const file = path.join(work, 'private.html'); fs.writeFileSync(file, html('a file', 'secret'));
      const reads = { content_scripts: [{ matches: ['<all_urls>'], js: ['content.js'] }], host_permissions: ['<all_urls>'] }, script = 'document.documentElement.dataset.control = "here";';
      const seen = async (name, more) => {
        const d = make(name, ['scripting', 'tabs'], '', { ...reads, ...more }); fs.writeFileSync(path.join(d, 'content.js'), script); const { id } = await install(app, d);
        await visit(app, 'b.test'); await until('a site', async () => await mark(app) === 'here'); await app.send(`do new-tab file://${file}`); await app.loaded(`file://${file}`); await sleep(500);
        const alone = await mark(app); await press(app, id);
        const asked = await popup(app, 'const [tab] = await chrome.tabs.query({ active: true }); return chrome.scripting.executeScript({ target: { tabId: tab.id }, func: () => document.body.innerText }).then(r => JSON.stringify(r), e => "refused: " + e.message)');
        await app.send(`do remove-extension ${id}`); await dialog(app); await app.send('answer Quitar'); return [alone, asked]; };
      const [alone, asked] = await seen('Sitios', {}); assert.equal(alone, 'none'); assert.match(asked, /^refused: .*does not have access/);
      assert.match((await seen('Archivos', { host_permissions: ['<all_urls>', 'file:///*'] }))[1], /"secret"/, 'with a permission of its own it does');
    }),
    check('its page turns it on and off, says what it can do, opens its options and removes it', async app => {
      await app.send('do manage-extensions'); const page = () => app.send('inner'), texts = async () => (await page()).texts.join('|'), on = async () => (await page()).controls.find(c => c.button === 'Activar Control').on;
      assert.equal((await page()).page, 'bruma://extensions'); assert.match(await texts(), /Todavía no tienes extensiones/); assert.match(await texts(), /\.zip o \.crx/); assert.deepEqual((await page()).controls.map(c => c.button), ['Instalar extensión…'], 'only one, and nothing else to press');
      await install(app, zip('1.0')); await until('its card', async () => /Test extension/.test(await texts())); assert.match(await texts(), /Control\|1\.0\|/); assert.doesNotMatch(await texts(), /Todavía no/);
      assert.deepEqual((await page()).controls.map(c => c.button), ['Instalar extensión…', 'Activar Control', 'Detalles de Control', 'Opciones de Control', 'Quitar Control']); assert.equal(await on(), true);
      assert.doesNotMatch(await texts(), /todos los sitios/); await pick(app, 'Detalles de Control'); assert.match(await texts(), /Puede:[^|]*todos los sitios[^|]*pestañas/); await pick(app, 'Detalles de Control'); assert.doesNotMatch(await texts(), /todos los sitios/);
      await pick(app, 'Activar Control'); assert.equal((await only(app)).on, false); assert.equal(await on(), false); assert.match(await texts(), /Desactivada/); assert.ok(!(await page()).controls.some(c => /Opciones/.test(c.button)), 'one that is off has no options');
      await pick(app, 'Activar Control'); await until('on', async () => (await only(app)).on); await until('its memory or its rest', async () => /Usa \d+ MB|En reposo/.test(await texts()));
      await pick(app, 'Opciones de Control'); await until('options', async () => { const s = await app.state(); return s.tabs[s.active].title === 'Control page'; });
      await app.send('do manage-extensions'); assert.equal((await app.state()).tabs.filter(t => t.url === 'bruma://extensions').length, 1, 'it goes back to the same tab');
      await pick(app, 'Quitar Control'); assert.match((await dialog(app)).title, /Quitar «Control»/); await app.send('answer Quitar'); await until('empty', async () => /Todavía no tienes/.test(await texts()));
    }),
    check('its page does not show the name of what another one has in its place', async app => {
      await app.send('do manage-extensions'); const texts = async () => (await app.send('inner')).texts.join('|');
      await install(app, crx('1.0')); await until('1.0', async () => /Control\|1\.0/.test(await texts())); await app.send(`do install-extension ${crx('3.0')}`); await dialog(app); await app.send('answer Reemplazar'); await until('3.0', async () => /Mando\|3\.0/.test(await texts())); assert.doesNotMatch(await texts(), /Control/);
    }),
    check('its page says the new description of the same version', async app => {
      await app.send('do manage-extensions'); const texts = async () => (await app.send('inner')).texts.join('|'), d = make('Lupa', [], '', { description: 'La primera' }); await install(app, d); await until('the first', async () => (await texts()).includes('La primera'));
      const file = path.join(d, 'manifest.json'); fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('La primera', 'La segunda')); await app.send(`do install-extension ${d}`); const { buttons } = await dialog(app); await app.send(`answer ${buttons.find(name => name !== 'Cancelar')}`);
      await until('the second', async () => (await texts()).includes('La segunda')); assert.equal((await app.state()).extensions.length, 1);
    }),
    check('the button of all of them is there while there is one', async app => {
      assert.deepEqual((await bar(app)).bar, []); await assert.rejects(app.send('do show-extensions'));
      const { id } = await install(app, zip('1.0')); assert.deepEqual((await bar(app)).bar, ['Extensiones'], 'a new one waits in the panel');
      await app.send('do show-extensions'); assert.deepEqual(buttons((await bar(app)).panel), ['Control', 'Fijar Control en la barra', 'Administrar extensiones']);
      await app.send(`do toggle-extension ${id}`); const { bar: left, panel } = await bar(app); assert.deepEqual(left, ['Extensiones'], 'also while it is off'); assert.deepEqual(buttons(panel), ['Administrar extensiones']); assert.match(panel.texts[0], /desactivadas/);
      await choose(app, 'Administrar extensiones'); assert.equal((await bar(app)).panel, null); assert.equal((await app.send('inner')).page, 'bruma://extensions');
      await app.send(`do remove-extension ${id}`); await dialog(app); await app.send('answer Quitar'); await until('no button', async () => !(await bar(app)).bar.length);
    }),
    check('a pin gives it a button of its own, in the order of the person, also the next time', async (app, { again }) => {
      for (const name of ['Uno', 'Dos', 'Tres']) await add(app, name); await app.send('do show-extensions');
      await choose(app, 'Fijar Tres en la barra'); await choose(app, 'Fijar Uno en la barra'); let now = await bar(app); assert.deepEqual(now.bar, ['Tres', 'Uno', 'Extensiones']); assert.ok(buttons(now.panel).includes('Quitar Uno de la barra'), 'the panel stays, and has the way back');
      await choose(app, 'Quitar Tres de la barra'); assert.deepEqual((await bar(app)).bar, ['Uno', 'Extensiones']); await choose(app, 'Fijar Tres en la barra'); await app.send('do show-extensions');
      app = await again(); await app.loaded('http://a.test/'); await until('the same', async () => (await bar(app)).bar.join() === 'Uno,Tres,Extensiones');
      const uno = (await app.state()).extensions[0].id; await app.send(`do remove-extension ${uno}`); await dialog(app); await app.send('answer Quitar'); await until('removed', async () => (await bar(app)).bar.join() === 'Tres,Extensiones');
      await add(app, 'Uno'); assert.deepEqual((await bar(app)).bar, ['Tres', 'Extensiones'], 'one that comes back is a new one');
    }, { profile: temporary('profile') }),
    check('nobody loses a button that was there before the pins', async (app, { again, profile }) => {
      for (const name of ['Uno', 'Dos']) await add(app, name); await app.kill(); const file = path.join(profile, 'settings.json'), kept = JSON.parse(fs.readFileSync(file)); assert.deepEqual(kept.pinned, []); delete kept.pinned; fs.writeFileSync(file, JSON.stringify(kept));
      app = await again(); await app.loaded('http://a.test/'); await until('both', async () => (await bar(app)).bar.join() === 'Uno,Dos,Extensiones'); await add(app, 'Tres'); assert.deepEqual((await bar(app)).bar, ['Uno', 'Dos', 'Extensiones']);
    }, { profile: temporary('profile') }),
    check('its pop-up opens under its own button, or under the one of all', async app => {
      const { id } = await install(app, zip('1.0')); const opened = () => until('pop-up', async () => (await bar(app)).popup); await app.send('do show-extensions'); await choose(app, 'Control');
      assert.equal(await opened(), 'Extensiones'); assert.equal((await bar(app)).panel, null, 'the panel leaves its place'); await until('ready', async () => await popup(app, 'return document.body.innerText.trim()').catch(() => '') === 'hola');
      await app.send(`do pin-extension ${id}`); assert.equal((await bar(app)).popup, null); await app.send(`do press-extension ${id}`); assert.equal(await opened(), 'Control');
      await app.send('do show-extensions'); const now = await bar(app); assert.equal(now.popup, null, 'one at a time'); assert.ok(now.panel);
      await app.send(`do press-extension ${id}`); assert.equal(await opened(), 'Control'); assert.equal((await bar(app)).panel, null, 'also when the button in the bar opens it');
    }),
    check('the panel opens in the same moment that its button comes', async app => {
      await app.send(`do install-extension ${zip('1.0')}`); await dialog(app); app.send('answer Instalar').catch(() => {});
      await until('the button', () => app.send('do show-extensions').then(() => true, () => false)); assert.ok((await bar(app)).panel, 'it said that it opened');
    }),
    check('a pop-up that opens right after the install gets an answer from its worker', async app => {
      const d = make('Prisa', ['tabs'], 'chrome.runtime.onMessage.addListener((what, from, answer) => { answer("got " + what); });');
      fs.writeFileSync(path.join(d, 'popup.html'), '<!doctype html><title>pop-up</title><body>hola<script src=popup.js></script>'); fs.writeFileSync(path.join(d, 'popup.js'), 'chrome.runtime.sendMessage("first").then(said => { window.said = String(said); });');
      await app.send(`do press-extension ${(await install(app, d)).id}`); assert.equal(await until('an answer', async () => await popup(app, 'return window.said').catch(() => '')), 'got first');
    }),
    check('the panel shows its badge as it changes', async app => {
      await install(app, make('Cuenta', ['tabs'], 'chrome.tabs.onCreated.addListener(() => chrome.action.setBadgeText({ text: "7" }));')); await app.send('do show-extensions'); const texts = async () => (await bar(app)).panel.texts;
      assert.ok(!(await texts()).includes('7')); // WebKit loses an event that comes while the worker starts.
      await until('badge', async () => { await app.send('do new-tab http://b.test/'); await sleep(500); return (await texts()).includes('7'); }); await app.send('do show-extensions'); await until('closed', async () => (await bar(app)).panel === null);
    }),
    check('in a private tab the button says that they do not work', async app => {
      const { id } = await install(app, zip('1.0')); await app.send(`do pin-extension ${id}`); await app.send('do show-extensions'); assert.equal((await bar(app)).panel.controls[0].enabled, true);
      await app.send('do new-private-tab'); const { bar: [, all], panel } = await bar(app); assert.match(all, /no funcionan en las pestañas privadas/); assert.match(panel.texts[0], /no funcionan en las pestañas privadas/); assert.equal(panel.controls.find(c => c.button === 'Control').enabled, false);
      await app.send('do select-tab 0'); const now = await bar(app); assert.equal(now.bar[1], 'Extensiones'); assert.equal(now.panel.controls[0].enabled, true);
    }),
    check('refuses what is not an extension, and says so', async (app, { store }) => {
      const bad = path.join(work, 'bad'); fs.mkdirSync(bad); const make = script => execFileSync('python3', ['-I', '-c', `import zipfile,sys\n${script}`, bad]);
      make('z=zipfile.ZipFile(sys.argv[1]+"/up.zip","w");z.writestr("manifest.json",\'{"manifest_version":3,"name":"x","version":"1"}\');z.writestr("../../escaped.txt","x");z.close()');
      make('z=zipfile.ZipFile(sys.argv[1]+"/link.zip","w");z.writestr("manifest.json",\'{"manifest_version":3,"name":"x","version":"1"}\');i=zipfile.ZipInfo("link");i.create_system=3;i.external_attr=0o120777<<16;z.writestr(i,"/etc/passwd");z.close()');
      make('z=zipfile.ZipFile(sys.argv[1]+"/empty.zip","w");z.writestr("readme.txt","x");z.close()'); fs.writeFileSync(`${bad}/text.crx`, 'not an extension');
      for (const file of ['up.zip', 'link.zip', 'empty.zip', 'text.crx', 'missing.zip']) { await app.send(`do install-extension ${bad}/${file}`); const d = await dialog(app); assert.match(d.title, /No se pudo instalar/, file); assert.deepEqual(d.buttons, ['Aceptar'], file); await app.send('answer Aceptar'); await until('closed', async () => !(await app.state()).dialog); }
      assert.deepEqual((await app.state()).extensions, []); assert.deepEqual(fs.readdirSync(path.dirname(store)).filter(f => f === 'escaped.txt'), []); assert.deepEqual(fs.readdirSync(store, { recursive: true }).filter(f => /escaped|passwd|link$/.test(f)), []);
    }),
  ]);
});
