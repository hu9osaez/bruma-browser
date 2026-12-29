// What a person does with a whole page: its address, its tab, its sound and a copy of it. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
/** Ten silent seconds. */
const wav = Buffer.alloc(44 + 80_000, 128);
wav.write('RIFF', 0); wav.writeUInt32LE(36 + 80_000, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22); wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(8000, 28); wav.writeUInt16LE(1, 32); wav.writeUInt16LE(8, 34); wav.write('data', 36); wav.writeUInt32LE(80_000, 40);
const pdf = Buffer.from('%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj 3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n');
/** Two seconds of one color, without sound. */
const video = 'AAAAIGZ0eXBpc29tAAACAGlzb21pc28yYXZjMW1wNDEAAAM9bW9vdgAAAGxtdmhkAAAAAAAAAAAAAAAAAAAD6AAAB9AAAQAAAQAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAgAAAox0cmFrAAAAXHRraGQAAAADAAAAAAAAAAAAAAABAAAAAAAAB9AAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAABAAAAAACAAAAAgAAAAAAAkZWR0cwAAABxlbHN0AAAAAAAAAAEAAAfQAABAAAABAAAAAAIEbWRpYQAAACBtZGhkAAAAAAAAAAAAAAAAAABAAAAAgABVxAAAAAAALWhkbHIAAAAAAAAAAHZpZGUAAAAAAAAAAAAAAABWaWRlb0hhbmRsZXIAAAABr21pbmYAAAAUdm1oZAAAAAEAAAAAAAAAAAAAACRkaW5mAAAAHGRyZWYAAAAAAAAAAQAAAAx1cmwgAAAAAQAAAW9zdGJsAAAAv3N0c2QAAAAAAAAAAQAAAK9hdmMxAAAAAAAAAAEAAAAAAAAAAAAAAAAAAAAAACAAIABIAAAASAAAAAAAAAABDExhdmMgbGlieDI2NAAAAAAAAAAAAAAAAAAAAAAAAAAAGP//AAAANWF2Y0MBZAAK/+EAGGdkAAqs2UlsBEAAAAMAQAAAAwEDxIllgAEABmjr4OSyLP34+AAAAAAQcGFzcAAAAAEAAAABAAAAFGJ0cnQAAAAAAAAA/AAAAAAAAAAYc3R0cwAAAAAAAAABAAAABAAAIAAAAAAUc3RzcwAAAAAAAAABAAAAAQAAAChjdHRzAAAAAAAAAAMAAAABAABAAAAAAAEAAIAAAAAAAgAAIAAAAAAcc3RzYwAAAAAAAAABAAAAAQAAAAQAAAABAAAAJHN0c3oAAAAAAAAAAAAAAAQAAAAbAAAADAAAAAwAAAAMAAAAFHN0Y28AAAAAAAAAAQAAA20AAAA9dWR0YQAAADVtZXRhAAAAAAAAACFoZGxyAAAAAAAAAABtZGlyYXBwbAAAAAAAAAAAAAAAAAhpbHN0AAAACGZyZWUAAABHbWRhdAAAABdliIQAFf/+nrvgUnL5Bh6IiIM66bE2/QAAAAhBmiNsQS8V0AAAAAhBnkF4gn+LgQAAAAgBnmJqQS+QgA==';
const pages = {
  '/links': `<title>Links</title><style>body { margin: 0 } a, p, iframe { display: block; width: 300px; height: 50px; margin: 0; border: 0 }</style><a id=one href=/b>one</a><p id=none>none</p><iframe src=/inside></iframe>
    <a id=trick href="http://www.bank.test:secret@evil.test/login">trick</a><a id=far href="http://${'www.bank.test.'.repeat(17)}evil.test/">far</a><a id=corner href=/a style="position:fixed;bottom:0;left:0;width:20px;height:20px">corner</a><script>one.insertAdjacentHTML('afterend', '<a id=huge href="data:text/html,' + 'x'.repeat(3e6) + '">huge</a>')</script>`,
  '/inside': '<body style="margin:0"><a href=/kept style="display:block;height:50px">inside</a>',
  '/a': '<title>A</title><p>a</p>', '/b': '<title>B</title><p>b</p>', '/kept': '<title>Kept</title><script src=/kept.js></script>',
  '/video': `<title>Video</title><button id=go style="width:100px;height:50px">go</button><video id=small width=50 muted loop autoplay src="data:video/mp4;base64,${video}"></video><video id=big width=200 muted loop autoplay src="data:video/mp4;base64,${video}"></video><script>go.onclick = () => small.requestPictureInPicture()</script>`,
  '/sound': '<title>Sound</title><button id=go style="width:100px;height:50px">go</button><audio id=one src=/sound.wav loop></audio><audio id=two src=/sound.wav loop></audio><script>go.onclick = () => { one.play(); two.play(); }</script>',
};
let web; const asked = [];
before(async () => {
  web = await listen((q, s) => {
    const { pathname } = new URL(q.url, 'http://x');
    if (pathname === '/kept.js') { asked.push(q.headers['if-none-match'] ?? 'all'); return s.writeHead(200, { 'content-type': 'text/javascript', 'cache-control': 'max-age=9999', etag: '"1"' }).end('0'); }
    if (pathname === '/sound.wav') return s.writeHead(200, { 'content-type': 'audio/wav', 'content-length': wav.length }).end(wav);
    if (pathname === '/doc.pdf') return s.writeHead(200, { 'content-type': 'application/pdf' }).end(pdf);
    s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(pages[pathname] ?? '<title>No</title>');
  });
});
after(() => web.close());
const at = p => `http://localhost:${web.port}${p}`;
const copied = async app => (await app.send('clipboard')).text;
const titles = async app => { const s = await app.state(); return s.tabs.map((t, i) => t.title + (i === s.active ? '*' : '')).join(' '); };

