// web.mjs <engine> <news|apps>: public pages, without an account. Whether each one arrives whole, and what all of them cost together.
// Pages change with each visit, so this is a check and not a benchmark. No engine blocks ads here, save for what it has built in.
import fs from 'node:fs'; import path from 'node:path'; import os from 'node:os';
import { engines, usage, seen, sleep } from './drive.mjs';
const [, , name, list = 'news'] = process.argv;
const lists = {
  news: ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://www.theverge.com/', 'https://en.wikipedia.org/wiki/WebKit'],
  apps: ['https://github.com/servo/servo', 'https://www.youtube.com/watch?v=jNQXAC9IVRw', 'https://www.google.com/maps', 'https://excalidraw.com/', 'https://duckduckgo.com/?q=webkit', 'https://developer.mozilla.org/en-US/docs/Web/API', 'https://www.reddit.com/r/programming/', 'https://www.mercadolibre.cl/'],
};
const engine = await engines[name](), sites = [], limit = (promise, ms) => Promise.race([promise, sleep(ms).then(() => { throw Error('timeout'); })]);
const shots = process.env.SHOTS; let shown;
try {
  for (const url of lists[list].filter(u => !process.env.SKIP || !u.includes(process.env.SKIP))) {
    const site = { url }; let old = false; sites.push(site);
    try { await limit(engine.open(url), 45_000); } catch (error) { site.open = String(error).slice(0, 120); }
    await sleep(6000);
    try {
      const said = await limit(engine.run(`const v = document.querySelector('video'); return { at: location.href, title: document.title.slice(0, 60), nodes: document.querySelectorAll('*').length, text: (document.body ? document.body.innerText : '').length,
        images: [].filter.call(document.images, i => i.complete && i.naturalWidth > 1).length, of: document.images.length, high: document.documentElement.scrollHeight, video: v ? [v.readyState, Math.round(v.currentTime), v.error && v.error.code] : null };`), 15_000);
      // Without a new tab, the engine looks at the one before.
      old = said.at === shown; shown = said.at; if (old) throw Error('it is still the page before'); Object.assign(site, said);
    } catch (error) { site.failed = String(error).slice(0, 160); }
    if (shots && engine.shot && !old) try { fs.writeFileSync(path.join(shots, `${name}-${new URL(url).host}.png`), await limit(engine.shot(), 15_000)); } catch (error) { site.shot = String(error).slice(0, 80); }
  }
  // The window has to be in sight the whole time, and every page still there.
  let least = 1; const watched = async seconds => { for (let n = 0; n < seconds; n += 5) { await sleep(5000); if (!engine.hidden) least = Math.min(least, seen(engine.pid).seen); } };
  await watched(15); const first = usage(engine.pid); await watched(20); const last = usage(engine.pid);
  const still = engine.pages ? (await engine.pages()).length : null;
  const before = Object.fromEntries(first.procs.map(p => [p.pid, p.cpu_s]));
  const cpu = last.procs.reduce((sum, p) => sum + Math.max(0, p.cpu_s - (before[p.pid] ?? 0)), 0);
  const heavy = last.procs.map(p => [p.name.replace('com.apple.', ''), p.mb, +(5 * Math.max(0, p.cpu_s - (before[p.pid] ?? 0))).toFixed(1)]).sort((a, b) => b[2] - a[2]).slice(0, 8);
  console.log(JSON.stringify({ engine: name, version: engine.version, list, mb: last.mb, procs: last.count, idle_cpu: +(100 * cpu / 20).toFixed(2), seen: engine.hidden ? null : least, still, load: +os.loadavg()[0].toFixed(1), heavy, sites }));
} finally { await engine.stop(); }
process.exit(0);
