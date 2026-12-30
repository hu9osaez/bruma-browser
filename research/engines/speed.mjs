// speed.mjs <engine> <speedometer|jetstream> [limit_s=900] [extra query]
// Runs one suite in a new window. Besides the score: processor time of every process, and the most memory at once.
import { engines, hear, usage, seen, sleep } from './drive.mjs'; import { spent } from '../../bench/app.mjs';
import { loadavg } from 'node:os';
const [, , name, suite, limit = '900', query = ''] = process.argv;
const address = { speedometer: 'http://localhost:8765/index.html?startAutomatically=true', jetstream: 'http://localhost:8766/index.html?startAutomatically=true' }[suite] + (query || (suite === 'speedometer' ? '&iterationCount=10' : ''));
await fetch('http://localhost:8765/forget');
const engine = await engines[name](); let done = false, cpu = 0, peak = 0, least = 1, covered = 0;
try {
  await sleep(3000);
  let last = usage(engine.pid); const began = Date.now(), busy = loadavg()[0];
  const report = hear(`http://localhost:8765/wait?kind=${suite}&ms=${limit * 1000}`).finally(() => { done = true; });
  // An engine that never says that it opened the page still ends with the limit.
  await Promise.race([engine.open(address), report]);
  while (!done) { await sleep(1000); const now = usage(engine.pid); peak = Math.max(peak, now.mb); cpu += spent(last, now, 1).cpu_pct / 100; last = now;
    // A covered window stops drawing and the suite never ends, so the run does not count.
    if (!engine.hidden) { const { seen: now } = seen(engine.pid); least = Math.min(least, now); covered = now < 0.5 ? covered + 1 : 0; if (covered > 8) throw Error('the window was covered'); } }
  const { score, metrics, results, errors } = await report ?? {};
  // JetStream nests the score of each test, and summary.py wants { <test>: score }. A shape that this does not know stays in `results`.
  const all = Object.entries(Object.values(results ?? {})[0]?.tests ?? {}).map(([test, { metrics }]) => [test, [metrics?.Score?.current].flat(2)[0]]), tests = all.length && all.every(([, n]) => n > 0) ? Object.fromEntries(all) : undefined;
  console.log(JSON.stringify({ engine: name, version: engine.version, suite, query: query || undefined, score, seconds: +((Date.now() - began) / 1000).toFixed(1), cpu_s: +cpu.toFixed(1), peak_mb: Math.round(peak), seen: least, load: [+busy.toFixed(1), +loadavg()[0].toFixed(1)], finished: Boolean(score || results), errors, metrics, tests, results: tests ? undefined : results }));
} finally { await engine.stop(); }
process.exit(0);
