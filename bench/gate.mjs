// gate.mjs [reps=5]: fails when Bruma goes over the performance budget. Run setup.sh and bundle.sh first.
// Tabs are opened one by one in the foreground. Do not cover the window: a hidden page works less.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import os from 'node:os'; import { fileURLToPath } from 'node:url';
import { LISTS, launch, start, temporary, usage, sleep, until } from './app.mjs'; import { files, listen } from './server.mjs'; import { url } from './pages.mjs';

const LIMITS = { start_ms: 400, one_tab_mb: 150, blocking_mb: 10, ten_tabs_mb: 400, idle_cpu_pct: 1, fifteen_tabs_mb: 200, thirty_tabs_mb: 200, wake_ms: 300 };
const reps = +(process.argv[2] ?? 5), root = fileURLToPath(new URL('../build/speedometer', import.meta.url));
let served = [];
const { port, close } = await listen(files(root, r => served.push({ ...r, at: performance.now() })));
const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) });
const ready = temporary('rules'), used = temporary('extensions');

async function startup() {
  served = []; const t0 = performance.now(), p = start({ front: true, blocking: blocking(ready), extensions: used }, [url(0, port)], ['pipe', 'ignore', 'inherit']);
  try { return (await until('first request', () => served[0])).at - t0; } finally { p.kill('SIGKILL'); await sleep(300); }
}

/** The GPU helper keeps up to 40 MB of drawings for as long as 13 s after a page loads, so read after 14 s, once the last three were quiet. A page that never rests is read anyway and fails on CPU.
 * With one tab, 4 of 12 times it kept 14 MB for 22 to 36 s. With `drawings`, wait up to 45 s for it to go below that many MB. */
async function settle(pid, drawings = Infinity) {
  let last = usage(pid); const holds = () => last.procs.some(p => p.name.includes('GPU') && p.mb > drawings);
  for (let quiet = 0, i = 0; i < 14 || (quiet < 3 && i < 20) || (i < 45 && holds()); i++) { await sleep(1000); const now = usage(pid); quiet = now.cpu_s - last.cpu_s < 0.02 ? quiet + 1 : 0; last = now; }
  return last;
}

/** What blocking adds to an open page: apps with and without lists, side by side because a page keeps shrinking after it loads. The GPU helper is left out: it holds drawings, not rules, and swings by 40 MB. */
async function blockingCosts() {
  const page = `http://localhost:${port}/probe/index.html`;
  const apps = await Promise.all(Array.from({ length: reps * 2 }, (_, i) => launch({ front: true, extensions: temporary('extensions'), ...(i % 2 && { blocking: blocking(ready) }) }, page)));
  await Promise.all(apps.map(app => app.loaded(page))); await sleep(10_000);
  const mb = apps.map(app => usage(app.pid).procs.filter(p => /^bruma$|WebContent|Networking/.test(p.name)).reduce((sum, p) => sum + p.mb, 0));
  await Promise.all(apps.map(app => app.kill()));
  return Array.from({ length: reps }, (_, i) => mb[2 * i + 1] - mb[2 * i]);
}

async function memory() {
  served = []; const app = await launch({ front: true, blocking: blocking(ready), extensions: temporary('extensions') }, url(0, port));
  try {
    await app.loaded(url(0, port)); const one = await settle(app.pid, 20);
    for (let n = 1; n < 10; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(300); }
    const before = await settle(app.pid); await sleep(5000); const ten = usage(app.pid);
    const contents = ten.procs.filter(p => p.name.includes('WebContent')).length, failed = served.filter(r => r.status !== 200 && r.path !== '/favicon.ico');
    if (contents < 10 || new Set(served.map(r => r.host)).size !== 10) throw Error(`only ${contents} of 10 pages are live`);
    if (failed.length) throw Error(`pages asked for missing files: ${JSON.stringify(failed.slice(0, 3))}`);
    return { one_tab_mb: one.mb, ten_tabs_mb: ten.mb, idle_cpu_pct: 20 * (ten.cpu_s - before.cpu_s) };
  } finally { await app.kill(); }
}

/** Fifteen tabs and then thirty, with only the one in front awake, and how long five of the others take to come back whole. */
async function sleeping() {
  const app = await launch({ front: true, blocking: blocking(ready), extensions: temporary('extensions'), memory: { idle_ms: 3000 } }, url(0, port));
  const open = async (from, to) => {
    for (let n = from; n < to; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(200); }
    await until(`${to - 1} tabs asleep`, async () => (await app.state()).tabs.filter(t => t.asleep).length === to - 1, 30_000);
    const { mb, procs } = await settle(app.pid), contents = procs.filter(p => p.name.includes('WebContent')).length;
    // WebKit may keep one process ready for the next page.
    if (contents > 2) throw Error(`${contents} pages have a process with one tab awake`);
    return mb;
  };
  try {
    await app.loaded(url(0, port)); const fifteen = await open(1, 15), thirty = await open(15, 30), wakes = [];
    for (let n = 0; n < 5; n++) { const t0 = performance.now(); await app.send(`do select-tab ${n}`); await app.loaded(url(n, port)); wakes.push(performance.now() - t0); await sleep(500); }
    return { fifteen_tabs_mb: [fifteen], thirty_tabs_mb: [thirty], wake_ms: wakes };
  } finally { await app.kill(); }
}

const runs = Object.fromEntries(Object.keys(LIMITS).map(k => [k, []]));
{ const app = await launch({ front: true, blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
runs.blocking_mb = await blockingCosts();
await startup();
for (let i = 0; i < reps * 2; i++) runs.start_ms.push(await startup());
for (let i = 0; i < reps; i++) for (const [k, v] of Object.entries(await memory())) runs[k].push(v);
for (let i = 0; i < Math.min(reps, 3); i++) for (const [k, v] of Object.entries(await sleeping())) runs[k].push(...v);
close(); lists.close(); fs.rmSync(ready, { recursive: true });

const round = x => +x.toFixed(2), results = {};
for (const [k, v] of Object.entries(runs)) {
  v.sort((a, b) => a - b); const median = (v[(v.length - 1) >> 1] + v[v.length >> 1]) / 2;
  results[k] = { limit: LIMITS[k], median: round(median), min: round(v[0]), max: round(v.at(-1)), reps: v.length, pass: median <= LIMITS[k] };
}
console.table(results);
console.log(JSON.stringify({ date: new Date().toISOString(), macos: execFileSync('sw_vers', ['-productVersion']).toString().trim(), cpu: os.cpus()[0].model, load: round(os.loadavg()[0]), results }));
process.exit(Object.values(results).every(r => r.pass) ? 0 : 1);
