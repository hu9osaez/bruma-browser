// tabs.mjs <engine> [counts=1,10,30] [settle_s=15] [window_s=10]
// Opens the ten apps of bench/pages.mjs one by one, each on its own site and in front, and reads the memory and the
// processor of the whole app. A reading only stands with the window in sight and
// with as many elements on each page (`pages`) as in the other engines.
import { engines, usage, seen, sleep } from './drive.mjs';
import { url } from '../../bench/pages.mjs';
import { spent } from '../../bench/app.mjs';
import { loadavg } from 'node:os';
const [, , name, counts = '1,10,30', settle = '15', span = '10'] = process.argv;
await fetch('http://localhost:8765/forget');
const engine = await engines[name](), pages = []; let open = 0;
try {
  for (const count of counts.split(',').map(Number)) {
    const began = usage(engine.pid).cpu_s;
    while (open < count) {
      const at = url(open++); await engine.open(at);
      const report = await fetch(`http://localhost:8765/wait?kind=page&at=${new URL(at).host}&ms=30000`);
      pages.push(report.ok ? (await report.json()).nodes : 0);
    }
    const loaded = usage(engine.pid).cpu_s, sight = seen(engine.pid).seen;
    await sleep(settle * 1000); const first = usage(engine.pid); await sleep(span * 1000); const last = usage(engine.pid), idle = spent(first, last, span);
    const by = {}; for (const { name: process, mb } of last.procs) { const k = process.replace(/^com\.apple\./, ''); by[k] = [(by[k]?.[0] ?? 0) + 1, +((by[k]?.[1] ?? 0) + mb).toFixed(1)]; }
    // Shader compilers are a service of macOS that comes and goes with the first drawings.
    const compilers = by.MTLCompilerService?.[1] ?? 0;
    console.log(JSON.stringify({ engine: name, version: engine.version, tabs: count, mb: +(last.mb - compilers).toFixed(1), compilers, procs: last.count, load_cpu_s: +(loaded - began).toFixed(2),
      idle_cpu: +idle.cpu_pct.toFixed(2), idle_mw: +idle.mw.toFixed(1), seen: Math.min(sight, seen(engine.pid).seen), pages: pages.slice(0, 10), whole: pages.filter(Boolean).length, load: +loadavg()[0].toFixed(1), by }));
  }
} finally { await engine.stop(); }
process.exit(0);
