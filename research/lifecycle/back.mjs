// back.mjs <out.jsonl> [apps at once=3]: how long a front page takes to be drawn when somebody is back, frozen and discarded, and the MB that discarding it frees. Real sites, so the network counts.
import fs from 'node:fs'; import { launch, sleep, until, usage } from '../../bench/app.mjs'; import { PAINT } from '../../bench/frames.mjs'; import { NEWS, blocking } from './news.mjs';
const [out, count = 3] = process.argv.slice(2), now = Date.now;
await Promise.all(Array.from({ length: +count }, async (_, run) => {
  const app = await launch({ blocking, suspends_s: 5 }, 'about:blank'), write = row => fs.appendFileSync(out, JSON.stringify({ run, ...row }) + '\n');
  try {
    for (const url of NEWS) { await app.send(`do new-tab ${url}`); if (!await Promise.race([app.loaded(url), sleep(10_000)])) console.log('still loading', url); }
    await app.send('do select-tab 0'); await sleep(18_000);
    for (const [i, url] of NEWS.entries()) {
      const site = new URL(url).host, tab = i + 1; let t0 = now(); await app.send(`do select-tab ${tab}`); await app.js(`drawn = 0; requestAnimationFrame(() => requestAnimationFrame(() => drawn = Date.now())); 0`);
      const frozen = +(await until('drawn', async () => +(await app.js(`drawn + ''`)) && app.js(`drawn + ''`))) - t0;
      await app.send('do select-tab 0'); await sleep(1500); const before = usage(app.pid).mb; await app.send(`do sleep-tab ${tab}`).catch(() => {}); await sleep(2500);
      if (!(await app.state()).tabs[tab].asleep) { write({ site, frozen, discarded: null }); continue; }
      const freed = before - usage(app.pid).mb; t0 = now(); await app.wake(tab);
      const discarded = +(await until('drawn', async () => { const at = +(await app.js(PAINT).catch(() => 0)); return at > t0 && at; })) - t0;
      write({ site, frozen: Math.round(frozen), discarded: Math.round(discarded), freed: Math.round(freed) }); await app.send('do select-tab 0');
    }
  } finally { await app.kill(); }
}));
process.exit();
