// What happens to the files that a person downloads. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process'; import { fileURLToPath } from 'node:url';
import { launch, readers, sleep, temporary, until } from '../bench/app.mjs'; import { listen } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
const big = Buffer.alloc(2_000_000, 'Bruma downloads this. ');
const objects = ['<</Type/Catalog/Pages 2 0 R>>', '<</Type/Pages/Kids[3 0 R]/Count 1>>', '<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>'].map((one, i) => `${i + 1} 0 obj${one}endobj\n`), start = '%PDF-1.4\n';
const place = i => String((start + objects.slice(0, i).join('')).length).padStart(10, '0');
const pdf = Buffer.from(`${start}${objects.join('')}xref\n0 4\n0000000000 65535 f \n${objects.map((_, i) => `${place(i)} 00000 n \n`).join('')}trailer<</Size 4/Root 1 0 R>>\nstartxref\n${+place(3)}\n%%EOF\n`);
const inside = `data:application/pdf;base64,${pdf.toString('base64')}`;
const links = [
  '<a id=file href=/a.zip>file</a>', '<a id=attached href=/attached>attached</a>', '<a id=named download="named.txt" href=/plain>named</a>', '<a id=data download="data.txt" href="data:text/plain,some%20data">data</a>', '<a id=blob>blob</a>', `<a id=pdf download="Contrato.PDF" href="${inside}">pdf</a>`, '<a id=broken download="roto.pdf" href="data:text/html,<title>Error</title>">broken</a>',
  '<a id=blank target=_blank href=/a.zip>blank</a>', '<a id=missing download href=/missing.zip>missing</a>', '<a id=plain href=/plain>plain</a>', '<a id=moved href=/moved>moved</a>',
].join('<br>');
const pages = {
  '/links': `<title>Links</title>${links}<script>blob.href = URL.createObjectURL(new Blob(['a blob'])); blob.download = 'blob.txt'</script>`,
  '/other': '<title>Other</title>other',
  '/many': `<title>Many</title><button id=go>go</button><script>let n = 0; go.onclick = () => { const t = setInterval(() => { const a = document.createElement('a'); a.download = 'many' + ++n + '.txt'; a.href = 'data:text/plain,' + n; a.click(); if (n % 4 === 0) clearInterval(t); }, 300) }</script>`,
  // Three files with one click, but late enough to look like the page's own idea.
  '/batch': `<title>Batch</title><button id=go>go</button><script>go.onclick = () => ['/a.zip?1', '/a.zip?2', '/dies'].forEach((href, i) => setTimeout(() => { const a = document.createElement('a'); a.download = ''; a.href = href; a.click(); }, 400 * i))</script>`,
  '/opener': `<title>Opener</title><button id=go>go</button><script>go.onclick = () => { const w = open(''); w.document.write('<title>Filled</title><a id=file href=/a.zip>file</a>'); w.document.close(); }</script>`,
  // What some sites do with a PDF that came inside an answer. WebKit shows no `data:` page that another one asks for.
  '/inside': `<title>Inside</title><a id=link href="${inside}">link</a> <a id=blank target=_blank href="${inside}">blank</a> <button id=window onclick="window.open('${inside}')">window</button> <button id=place onclick="location.href = '${inside}'">place</button> <a id=page target=_blank href="data:text/html,<title>Trap</title>">page</a><iframe id=frame src="${inside}"></iframe>`,
  '/buy': '<title>Buy</title><form id=f method=post action=/bought></form>',
};
const served = { '/plain': ['text/plain', 'plain text'], '/a.zip': ['application/zip', 'a zip'], '/doc.pdf': ['application/pdf', pdf] };
let server, never = false; const posts = {}; const held = [], ranges = [];
before(async () => {
  server = await listen((q, s) => {
    const url = new URL(q.url, 'http://x'), attached = name => ({ 'content-type': 'application/octet-stream', 'content-disposition': `attachment; filename="${name}"` });
    if (q.method === 'POST') { posts[q.url] = (posts[q.url] ?? 0) + 1; if (q.url === '/receipt') return s.writeHead(500, attached('receipt.zip')).end(); return q.url === '/ticket' ? s.writeHead(200, { 'content-type': 'application/pdf' }).end(pdf) : s.writeHead(200, { 'content-type': 'text/html' }).end('<title>Bought</title>thanks'); }
    if (pages[url.pathname]) return s.writeHead(200, { 'content-type': 'text/html' }).end(pages[url.pathname]);
    if (served[url.pathname]) return s.writeHead(200, { 'content-type': served[url.pathname][0] }).end(served[url.pathname][1]);
    if (url.pathname === '/never') return never = true;
    if (url.pathname === '/moved') return s.writeHead(302, { location: `http://127.0.0.1:${server.port}/a.zip` }).end();
    if (url.pathname === '/endless') return s.writeHead(200, { ...attached('endless.bin'), 'content-length': '9223372036854775807' }).write('x');
    if (url.pathname === '/attached') return s.writeHead(200, { ...attached('attached.txt'), 'content-type': 'text/plain' }).end('attached text');
    if (url.pathname === '/called') return s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': `attachment; filename*=UTF-8''${encodeURIComponent(url.searchParams.get('name'))}` }).end('called');
    // The first half comes at once. The rest waits for `release`, or never comes from a server that dies.
    if (['/slow', '/plainslow', '/dies'].includes(url.pathname)) {
      const from = +(q.headers.range?.match(/bytes=(\d+)-/)?.[1] ?? 0), resumes = url.pathname !== '/plainslow'; if (from) ranges.push([at(q.url), from]);
      const headers = { ...attached('big.bin'), ...resumes && { 'accept-ranges': 'bytes', etag: '"one"' } };
      if (from && resumes) return s.writeHead(206, { ...headers, 'content-length': big.length - from, 'content-range': `bytes ${from}-${big.length - 1}/${big.length}` }).end(big.subarray(from));
      s.writeHead(200, { ...headers, 'content-length': big.length }).write(big.subarray(0, 1_000_000));
      if (url.pathname === '/dies') return setTimeout(() => s.destroy(), 300);
      return held.push({ run: url.searchParams.get('run'), end: () => s.end(big.subarray(1_000_000)) });
    }
    s.writeHead(404, { 'content-type': 'text/html' }).end('<title>No</title>no');
  });
});
after(() => server.close());
const at = p => `http://localhost:${server.port}${p}`;
const rows = async app => (await app.send('inner')).state.rows.map(r => r.day ?? `${r.name} | ${r.line}`);
const submit = async (app, p) => { await app.send(`do go ${at('/buy')}`); await app.loaded(at('/buy')); await app.js(`f.action = '${p}'; f.submit(); 0`); await app.loaded(at(p)); return posts[p]; };

