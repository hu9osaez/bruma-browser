// back.mjs <out.jsonl> [apps at once=3]: how long a front page takes to be drawn when somebody is back, frozen and discarded, and the MB that discarding it frees. Real sites, so the network counts.
import fs from 'node:fs'; import { LISTS, launch, sleep, temporary, until, usage } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
const [out, count = 3] = process.argv.slice(2), texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)])), now = Date.now;
const NEWS = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://www.theverge.com/', 'https://en.wikipedia.org/wiki/WebKit'];
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }), ready = temporary('rules'); { const app = await launch({ blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
const DRAWN = `(p => p ? performance.timeOrigin + p.startTime : 0)(performance.getEntriesByName('first-contentful-paint')[0]) + ''`;
await Promise.all(Array.from({ length: +count }, async (_, run) => {
  const app = await launch({ blocking: blocking(ready), suspends_s: 5 }, 'about:blank'), write = row => fs.appendFileSync(out, JSON.stringify({ run, ...row }) + '\n');
  try {
    for (const url of NEWS) { await app.send(`do new-tab ${url}`); await Promise.race([app.loaded(url).catch(() => {}), sleep(10_000)]); }
    await app.send('do select-tab 0'); await sleep(18_000);
    for (const [i, url] of NEWS.entries()) {
      const site = new URL(url).host, tab = i + 1; let t0 = now(); await app.send(`do select-tab ${tab}`); await app.js(`drawn = 0; requestAnimationFrame(() => requestAnimationFrame(() => drawn = Date.now())); 0`);
      const frozen = +(await until('drawn', async () => +(await app.js(`drawn + ''`)) && app.js(`drawn + ''`))) - t0;
      await app.send('do select-tab 0'); await sleep(1500); const before = usage(app.pid).mb; await app.send(`do sleep-tab ${tab}`).catch(() => {}); await sleep(2500);
      if (!(await app.state()).tabs[tab].asleep) { write({ site, frozen, discarded: null }); continue; }
      const freed = before - usage(app.pid).mb; t0 = now(); await app.send(`do select-tab ${tab}`);
      const discarded = +(await until('drawn', async () => { const at = +(await app.js(DRAWN).catch(() => 0)); return at > t0 && at; })) - t0;
      write({ site, frozen: Math.round(frozen), discarded: Math.round(discarded), freed: Math.round(freed) }); await app.send('do select-tab 0');
    }
  } finally { await app.kill(); }
}));
process.exit();
