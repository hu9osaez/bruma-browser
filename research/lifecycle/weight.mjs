// weight.mjs <out.jsonl> [apps at once=3]: whether the memory of the process of a tab says what sleeping it frees, and how long that takes. Real sites, one after the other in one app.
import fs from 'node:fs'; import { launch, sleep, usage } from '../../bench/app.mjs'; import { NEWS, blocking } from './news.mjs';
const [out, count = 3] = process.argv.slice(2);
await Promise.all(Array.from({ length: +count }, async (_, run) => {
  const app = await launch({ blocking, suspends_s: 5 }, 'about:blank');
  try {
    for (const url of NEWS) { await app.send(`do new-tab ${url}`); if (!await Promise.race([app.loaded(url), sleep(5_000)])) console.log('still loading', url); }
    await app.send('do select-tab 0'); await sleep(15_000);
    for (const [i, url] of NEWS.entries()) {
      const before = usage(app.pid), start = Date.now(), at = []; await app.send(`do sleep-tab ${i + 1}`).catch(() => {});
      while (Date.now() - start < 3000) { at.push([Date.now() - start, Math.round(usage(app.pid).mb)]); await sleep(50); }
      const after = usage(app.pid), alive = new Set(after.procs.map(p => p.pid)), gone = before.procs.filter(p => !alive.has(p.pid)), freed = before.mb - after.mb;
      // One that stays, or that frees nothing, has no time to tell.
      const slept = (await app.state()).tabs[i + 1].asleep; fs.appendFileSync(out, JSON.stringify({ run, site: new URL(url).host, slept, own: Math.round(gone.reduce((sum, p) => sum + p.mb, 0)), freed: Math.round(freed), ms: slept && freed > 0 ? at.find(([, mb]) => before.mb - mb >= 0.9 * freed)?.[0] : undefined }) + '\n');
    }
  } finally { await app.kill(); }
}));
process.exit();