test('Downloads', { concurrency: 4 }, async t => {
  const check = (name, first, body, config = {}) => t.test(name, async () => {
    const profile = temporary('profile'), folder = path.join(profile, 'Downloads'); let app = await launch({ profile, ...config }, at(first));
    const again = async (meanwhile = () => {}) => { await app.quit(); meanwhile(path.join(profile, 'downloads.json')); return app = await launch({ profile, ...config }); };
    const slow = at(`/slow?run=${profile}`), release = () => held.filter(one => one.run === profile).forEach(one => one.end());
    const files = () => fs.existsSync(folder) ? fs.readdirSync(folder).sort() : [], read = name => fs.readFileSync(path.join(folder, name));
    const are = (...states) => until(`downloads ${states}`, async () => { const d = (await app.state()).downloads; return d.length === states.length && d.every((one, i) => one.state === states[i]) && d; })
      .catch(async e => { throw Error(`${e.message}, and they are ${JSON.stringify((await app.state()).downloads)}`); });
    const half = () => until('half a file', async () => (await app.state()).downloads[0]?.received >= 1_000_000);
    try { await app.loaded(at(first)); await body({ app, folder, files, read, are, half, slow, release, again, profile }); } finally { await app.kill(); }
  });
  const slowly = [
    check('while it runs only an unfinished file is there; cancelled it goes away, and it continues where it was', '/links', async ({ app, files, read, are, half, slow }) => {
      await app.send(`do go ${slow}`); await half(); assert.deepEqual(files(), ['big.bin.download']); const [{ id, total }] = await are('running'); assert.equal(total, big.length);
      await app.send(`do cancel-download ${id}`); const [stopped] = await are('cancelled'); assert.equal(stopped.line, 'Cancelada'); assert.deepEqual(files(), []);
      await app.send(`do resume-download ${id}`); await are('done'); assert.deepEqual(files(), ['big.bin']); assert.ok(read('big.bin').equals(big)); assert.deepEqual(ranges.filter(([url]) => url === slow), [[slow, 1_000_000]]);
    }),
    check('the icon in the Dock says how far they are, and nothing once none runs', '/links', async ({ app, are, half, slow, release }) => {
      const dock = async () => { const { dock: d } = await app.state(); return d ? `${d.percent} % of ${d.running}` : 'nothing'; }, says = text => until(text, async () => await dock() === text, 5000); assert.equal(await dock(), 'nothing');
      await app.send(`do go ${slow}`); await half(); await says('50 % of 1'); await app.send(`do go ${at('/endless')}`); await says('0 % of 2');
      await app.send(`do cancel-download ${(await app.state()).downloads[0].id}`); await says('50 % of 1'); release(); await are('cancelled', 'done'); await says('nothing');
    }),
    check('a server without ranges starts again', '/links', async ({ app, files, read, are, half, slow, release }) => {
      await app.send(`do go ${slow.replace('slow', 'plainslow')}`); await half(); const [{ id }] = await are('running');
      await app.send(`do cancel-download ${id}`); await are('cancelled'); assert.deepEqual(files(), []);
      await app.send(`do resume-download ${id}`); await until('half again', () => files()[0] === 'big.bin.download'); await half(); release(); await are('done'); assert.deepEqual(files(), ['big.bin']); assert.ok(read('big.bin').equals(big));
    }),
    check('a server that dies half way says so, and the download can continue', '/links', async ({ app, files, read, are }) => {
      await app.send(`do go ${at('/dies')}`); const [one] = await are('failed'); assert.equal(one.line, 'Se cortó la conexión'); assert.deepEqual(files(), []);
      await app.send(`do resume-download ${one.id}`); await are('done'); assert.ok(read('big.bin').equals(big));
    }),
    check('closing the tab of a download does not break it', '/links', async ({ app, read, are, half, slow, release }) => {
      await app.send(`do new-tab ${at('/links')}`); await app.loaded(at('/links')); await app.send(`do go ${slow}`); await half();
      await app.send('do close-tab'); await sleep(500); release(); await are('done'); assert.ok(read('big.bin').equals(big));
    }),
    check('a tab that sleeps does not break its download', '/links', async ({ app, read, are, half, slow, release }) => {
      await app.send(`do go ${slow}`); await half(); await app.send(`do new-tab ${at('/other')}`); await app.loaded(at('/other'));
      await until('sleep', async () => (await app.state()).tabs[0].asleep); await sleep(500); release(); await are('done'); assert.ok(read('big.bin').equals(big));
    }, { memory: { idle_ms: 300 } }),
    check('closing Bruma in the middle asks first, and leaves no unfinished file', '/links', async ({ app, files, half, slow }) => {
      await app.send(`do go ${slow}`); await half(); await app.send('do close-tab');
      const { dialog, tabs } = await app.state(); assert.equal(dialog.title, 'Hay una descarga en curso. ¿Salir igual?'); assert.equal(tabs.length, 1);
      await app.send('answer Cancelar'); assert.equal((await app.state()).downloads[0].state, 'running'); assert.deepEqual(files(), ['big.bin.download']);
      await app.send('do close-tab'); await app.send('answer Salir').catch(() => {}); assert.equal(await app.exited, 0); assert.deepEqual(files(), []);
    }),
    check('an automated run ends without a question, and leaves no unfinished file', '/links', async ({ app, files, half, slow }) => {
      await app.send(`do go ${slow}`); await half(); await app.quit(); assert.deepEqual(files(), []);
    }),
    check('the page follows a download, stops it and goes on with it', '/links', async ({ app, are, half, slow, release }) => {
      await app.send(`do go ${slow}`); await half(); await app.send('do show-downloads'); const one = async () => (await app.send('inner')).state.rows[1]; await until('half a bar', async () => (await one()).part === 0.5); assert.match((await one()).line, /^1 MB de 2 MB/);
      await app.send('inner press Cancelar: big.bin'); await are('cancelled'); assert.equal((await one()).line, 'Cancelada'); await app.send('inner press Continuar: big.bin'); await are('done'); assert.equal((await one()).line, '2 MB · localhost');
      await app.send(`do go ${slow}`); await half(); await app.send('do show-downloads'); await app.send('inner press Vaciar la lista'); await are('running'); release(); await are('done');
    }),
    check('the button comes with a download, says how far it is, and goes away a while after the last one', '/links', async ({ app, are, half, slow, release }) => {
      const button = async () => (await app.state()).downloadButton; assert.equal(await button(), null); await assert.rejects(app.send('do toggle-download-list'), /no recent downloads/);
      await app.send(`do go ${slow}`); await half(); await until('half', async () => (await button())?.label === 'Descargas: 50 %'); await sleep(1500); assert.ok(await button());
      release(); await are('done'); assert.equal((await button()).label, 'Descargas'); await until('gone', async () => await button() === null, 5000); assert.equal((await app.state()).downloads.length, 1);
      // While the list is open it stays, and it does not wait again after that.
      await app.click('#file'); await are('done', 'done'); await app.send('do toggle-download-list'); await sleep(1500); assert.equal((await button()).open, true); await app.send('do toggle-download-list'); await until('closed', async () => await button() === null, 1000);
      await app.click('#attached'); await are('done', 'done', 'done'); assert.ok(await button()); await app.send('do clear-downloads'); assert.equal(await button(), null);
    }, { downloads: { stays_ms: 1000 } }),
    check('the button says that one failed until somebody looks', '/links', async ({ app, are }) => {
      const button = async () => (await app.state()).downloadButton, failed = { label: 'Descargas: una falló', failed: true, open: false }; await app.click('#missing'); await are('failed'); assert.deepEqual(await button(), failed); await sleep(800); assert.deepEqual(await button(), failed);
      await app.send('do toggle-download-list'); assert.deepEqual(await button(), { label: 'Descargas', failed: false, open: true }); await app.send('inner press Ver todas'); await until('page', async () => (await app.state()).address === 'bruma://downloads'); await until('gone', async () => await button() === null);
      await app.send('do select-tab 0'); await app.click('#missing'); await are('failed', 'failed'); assert.equal((await button()).failed, true); await app.send('do show-downloads'); await until('seen', async () => !(await button())?.failed);
    }, { downloads: { stays_ms: 300 } }),
    check('the list shows itself for a while with every file, and stays for who opened it', '/links', async ({ app, are }) => {
      const open = async () => (await app.state()).downloadButton?.open ?? false, shown = async is => until(`list open: ${is}`, async () => await open() === is, 5000); assert.equal(await open(), false);
      await app.js("addEventListener('blur', () => document.title = 'lost the keys'); 0");
      const done = []; for (const id of ['data', 'blob']) { await app.click(`#${id}`); done.push('done'); await are(...done); await shown(true); await shown(false); }
      assert.equal((await app.state()).tabs[0].title, 'Links');
      // It is still fading away when the next one comes.
      await app.send('do toggle-download-list'); await app.send('do toggle-download-list'); await app.click('#data'); done.push('done'); await are(...done); await sleep(600); assert.equal(await open(), true); await shown(false);
      await app.send('do toggle-download-list'); await app.click('#file'); await are('done', ...done); await sleep(2100); assert.equal(await open(), true);
      await app.send('do show-downloads'); await app.send('do select-tab 0'); await shown(false); await app.click('#missing'); await are('failed', 'done', ...done); await sleep(300); assert.equal(await open(), false);
    }, { downloads: { shows_ms: 1300 } }),
    check('a click on a PDF that came opens it in a tab, which comes back', '/links', async ({ app, again, are, files }) => {
      const shows = async () => until('the PDF', async () => { const s = await app.state(), { url, loading } = s.tabs[s.active]; return !loading && url?.startsWith('file:') && url.endsWith('/Contrato.PDF') && s.tabs[s.active].title === 'Contrato.PDF' && await app.js('document.contentType') === 'application/pdf' && s; });
      const open = async () => (await app.state()).downloadButton?.open, list = () => until('the list', open), closed = () => until('closed', async () => !await open());
      await app.click('#pdf'); await are('done'); await list(); await app.send('click-download 0'); const { tabs, active } = await shows(); assert.deepEqual([tabs.length, active], [2, 1]); await closed();
      // The ones that somebody opens, the list and the page, do the same.
      await app.send('do select-tab 0'); await app.send('do toggle-download-list'); await app.send('click-download 0'); await until('another tab', async () => (await app.state()).tabs.length === 3); await shows(); await closed();
      await app.send('do show-downloads'); const { at } = (await app.send('inner')).state.rows.find(r => r.name); await app.send(`click ${at.join(' ')}`); await until('one more', async () => (await app.state()).tabs.length === 5); await shows();
      await app.send('do reload'); await shows(); assert.deepEqual(files(), ['Contrato.PDF']);
      const { active: last } = await app.state(); await sleep(2500); app = await again(); await app.wake(last); await shows();
    }, { downloads: { shows_ms: 3000 } }),
    check('a PDF of the disk may read nothing else, also after a sleep, in the next run and from the page after it', '/links', async ({ app, again }) => {
      // The sandbox always allows the temporary folder.
      const folder = fs.mkdtempSync(fileURLToPath(new URL('../build/disk-', import.meta.url))), of = name => path.join(folder, name), url = `file://${of('one.pdf')}`, page = `file://${of('page.html')}`;
      fs.writeFileSync(of('one.pdf'), pdf); fs.writeFileSync(of('page.html'), '<title>Page</title>');
      const alone = async () => { await app.loaded(url); assert.equal(await app.js('document.contentType'), 'application/pdf'); assert.ok(readers(app.pid, of('one.pdf'))); assert.equal(readers(app.pid, of('page.html')), 0); };
      const sleeps = async () => { await app.send('do select-tab 0'); await app.send('do sleep-tab 1'); await until('asleep', async () => (await app.state()).tabs[1].asleep); await app.wake(1); }, next = async () => { await sleep(2500); app = await again(); await app.wake(1); };
      try {
        await app.send(`open ${url}`); await alone(); await assert.rejects(app.send('do save-page'), /nothing to save/); await app.send('do reload'); await alone(); await sleeps(); await alone(); await next(); await alone();
        for (const comes of [sleeps, next]) {
          await app.send(`do go ${at('/other')}`); await app.loaded(at('/other')); await app.send('do back'); await alone(); await app.send(`do go ${at('/other')}`); await app.loaded(at('/other'));
          await comes(); await app.loaded(at('/other')); assert.equal((await app.state()).canGoBack, false); await app.send(`do go ${url}`); await alone();
        }
        // A page of the disk still finds what it needs, in the same tab too.
        await app.send(`do go ${page}`); await until('the page', async () => (await app.state()).tabs[1].title === 'Page'); assert.equal(readers(app.pid, of('page.html')), 1);
      } finally { fs.rmSync(folder, { recursive: true }); }
    }),
    check('a broken PDF from another app says so, also when it starts Bruma', '/links', async ({ app, profile }) => {
      const file = path.join(profile, 'roto.pdf'), says = async app => { await until('the notice', async () => (await app.state()).dialog?.title === 'No se pudo abrir «roto.pdf»'); await app.send('answer Aceptar'); }; fs.writeFileSync(file, '<title>Error</title>');
      await app.send(`open file://${file}`); await says(app); assert.equal((await app.state()).tabs.length, 1);
      const other = await launch({ profile: temporary('profile') }, `file://${file}`); try { await says(other); assert.deepEqual((await other.state()).tabs.map(tab => tab.url), [""]); } finally { await other.kill(); }
    }),
    check('a PDF of a private tab opens in another one', '/links', async ({ app, are }) => {
      await app.send(`do new-private-tab ${at('/links')}`); await app.loaded(at('/links')); await app.click('#pdf'); await are('done'); await until('the list', async () => (await app.state()).downloadButton?.open); await app.send('click-download 0');
      await until('the PDF', async () => { const s = await app.state(), t = s.tabs[s.active]; return s.tabs.length === 3 && t.private && t.url?.endsWith('/Contrato.PDF'); });
    }, { downloads: { shows_ms: 3000 } }),
    check('a file that somebody deleted meanwhile says so, in the list and in the page, and so does a broken PDF', '/links', async ({ app, are, folder }) => {
      const says = async (name = 'Contrato.PDF') => { await until('the notice', async () => (await app.state()).dialog?.title === `No se pudo abrir «${name}»`); await app.send('answer Aceptar'); }, away = () => fs.rmSync(path.join(folder, 'Contrato.PDF'));
      await app.click('#pdf'); await are('done'); await until('the list', async () => (await app.state()).downloadButton?.open); away(); await app.send('click-download 0'); await says(); assert.equal((await app.state()).tabs.length, 1);
      await app.click('#pdf'); await are('done', 'done'); await app.send('do show-downloads'); const { at } = (await app.send('inner')).state.rows.find(r => r.name); away(); await app.send(`click ${at.join(' ')}`); await says(); assert.equal((await app.state()).tabs.length, 2);
      await until('its row', async () => (await rows(app)).filter(r => r.endsWith('Ya no está en la carpeta donde se guardó')).length === 2);
      await app.send('do select-tab 0'); await app.click('#broken'); await are('done', 'done', 'done'); await until('the list', async () => (await app.state()).downloadButton?.open); await app.send('click-download 0'); await says('roto.pdf'); assert.equal((await app.state()).tabs.length, 2);
    }, { downloads: { shows_ms: 3000 } }),
    check('the buttons of the list take the first click too, and it opens nothing', '/links', async ({ app, are, half, slow }) => {
      await app.send(`do go ${slow}`); await half(); await until('the list', async () => (await app.state()).downloadButton?.open); await sleep(600);
      await app.send('click-download 0 button'); await are('cancelled'); const { tabs, downloadButton } = await app.state(); assert.deepEqual([tabs.length, downloadButton.open], [1, true]);
    }, { downloads: { shows_ms: 5000 } }),
    check('the list shows itself for what somebody allows', '/many', async ({ app, are }) => {
      await app.click('#go'); await until('question', async () => (await app.state()).dialog); await until('4 files', async () => await app.js('String(n)') === '4'); await sleep(900); assert.equal((await app.state()).downloadButton.open, false);
      await app.send('answer Permitir'); await are('done', 'done', 'done', 'done'); await until('the list', async () => (await app.state()).downloadButton.open, 3000);
    }, { downloads: { shows_ms: 700 } }),
  ];
  await Promise.all(slowly);
  await Promise.all([
    check('files, attachments and links with a name end in the folder, and the page stays', '/links', async ({ app, files, read, are }) => {
      const wanted = { file: ['a.zip', 'a zip'], attached: ['attached.txt', 'attached text'], named: ['named.txt', 'plain text'], data: ['data.txt', 'some data'], blob: ['blob.txt', 'a blob'] }, done = [];
      for (const [id, [name, text]] of Object.entries(wanted)) { await app.click(`#${id}`); done.push('done'); const [one] = await are(...done); assert.equal(one.name, name); assert.equal(read(name).toString(), text); }
      assert.equal(files().length, 5); const { tabs, address, dialog } = await app.state(); assert.deepEqual([tabs.length, tabs[0].title, address, dialog], [1, 'Links', at('/links'), null]);
    }),
    check('a PDF inside an address shows in its tab when a page opens it, and is in no file of Bruma', '/inside', async ({ app, files, again, profile }) => {
      const shows = () => until('the PDF', async () => { const s = await app.state(), { url, loading } = s.tabs[s.active]; return !loading && url?.startsWith('data:application/pdf') && await app.js('document.contentType') === 'application/pdf' && s; });
      for (const id of ['blank', 'window']) { await app.click(`#${id}`); const { tabs, active } = await shows(); assert.deepEqual([tabs.length, active], [2, 1]); await app.send('do close-tab'); }
      await app.click('#link', 'command'); await until('a tab', async () => (await app.state()).tabs.length === 2); await app.send('do select-tab 1'); await shows(); await app.send('do reload'); await shows(); await app.send('do close-tab');
      for (const id of ['link', 'place']) { await app.click(`#${id}`); await shows(); await app.send('do back'); await app.loaded(at('/inside')); await app.send('do forward'); await shows(); await app.send('do back'); await app.loaded(at('/inside')); }
      await app.click('#page'); await sleep(500); const { tabs, downloads } = await app.state(); assert.ok(tabs.every(t => t.title !== 'Trap')); assert.deepEqual([downloads, files()], [[], []]);
      await app.send('do select-tab 0'); await app.click('#window'); await shows(); await sleep(5500); app = await again(); assert.ok((await app.state()).tabs.every(t => !t.url?.startsWith('data:')));
      const kept = fs.readdirSync(profile, { recursive: true }).map(f => path.join(profile, f)).filter(f => fs.statSync(f).isFile()); for (const f of kept) assert.ok(!fs.readFileSync(f).includes(pdf.toString('base64').slice(0, 60)), f);
    }),
    check('a file never takes the place of another', '/links', async ({ app, folder, files, read, are }) => {
      fs.mkdirSync(folder, { recursive: true }); fs.writeFileSync(path.join(folder, 'a.zip'), 'mine');
      await app.click('#file'); await are('done'); await app.click('#file'); await are('done', 'done');
      assert.deepEqual(files(), ['a (1).zip', 'a (2).zip', 'a.zip']); assert.equal(read('a.zip').toString(), 'mine');
    }),
    check('two files with the same name can come at once, and one that appears meanwhile stays', '/links', async ({ app, folder, files, read, are, half, slow, release }) => {
      await app.send(`do go ${slow}`); await half(); await app.send(`do go ${slow}`); await are('running', 'running'); await half(); assert.deepEqual(files(), ['big (1).bin.download', 'big.bin.download']);
      fs.writeFileSync(path.join(folder, 'big.bin'), 'mine'); release(); await are('done', 'done');
      assert.deepEqual(files(), ['big (1).bin', 'big (2).bin', 'big.bin']); assert.equal(read('big.bin').toString(), 'mine'); for (const n of [1, 2]) assert.ok(read(`big (${n}).bin`).equals(big));
    }),
    check('a server cannot choose a name that hides, leaves the folder or does not fit', '/links', async ({ app, folder, files, are }) => {
      const done = []; for (const name of ['.hidden.zip', '../../up.zip', 'x'.repeat(300) + '.zip']) { await app.send(`do go ${at(`/called?name=${encodeURIComponent(name)}`)}`); done.push('done'); await are(...done); }
      const names = files(); assert.equal(names.length, 3); assert.ok(names.every(n => !n.startsWith('.') && n.endsWith('.zip')), names.join()); assert.deepEqual(fs.readdirSync(path.dirname(folder)).filter(n => n.includes('up')), []);
    }),
    check('macOS knows that the file comes from the web, and from where', '/links', async ({ app, folder, are }) => {
      await app.click('#file'); await are('done');
      const file = path.join(folder, 'a.zip'), url = `$.NSURL.fileURLWithPath(${JSON.stringify(file)})`;
      const code = `ObjC.import('Foundation'); const v = Ref(); ${url}.getResourceValueForKeyError(v, $.NSURLQuarantinePropertiesKey, null); ['Type', 'AgentName'].map(k => v[0].objectForKey('LSQuarantine' + k).js).join(' ')`;
      assert.equal(execFileSync('osascript', ['-l', 'JavaScript', '-e', code]).toString().trim(), 'LSQuarantineTypeWebDownload Bruma');
      const hex = execFileSync('xattr', ['-px', 'com.apple.metadata:kMDItemWhereFroms', file]).toString().replace(/\s/g, '');
      assert.deepEqual(JSON.parse(execFileSync('plutil', ['-convert', 'json', '-o', '-', '-'], { input: Buffer.from(hex, 'hex') })), [at('/a.zip'), at('/links')]);
    }),
    check('a page that downloads on its own has to ask once, and a no is for all', '/many', async ({ app, files, are }) => {
      // The page asks for four files, one every 300 ms, and the answer is about all of them.
      const asked = () => until('question', async () => (await app.state()).dialog), requested = async n => { await until(`${n} files`, async () => await app.js('String(n)') === String(n)); await sleep(200); };
      await app.click('#go'); const dialog = await asked(); assert.equal(dialog.title, `¿Permitir que localhost:${server.port} descargue más archivos?`);
      await requested(4); await app.send('answer Cancelar'); await sleep(300); assert.equal((await app.state()).dialog, null); await are('done'); assert.deepEqual(files(), ['many1.txt']);
      await app.click('#go'); await asked(); await requested(8); await app.send('answer Permitir'); await are('done', 'done', 'done', 'done', 'done'); assert.deepEqual(files(), ['many1.txt', 'many5.txt', 'many6.txt', 'many7.txt', 'many8.txt']);
    }),
    check('a tab that only opened for a file goes away, and the page that opened it is in front', '/links', async ({ app, are }) => {
      await app.send(`do new-tab ${at('/other')}`); await app.loaded(at('/other')); await app.send('do select-tab 0');
      await app.click('#blank'); await are('done'); const { tabs, active } = await app.state(); assert.deepEqual(tabs.map(t => t.title), ['Links', 'Other']); assert.equal(active, 0);
    }),
    check('a tab that went away with its file does not come back', '/links', async ({ app, are }) => {
      await app.send(`do new-tab ${at('/other')}`); await app.loaded(at('/other')); await app.send('do close-tab'); await app.click('#blank'); await are('done');
      await app.send('do reopen-tab'); await app.loaded(at('/other')); await assert.rejects(app.send('do reopen-tab'), /no closed tab/); await are('done');
    }),
    check('a window that another page wrote stays when a file comes from it', '/opener', async ({ app, are }) => {
      await app.click('#go'); await until('window', async () => (await app.state()).tabs.map(t => t.title).join() === 'Opener,Filled'); await app.click('#file'); await are('done');
      assert.deepEqual((await app.state()).tabs.map(t => t.title), ['Opener', 'Filled']);
    }),
    check('what a page could not ask for stays in the list, and can still come', '/batch', async ({ app, files, read }) => {
      await app.click('#go'); await until('question', async () => (await app.state()).dialog); await sleep(600);
      await app.send(`do new-tab ${at('/other')}`); await app.loaded(at('/other')); assert.equal((await app.state()).dialog, null);
      const stopped = await until('the three', async () => { const all = (await app.state()).downloads, failed = all.filter(d => d.state === 'failed'); return all.length === 3 && failed.length === 2 && failed; });
      assert.equal(stopped[0].line, 'La página la empezó sin que hicieras nada'); assert.deepEqual(files(), ['a.zip']); const { id } = stopped.find(d => d.name !== 'dies');
      await app.send(`do resume-download ${id}`); await until('second file', async () => (await app.state()).downloads.find(d => d.id === id).state === 'done');
      assert.deepEqual(files(), ['a (1).zip', 'a.zip']); assert.equal(read('a (1).zip').toString(), 'a zip');
    }),
    check('a download that fails while Bruma asks about it does no harm', '/batch', async ({ app }) => {
      await app.click('#go'); await until('question', async () => (await app.state()).dialog); await sleep(2500);
      await app.send('answer Permitir'); await until('an end for all', async () => { const all = (await app.state()).downloads; return all.length === 3 && all.every(d => d.state !== 'running' && d.state !== 'changing'); });
    }),
    check('a server that promises too much does no harm', '/links', async ({ app }) => {
      await app.send(`do go ${at('/endless')}`); await until('running', async () => (await app.state()).downloads[0]?.received === 1);
      for (let i = 0; i < 6; i++) { await sleep(500); assert.equal((await app.state()).downloads[0].state, 'running'); }
    }),
    check('closing Bruma asks about a download that could go on', '/links', async ({ app, are }) => {
      await app.send(`do go ${at('/dies')}`); await are('failed'); await app.send('do close-tab');
      assert.equal((await app.state()).dialog.title, 'Hay una descarga sin terminar. ¿Salir igual?'); await app.send('answer Salir').catch(() => {}); assert.equal(await app.exited, 0);
    }),
    check('where a file comes from is kept without passwords', '/links', async ({ app, files, are, folder }) => {
      await app.send(`do go ${at('/a.zip').replace('//', '//someone:clave123@')}`); await are('done');
      const from = execFileSync('xattr', ['-p', 'com.apple.metadata:kMDItemWhereFroms', path.join(folder, files()[0])]).toString('latin1'); assert.match(from, /a\.zip/); assert.doesNotMatch(from, /clave123|someone/);
    }),
    check('an error of the server is not a file', '/links', async ({ app, files, are }) => {
      await app.click('#missing'); const [one] = await are('failed'); assert.equal(one.line, 'El archivo ya no está en el servidor'); assert.deepEqual(files(), []);
    }),
    check('a PDF is saved as it is', '/doc.pdf', async ({ app, files, read, are }) => {
      await app.send('do save-page'); await are('done'); assert.deepEqual(files(), ['doc.pdf']); assert.ok(read('doc.pdf').equals(pdf));
    }),
    check('the answer to a form is saved without sending it again', '/buy', async ({ app, files, read, are }) => {
      const sent = await submit(app, '/bought'); await app.send('do save-page'); await are('done'); assert.deepEqual(files(), ['bought.html']); assert.match(read('bought.html').toString(), /thanks/); assert.equal(posts['/bought'], sent);
      const again = await submit(app, '/ticket'); await app.send('do save-page'); await until('explanation', async () => (await app.state()).dialog?.title === 'No se puede guardar esta página'); assert.equal(posts['/ticket'], again);
    }),
    check('a failed file that a form asked for does not send the form again', '/buy', async ({ app, are }) => {
      await app.js("f.action = '/receipt'; f.submit(); 0"); const [one] = await are('failed'); await assert.rejects(app.send(`do resume-download ${one.id}`), /cannot go on/); await are('failed'); assert.equal(posts['/receipt'], 1);
    }),
    check('the list forgets what ended, and the files stay', '/links', async ({ app, files, are }) => {
      await app.click('#file'); await are('done'); await app.send('do clear-downloads'); await are(); assert.deepEqual(files(), ['a.zip']);
    }),
    check('the page keeps what other runs finished, without passwords, and forgets what somebody takes away', '/links', async ({ app, files, are, again }) => {
      await app.send(`do go ${at('/a.zip').replace('//', '//someone:clave123@')}`); await are('done'); await app.click('#attached'); await are('done', 'done'); await app.click('#missing'); await are('failed', 'done', 'done');
      const kept = file => { const text = fs.readFileSync(file, 'utf8'); assert.doesNotMatch(text, /clave123|someone|missing/); assert.equal(fs.statSync(file).mode & 0o777, 0o600); return JSON.parse(text).files.map(f => [path.basename(f.path), f.from, f.size]); };
      app = await again(file => assert.deepEqual(kept(file), [['attached.txt', at('/attached'), 13], ['a.zip', at('/a.zip'), 5]])); const s = await app.state(); assert.deepEqual([s.downloads, s.downloadButton], [[], null]);
      await app.send('do show-downloads'); assert.deepEqual(await rows(app), ['Hoy', 'attached.txt | 13 bytes · localhost', 'a.zip | 5 bytes · localhost']);
      await app.send('inner press Quitar de la lista: attached.txt'); assert.deepEqual(await rows(app), ['Hoy', 'a.zip | 5 bytes · localhost']);
      app = await again(); await app.send('do show-downloads'); assert.equal((await rows(app)).length, 2); await app.send('inner press Vaciar la lista'); assert.deepEqual(await rows(app), []); assert.equal((await app.send('inner')).texts.at(-1), 'Aquí aparecen los archivos que descargas.');
      app = await again(); await app.send('do show-downloads'); assert.deepEqual(await rows(app), []); assert.deepEqual(files(), ['a.zip', 'attached.txt']);
    }),
    check('what a private tab downloads is in no list of another run', '/links', async ({ app, files, are, again, profile }) => {
      await app.send(`do new-private-tab ${at('/links')}`); await app.loaded(at('/links')); await app.click('#file'); await are('done'); await app.send('do show-downloads'); assert.equal((await rows(app)).length, 2);
      await app.send('do select-tab 0'); await app.click('#attached'); await are('done', 'done'); app = await again(); await app.send('do show-downloads'); assert.deepEqual(await rows(app), ['Hoy', 'attached.txt | 13 bytes · localhost']);
      assert.doesNotMatch(fs.readFileSync(path.join(profile, 'downloads.json'), 'utf8'), /a\.zip/); assert.equal(files().length, 2);
    }),
    check('a list that nobody can read stays as it is', '/links', async ({ app, are, again, profile }) => {
      const file = path.join(profile, 'downloads.json'); app = await again(() => { fs.writeFileSync(file, ''); fs.chmodSync(file, 0); }); await app.send(`do go ${at('/a.zip')}`); await are('done'); await app.send('do show-downloads'); assert.equal((await rows(app)).length, 2); assert.equal(fs.statSync(file).size, 0); fs.chmodSync(file, 0o600);
    }),
    check('a file that somebody moved says so, and cannot be opened', '/links', async ({ app, folder, are }) => {
      await app.click('#file'); await are('done'); fs.renameSync(path.join(folder, 'a.zip'), path.join(folder, 'b.zip')); await app.send('do show-downloads'); assert.deepEqual(await rows(app), ['Hoy', 'a.zip | Ya no está en la carpeta donde se guardó']); await assert.rejects(app.send('inner press Mostrar en el Finder: a.zip'), /no such button/);
    }),
    check('a new file with the name of one that is gone is not that one', '/links', async ({ app, folder, are }) => {
      await app.click('#file'); await are('done'); fs.rmSync(path.join(folder, 'a.zip')); await app.click('#file'); await are('done', 'done'); await app.send('do show-downloads');
      const [, now, before] = await rows(app); assert.match(now, /^a\.zip \| 5 bytes/); assert.equal(before, 'a.zip | Ya no está en la carpeta donde se guardó');
    }),
    check('a new file with the name of one of another run is not that one', '/links', async ({ app, folder, are, again }) => {
      await app.click('#file'); await are('done'); app = await again(() => fs.rmSync(path.join(folder, 'a.zip'))); await app.send(`do go ${at('/a.zip')}`); await are('done'); await app.send('do show-downloads');
      const [, now, before] = await rows(app); assert.match(now, /^a\.zip \| 5 bytes/); assert.equal(before, 'a.zip | Ya no está en la carpeta donde se guardó');
    }),
    check('a file says who sent it, and not who sent the person there', '/links', async ({ app, are }) => {
      await app.click('#moved'); await are('done'); await app.send('do show-downloads'); assert.deepEqual(await rows(app), ['Hoy', 'a.zip | 5 bytes · 127.0.0.1']);
    }),
    check('the question about more files goes away with the page that asked', '/batch', async ({ app, files }) => {
      await app.click('#go'); await until('question', async () => (await app.state()).dialog); await app.js("location.href = '/other'; 0"); await app.loaded(at('/other'));
      await until('no question', async () => !(await app.state()).dialog); assert.equal(files().filter(f => f.endsWith('.zip')).length, 1); assert.equal((await app.state()).downloads[0].state, 'failed');
    }),
    check('a PDF of a page is of the site that is on the screen', '/links', async ({ app, are }) => {
      await app.js(`location.href = 'http://127.0.0.1:${server.port}/never'; 0`); await until('it waits', () => never); await app.send('do export-pdf'); await are('done'); await app.send('do show-downloads'); assert.match((await rows(app))[1], / · localhost$/);
    }),
    check('the button forgets the failure of a private download with its tab', '/links', async ({ app, are }) => {
      const failed = async () => (await app.state()).downloadButton.failed; await app.click('#file'); await are('done'); await app.send(`do new-private-tab ${at('/links')}`); await app.loaded(at('/links')); await app.click('#missing'); await are('failed', 'done');
      assert.equal(await failed(), true); await app.send('do close-tab'); await are('done'); assert.equal(await failed(), false);
    }),
    check('with many there is a search box, and with few there is none', '/links', async ({ app, again }) => {
      const field = async () => (await app.send('inner')).controls.some(c => c.field); await app.send('do show-downloads'); assert.equal(await field(), false);
      const all = Array.from({ length: 30 }, (_, i) => ({ path: `/nowhere/Canción ${i}.zip`, from: `https://${i % 2 ? 'odd' : 'even'}.test/x`, size: 5, at: Date.now() - i * 86400000 }));
      app = await again(file => fs.writeFileSync(file, JSON.stringify({ files: all }))); await app.send('do show-downloads'); assert.equal(await field(), true); assert.equal((await rows(app)).length, 60);
      await app.send('do find'); const { state } = await app.send('inner write cancion 7 odd'); assert.deepEqual(state.rows.filter(r => r.id).map(r => r.name), ['Canción 7.zip', 'Canción 17.zip', 'Canción 27.zip']);
      const none = await app.send('inner write lluvia'); assert.equal(none.texts.at(-1), 'Ninguna descarga tiene esas palabras.');
    }),
  ]);
  // WebKit only makes the buttons of a PDF in a window that is on the screen, so no other one may be there.
  await check('the button of a PDF saves it, also when it is the answer to a form', '/buy', async ({ app, files, read }) => {
    await app.send('look light'); const sent = await submit(app, '/ticket'); await sleep(500);
    const [w, h] = (await app.js('innerWidth + " " + innerHeight')).split(' '); await until('the button', async () => { await app.send(`click ${w / 2 + 70} ${h - 71}`); await sleep(300); return files().length; });
    await until('all of it', async () => { const all = (await app.state()).downloads; return all.length && all.every(d => d.state === 'done'); }); assert.ok(read('ticket.pdf').equals(pdf)); assert.equal(posts['/ticket'], sent);
  });
  await t.test('without a profile an automated run downloads nothing', async () => {
    const app = await launch({}, at('/links')); try { await app.loaded(at('/links')); await app.click('#file'); await sleep(1000); const s = await app.state(); assert.deepEqual([s.downloads, s.tabs[0].title], [[], 'Links']); } finally { await app.kill(); }
  });
});
