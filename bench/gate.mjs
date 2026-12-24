// gate.mjs [reps=5]: fails when Bruma goes over the performance budget. Run setup.sh and bundle.sh first.
// Tabs are opened one by one in the foreground. Do not cover the window: a hidden page works less.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import os from 'node:os'; import { fileURLToPath } from 'node:url';
import { LISTS, launch, start, temporary, usage, sleep, until } from './app.mjs'; import { files, listen } from './server.mjs'; import { url } from './pages.mjs';

const LIMITS = { start_ms: 400, one_tab_mb: 150, blocking_mb: 10, ten_tabs_mb: 400, idle_cpu_pct: 1 };
const reps = +(process.argv[2] ?? 5), root = fileURLToPath(new URL('../build/speedometer', import.meta.url));
let served = [];
const { port, close } = await listen(files(root, r => served.push({ ...r, at: performance.now() })));
let release, held = new Promise(r => release = r);
const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen(async (q, s) => { await held; s.end(texts[+q.url.slice(1)]); });
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) });
const ready = temporary('rules');

async function startup() {
  served = []; const t0 = performance.now(), p = start(['--automation', JSON.stringify({ blocking: blocking(ready) }), url(0, port)], { stdio: ['pipe', 'ignore', 'inherit'] });
  try { return (await until('first request', () => served[0])).at - t0; } finally { p.kill('SIGKILL'); await sleep(300); }
}

/** Pages still painting hold GPU buffers, so read only after three quiet seconds. A page that never rests is read anyway and fails on CPU. */
async function settle(pid) {
  for (let quiet = 0, i = 0, last = usage(pid).cpu_s; quiet < 3 && i < 20; i++) { await sleep(1000); const now = usage(pid).cpu_s; quiet = now - last < 0.02 ? quiet + 1 : 0; last = now; }
  return usage(pid);
}

/** What blocking adds to an open page, in several apps at once. Only the processes that can hold rules: the GPU and audio helpers shrink on their own meanwhile. */
async function blockingCosts() {
  const mb = async app => (await settle(app.pid)).procs.filter(p => /^bruma$|WebContent|Networking/.test(p.name)).reduce((sum, p) => sum + p.mb, 0);
  const runs = await Promise.all(Array.from({ length: reps }, async () => {
    const store = temporary('rules'), app = await launch({ blocking: blocking(store) }, `http://localhost:${port}/probe/index.html`);
    await app.loaded(); return { app, store, bare: await mb(app) };
  }));
  release();
  return Promise.all(runs.map(async ({ app, store, bare }) => {
    await app.blocking('on'); const cost = await mb(app) - bare;
    await app.kill(); fs.rmSync(store, { recursive: true }); return cost;
  }));
}

async function memory() {
  served = []; const app = await launch({ blocking: blocking(ready) }, url(0, port));
  try {
    await app.loaded(url(0, port)); const one = await settle(app.pid);
    for (let n = 1; n < 10; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(300); }
    const before = await settle(app.pid); await sleep(5000); const ten = usage(app.pid);
    const contents = ten.procs.filter(p => p.name.includes('WebContent')).length, failed = served.filter(r => r.status !== 200);
    if (contents < 10 || new Set(served.map(r => r.host)).size !== 10) throw Error(`only ${contents} of 10 pages are live`);
    if (failed.length) throw Error(`pages asked for missing files: ${JSON.stringify(failed.slice(0, 3))}`);
    return { one_tab_mb: one.mb, ten_tabs_mb: ten.mb, idle_cpu_pct: 20 * (ten.cpu_s - before.cpu_s) };
  } finally { await app.kill(); }
}

const runs = Object.fromEntries(Object.keys(LIMITS).map(k => [k, []]));
runs.blocking_mb = await blockingCosts();
{ const app = await launch({ blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
await startup();
for (let i = 0; i < reps * 2; i++) runs.start_ms.push(await startup());
for (let i = 0; i < reps; i++) for (const [k, v] of Object.entries(await memory())) runs[k].push(v);
close(); lists.close(); fs.rmSync(ready, { recursive: true });

const round = x => +x.toFixed(2), results = {};
for (const [k, v] of Object.entries(runs)) {
  v.sort((a, b) => a - b); const median = (v[(v.length - 1) >> 1] + v[v.length >> 1]) / 2;
  results[k] = { limit: LIMITS[k], median: round(median), min: round(v[0]), max: round(v.at(-1)), reps: v.length, pass: median <= LIMITS[k] };
}
console.table(results);
console.log(JSON.stringify({ date: new Date().toISOString(), macos: execFileSync('sw_vers', ['-productVersion']).toString().trim(), cpu: os.cpus()[0].model, load: round(os.loadavg()[0]), results }));
process.exit(Object.values(results).every(r => r.pass) ? 0 : 1);
