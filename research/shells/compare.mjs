// compare.mjs <reps> name=path...: same window, three languages. Time from process start to the page's first request,
// seen by a local server, plus memory 3 s later. First round is discarded.
import http from 'node:http'; import { spawn, execFileSync } from 'node:child_process'; import fs from 'node:fs';
const [, , reps, ...apps] = process.argv, B = process.env.BIN, sleep = ms => new Promise(r => setTimeout(r, ms));
let hit = () => {}; const srv = http.createServer((q, s) => { hit(q.url); s.setHeader('content-type', 'text/html');
  s.end(q.url === '/' ? '<!doctype html><title>t</title><h1>Hello</h1>' : ''); });
await new Promise(r => srv.listen(0, '127.0.0.1', r)); const url = `http://127.0.0.1:${srv.address().port}/`;
const out = {}; const med = a => a.toSorted((x, y) => x - y)[a.length >> 1];
for (let i = 0; i <= +reps; i++) for (const a of apps) {
  const [n, exe] = a.split('='), at = {}, t0 = performance.now(); hit = u => at[u] ??= performance.now() - t0;
  const p = spawn(`${B}/disclaim`, [exe, url], { stdio: 'ignore' }); await sleep(3000);
  const m = JSON.parse(execFileSync(`${B}/memtree`, [String(p.pid)])); p.kill('SIGKILL'); await sleep(250);
  if (i) { const o = out[n] ??= { request_ms: [], shell_mb: [], total_mb: [] }; o.request_ms.push(at['/']); o.shell_mb.push(m.procs.find(x => x.pid === p.pid).mb); o.total_mb.push(m.mb); }
}
for (const a of apps) { const [n, exe] = a.split('='); console.log(JSON.stringify({ lang: n, binary_kb: Math.round(fs.statSync(exe).size / 1024), reps: +reps, ...Object.fromEntries(Object.entries(out[n]).map(([k, v]) => [k, v.includes(undefined) ? 'missing' : { median: +med(v).toFixed(1), min: +Math.min(...v).toFixed(1), max: +Math.max(...v).toFixed(1) }])) })); }
process.exit(0);
