// speed.mjs <engine> <speedometer|jetstream> [limit_s=900] [extra query]
// Runs one suite in a new window. Besides the score: processor time of every process, and the most memory at once.
import { engines, usage, seen, sleep } from './drive.mjs';
import { loadavg } from 'node:os';
import http from 'node:http';
const [, , name, suite, limit = '900', query = ''] = process.argv;
const address = { speedometer: 'http://localhost:8765/index.html?startAutomatically=true', jetstream: 'http://localhost:8766/index.html?startAutomatically=true' }[suite] + (query || (suite === 'speedometer' ? '&iterationCount=10' : ''));
await fetch('http://localhost:8765/forget');
// fetch gives up after five minutes without an answer.
const hear = address => new Promise((done, no) => http.get(address, answer => {
  let text = ''; answer.on('data', part => { text += part; }).on('end', () => done(answer.statusCode === 200 ? JSON.parse(text) : null));
}).on('error', no));
const engine = await engines[name](); let done = false, peak = 0, least = 1, covered = 0;
try {
  await sleep(3000);
  const before = usage(engine.pid).cpu_s, began = Date.now(), busy = loadavg()[0];
  const report = hear(`http://localhost:8765/wait?kind=${suite}&ms=${limit * 1000}`).finally(() => { done = true; });
  await engine.open(address);
  let last = before;
  while (!done) { await sleep(1000); const now = usage(engine.pid); peak = Math.max(peak, now.mb); last = now.cpu_s; 
    // A covered window stops drawing and the suite never ends, so the run does not count.
    if (!engine.hidden) { const { seen: now } = seen(engine.pid); least = Math.min(least, now); covered = now < 0.5 ? covered + 1 : 0; if (covered > 8) throw Error('the window was covered'); } }
  const { score, metrics, results, errors } = await report ?? {};
  console.log(JSON.stringify({ engine: name, version: engine.version, suite, query: query || undefined, score, seconds: +((Date.now() - began) / 1000).toFixed(1), cpu_s: +(last - before).toFixed(1), peak_mb: Math.round(peak), seen: least, load: [+busy.toFixed(1), +loadavg()[0].toFixed(1)], finished: Boolean(score || results), errors, metrics, results }));
} finally { await engine.stop(); }
process.exit(0);
