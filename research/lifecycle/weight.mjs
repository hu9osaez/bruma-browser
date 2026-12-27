// weight.mjs <out.jsonl> [apps at once=3]: whether the memory of the process of a tab says what sleeping it frees, and how long that takes. Real sites, one after the other in one app.
import fs from 'node:fs'; import { LISTS, launch, sleep, temporary, until, usage } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
const NEWS = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://en.wikipedia.org/wiki/WebKit'];
const [out, count = 3] = process.argv.slice(2), texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }), ready = temporary('rules'); { const app = await launch({ blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
await Promise.all(Array.from({ length: +count }, async (_, run) => {
  const app = await launch({ blocking: blocking(ready), suspends_s: 5 }, 'about:blank');
  try {
    for (const url of NEWS) { await app.send(`do new-tab ${url}`); await Promise.race([app.loaded(url).catch(() => {}), sleep(5_000)]); }
    await app.send('do select-tab 0'); await sleep(15_000);
    for (const [i, url] of NEWS.entries()) {
      const before = usage(app.pid), start = Date.now(), at = []; await app.send(`do sleep-tab ${i + 1}`).catch(() => {});
      while (Date.now() - start < 3000) { at.push([Date.now() - start, Math.round(usage(app.pid).mb)]); await sleep(50); }
      const after = usage(app.pid), alive = new Set(after.procs.map(p => p.pid)), gone = before.procs.filter(p => !alive.has(p.pid)), freed = before.mb - after.mb;
      fs.appendFileSync(out, JSON.stringify({ run, site: new URL(url).host, slept: (await app.state()).tabs[i + 1].asleep, own: Math.round(gone.reduce((sum, p) => sum + p.mb, 0)), freed: Math.round(freed), ms: at.find(([, mb]) => before.mb - mb >= 0.9 * freed)?.[0] }) + '\n');
    }
  } finally { await app.kill(); }
}));
process.exit();
