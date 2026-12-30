// gate.mjs [reps=5]: fails when Bruma goes over the performance budget. Run setup.sh and bundle.sh first.
// Tabs are opened one by one in the foreground. Do not cover the window: a hidden page works less. With HIDDEN=1 nothing shows, and WebKit takes the pages for seen.
// `wakeups_s` are all the wakeups. The ones out of idle depend on what else the computer does. Of what ends in `p95` it judges the p95, and of the rest the median.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import os from 'node:os'; import { fileURLToPath } from 'node:url';
import { LISTS, launch, spent, start, temporary, usage, sleep, until } from './app.mjs'; import { files, listen } from './server.mjs'; import { url } from './pages.mjs'; import { frames, sum } from './frames.mjs';

// What it measured on 2026-12-27, in front and hidden, and the noise of its runs on top.
const LIMITS = { start_ms: 400, one_tab_mb: 130, blocking_mb: 7, ten_tabs_mb: 400, idle_cpu_pct: 0.5, wakeups_s: 15, idle_mw: 8, fifteen_tabs_mb: 110, thirty_tabs_mb: 130, wake_ms: 150, first_paint_ms: 400, frozen_p95_ms: 80, discarded_p95_ms: 160 };
const front = !process.env.HIDDEN, IDLE_S = 20, WAKES = 100, reps = +(process.argv[2] ?? 5), root = fileURLToPath(new URL('../build/speedometer', import.meta.url));
let served = [];
const { port, close } = await listen(files(root, r => served.push({ ...r, at: performance.now() })));
const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) });
const ready = temporary('rules'), used = temporary('extensions');

async function startup() {
  served = []; const t0 = performance.now(), p = start({ front, blocking: blocking(ready), extensions: used }, [url(0, port)], ['pipe', 'ignore', 'inherit']);
  try { return (await until('first request', () => served[0])).at - t0; } finally {
    // Hidden, `p` only waits for Bruma, which leaves when nobody writes to it.
    front ? p.kill('SIGKILL') : p.stdin.end(); await until('the last one closed', () => p.exitCode !== null || p.signalCode); await sleep(300);
  }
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
  const apps = await Promise.all(Array.from({ length: reps * 2 }, (_, i) => launch({ front, extensions: temporary('extensions'), ...(i % 2 && { blocking: blocking(ready) }) }, page)));
  await Promise.all(apps.map(app => app.loaded(page))); await Promise.all(apps.filter((_, i) => i % 2).map(app => app.blocking('on'))); await sleep(10_000);
  const mb = apps.map(app => usage(app.pid).procs.filter(p => /^bruma$|WebContent|Networking/.test(p.name)).reduce((sum, p) => sum + p.mb, 0));
  await Promise.all(apps.map(app => app.kill()));
  return Array.from({ length: reps }, (_, i) => mb[2 * i + 1] - mb[2 * i]);
}

async function memory() {
  served = []; const app = await launch({ front, blocking: blocking(ready), extensions: temporary('extensions') }, url(0, port));
  try {
    await app.loaded(url(0, port)); const one = await settle(app.pid, 20);
    for (let n = 1; n < 10; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(300); }
    // WebKit suspends a page 20 s after it is hidden, and frees all it can right before: half a second of processor for the nine, once.
    const opened = performance.now(); await settle(app.pid); await sleep(35_000 - (performance.now() - opened));
    // The caret of a field takes 180 wakeups per second when the window has the keyboard, which depends on who uses the computer. A page can take it back while it loads.
    await app.js('document.activeElement?.blur(); 0'); await sleep(1500);
    const before = usage(app.pid); await sleep(IDLE_S * 1000); const ten = usage(app.pid), idle = spent(before, ten, IDLE_S);
    // The pointer over the window or a caret can do it too, so it says who.
    if (idle.wakeups_s > LIMITS.wakeups_s) for (const p of ten.procs) { const n = (p.interrupts - (before.procs.find(old => old.pid === p.pid)?.interrupts ?? 0)) / IDLE_S; if (n > 5) console.error(`${p.name} woke ${n.toFixed(0)} times per second`); }
    const contents = ten.procs.filter(p => p.name.includes('WebContent')).length, failed = served.filter(r => r.status !== 200 && r.path !== '/favicon.ico');
    if (contents < 10 || new Set(served.map(r => r.host)).size !== 10) throw Error(`only ${contents} of 10 pages are live`);
    if (failed.length) throw Error(`pages asked for missing files: ${JSON.stringify(failed.slice(0, 3))}`);
    return { one_tab_mb: one.mb, ten_tabs_mb: ten.mb, idle_cpu_pct: idle.cpu_pct, wakeups_s: idle.wakeups_s, idle_mw: idle.mw };
  } finally { await app.kill(); }
}

/** Fifteen tabs and then thirty, with only the one in front awake, and how long five of the others take to come back whole. */
async function sleeping() {
  const app = await launch({ front, blocking: blocking(ready), extensions: temporary('extensions'), memory: { idle_ms: 3000 } }, url(0, port));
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
    for (let n = 0; n < 5; n++) { const t0 = performance.now(); await app.wake(n); await app.loaded(url(n, port)); wakes.push(performance.now() - t0); await sleep(500); }
    return { fifteen_tabs_mb: [fifteen], thirty_tabs_mb: [thirty], wake_ms: wakes };
  } finally { await app.kill(); }
}

const runs = Object.fromEntries(Object.keys(LIMITS).map(k => [k, []]));
{ const app = await launch({ front, blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
runs.blocking_mb = await blockingCosts();
await startup();
for (let i = 0; i < reps * 2; i++) runs.start_ms.push(await startup());
for (let i = 0; i < reps; i++) for (const [k, v] of Object.entries(await memory())) runs[k].push(v);
for (let i = 0; i < Math.min(reps, 3); i++) for (const [k, v] of Object.entries(await sleeping())) runs[k].push(...v);
{
  const drawn = await frames(); for (let i = 0; i < reps * 2; i++) runs.first_paint_ms.push(await drawn.start());
  runs.frozen_p95_ms = await drawn.frozen(undefined, WAKES); runs.discarded_p95_ms = await drawn.discarded(undefined, WAKES); drawn.close();
}
close(); lists.close(); fs.rmSync(ready, { recursive: true });

const round = x => +x.toFixed(2), results = {};
for (const [k, v] of Object.entries(runs)) {
  const { median, p95, min, max, n } = sum(v), judged = k.includes('p95') ? p95 : median;
  results[k] = { limit: LIMITS[k], judged, min, max, reps: n, pass: judged <= LIMITS[k] };
}
console.table(results);
console.log(JSON.stringify({ date: new Date().toISOString(), macos: execFileSync('sw_vers', ['-productVersion']).toString().trim(), cpu: os.cpus()[0].model, load: round(os.loadavg()[0]), results }));
process.exit(Object.values(results).every(r => r.pass) ? 0 : 1);