test('A page and its tab', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => {
    const profile = temporary('profile'), app = await launch({ profile, ...config }, ...first ? [at(first)] : []);
    try { if (first) await app.loaded(at(first)); await body(app, path.join(profile, 'Downloads')); } finally { await app.kill(); }
  });
  await Promise.all([
    check('its address is copied without what follows people', '/a?q=1&utm_source=mail&fbclid=2', async app => {
      await app.send('do copy-address'); assert.equal(await copied(app), at('/a?q=1'));
      assert.equal((await app.state()).address, at('/a?q=1&utm_source=mail&fbclid=2'));
    }),
    check('an empty tab has nothing to copy, share, duplicate or export', null, async app => {
      await app.send('clipboard before'); for (const name of ['copy-address', 'share', 'duplicate-tab', 'export-pdf']) await assert.rejects(app.send(`do ${name}`), name);
      assert.equal(await copied(app), 'before'); assert.equal((await app.state()).tabs.length, 1);
    }),
    check('the menu of the address pastes and goes, whatever was typed there', '/a', async app => {
      await app.send(`clipboard   localhost:${web.port}/b `); await app.send('type something'); const { menu } = await app.send('address-menu'); assert.equal(menu.indexOf('Pegar e ir'), menu.findIndex(t => /^(Pegar|Paste)$/.test(t)) + 1, menu.join());
      await app.send('address-menu Pegar e ir'); await app.loaded(at('/b')); assert.equal((await app.state()).address, at('/b'));
    }),
    check('another tab like it has its page and its history, next to it and in its group', '/a', async app => {
      await app.send(`do go ${at('/b')}`); await app.loaded(at('/b')); await app.send('do group-tab 0'); await app.send(`do new-tab ${at('/a')}`); await app.loaded(at('/a'));
      await app.send('do duplicate-tab 0'); await app.loaded(at('/b')); assert.equal(await titles(app), 'B B* A'); const { groups, tabs } = await app.state(); assert.deepEqual(tabs.map(t => t.group === groups[0].id), [true, true, false]);
      await app.send('do back'); await app.loaded(at('/a')); assert.equal(await titles(app), 'B A* A'); await app.send('do duplicate-tab'); await app.loaded(at('/a')); assert.equal(await titles(app), 'B A A* A');
    }),
    check('loading it without the cache asks for everything again', '/kept', async app => {
      const go = async command => { const before = asked.length; await app.send(command); await app.loaded(at('/kept')); return asked.slice(before); };
      assert.deepEqual(asked, ['all']); assert.deepEqual(await go(`do go ${at('/kept')}`), []); assert.deepEqual(await go('do reload-without-cache'), ['all']);
    }),
    check('the sound of a tab stops, in front or behind', '/sound', async app => {
      const quiet = () => app.js('one.paused + " " + two.paused'); await app.click('#go'); await until('sound', async () => await quiet() === 'false false');
      await app.send(`do new-tab ${at('/a')}`); await app.loaded(at('/a')); await app.send('do stop-sound 0'); await app.send('do select-tab 0'); await until('silence', async () => await quiet() === 'true true', 5000);
      await app.click('#go'); await until('sound again', async () => await quiet() === 'false false'); await app.send('do stop-sound'); await until('silence again', async () => await quiet() === 'true true', 5000); await assert.rejects(app.send('do stop-sound 9'));
    }),
    check('a video floats by a button of its page or by the command, over any tab, and its tab does not sleep', '/video', async app => {
      const floats = async tab => { await until(`${tab} floats`, async () => (await app.state()).floating === tab, 10_000); }, which = id => until(`the page knows of ${id}`, async () => await app.js('document.pictureInPictureElement?.id') === id, 10_000), asleep = async () => (await app.state()).tabs.map(t => t.asleep).join();
      await until('both play', async () => await app.js('String(!small.paused && !big.paused && big.readyState > 2)') === 'true'); await app.click('#go'); await floats(0); await which('small'); await app.send('do toggle-floating'); await floats(null);
      await app.send('do toggle-floating'); await floats(0); await which('big'); await app.send(`do new-tab ${at('/a')}`); await app.loaded(at('/a')); await sleep(1500); assert.equal(await asleep(), 'false,false');
      await app.send('do toggle-floating'); await floats(null); await until('sleep', async () => await asleep() === 'true,false'); await app.send('do toggle-floating'); await sleep(500); await floats(null);
    }, { memory: { awake: 0, idle_ms: 300 } }),
    check('a PDF of it goes to the downloads', '/b', async (app, folder) => {
      await app.send('do export-pdf'); await until('the file', async () => (await app.state()).downloads[0]?.state === 'done'); assert.deepEqual(fs.readdirSync(folder), ['B.pdf']); assert.equal(fs.readFileSync(path.join(folder, 'B.pdf')).subarray(0, 5).toString(), '%PDF-');
      await app.send(`do go ${at('/doc.pdf')}`); await app.loaded(at('/doc.pdf')); await app.send('do export-pdf'); await until('the other file', () => fs.existsSync(path.join(folder, 'doc.pdf'))); assert.ok(fs.readFileSync(path.join(folder, 'doc.pdf')).equals(pdf));
    }),
    check('the address of the link under the pointer shows while it is there', '/links', async app => {
      const gone = why => until(`nothing ${why}`, async () => !(await app.state()).link), over = async () => assert.deepEqual(await app.hover('#one'), { text: at('/b'), right: false });
      await over(); await app.send('hover 100 125'); await gone('off the link'); await over(); await app.send('hover out'); await gone('out of the page');
      assert.equal((await app.hover('iframe')).text, at('/kept')); await app.send('hover out'); await gone('out of the frame');
      await app.send(`do new-tab ${at('/a')}`); await app.loaded(at('/a')); await app.send('do select-tab 0'); await over(); await app.send('do select-tab 1'); assert.equal((await app.state()).link, null);
      await app.send('do select-tab 0'); assert.equal((await app.state()).link, null);
      await over(); await app.send(`do go ${at('/b')}`); await app.loaded(at('/b')); await gone('in another page');
    }),
    check('the cursor of a link stays while the pointer moves over it', '/links', async app => {
      const cursor = async () => (await app.state()).cursor, is = kind => until(`the cursor ${kind}`, async () => await cursor() === kind);
      await app.hover('#one'); const seen = [];
      // The window draws the address after the page says its cursor.
      for (let x = 100; x < 110; x++) { await app.send(`hover ${x} 25`); await sleep(100); seen.push(await cursor()); }
      assert.deepEqual([...new Set(seen)], ['hand']);
      await app.send('hover 10 110'); await is('text'); await sleep(100); assert.equal(await cursor(), 'text');
      await app.send('hover 100 125'); await is('arrow');
    }),

    check('the buttons at the side of the mouse go back and forward, over a link and over the bar, and the page does not hear them', '/a', async app => {
      const covered = is => until(`print panel ${is}`, async () => (await app.state()).covered === is), stays = async p => { await sleep(300); assert.equal((await app.state()).address, at(p)); };
      await app.send('side back 50 100'); await stays('/a'); await app.send(`do go ${at('/links')}`); await app.loaded(at('/links'));
      await app.js('heard = 0; for (const t of ["pointerdown", "mousedown", "mouseup", "auxclick"]) addEventListener(t, () => heard++, true); 0');
      await app.send('side forward 50 25'); await stays('/links'); assert.equal(await app.js('heard'), '0');
      await app.send('do print'); await covered(true); await app.send('side back 50 25'); await stays('/links'); await app.send('close-sheet'); await covered(false);
      await app.send('side back 50 25'); await app.loaded(at('/a')); await app.send('side forward 50 -20'); await app.loaded(at('/links')); await app.send('side back 50 -20'); await app.loaded(at('/a'));
      assert.equal((await app.state()).tabs.length, 1);
    }),
    check('the address of a link says where it goes, whatever its page wrote', '/links', async app => {
      const shown = async selector => { await app.send('hover out'); await until('nothing', async () => !(await app.state()).link); return app.hover(selector); };
      assert.equal((await shown('#trick')).text, 'http://evil.test/login'); assert.match((await shown('#far')).text, /^http:\/\/….*evil\.test/); const { text } = await shown('#huge'); assert.match(text, /^data:text\/html,x+$/); assert.equal(text.length, 1000);
      assert.deepEqual(await shown('#corner'), { text: at('/a'), right: true });
    }),
  ]);
});
