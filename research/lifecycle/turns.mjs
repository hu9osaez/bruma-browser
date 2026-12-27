// turns.mjs <folder with the four packages> <out.jsonl> [rounds=5]: what MallocSpaceEfficient saves, with the same binary from the same folder. Each round runs these at once:
//   rest       four extensions, opened again as a person does each day: `off`, `off2` (the same again, which is the noise), `on`, and `cache`, which is MallocLargeCache=0
//   ten        ten local apps, frozen: `off`, `off2`, `on`, `cache` and `shell`, the smallest window with WebKit (build/webkit-tabs, see research/README.md)
// BRUMA=<binary>. One line for each run: the MB of everything, the ones of the process of Bruma, and the wakeups and the energy per second. SCENE=<name> runs only that one.
import { spawn } from 'node:child_process'; import { createInterface } from 'node:readline'; import fs from 'node:fs'; import { fileURLToPath } from 'node:url'; import path from 'node:path';
import { LISTS, launch, sleep, spent, temporary, until, usage } from '../../bench/app.mjs'; import { files, listen } from '../../bench/server.mjs'; import { url } from '../../bench/pages.mjs';
const [packages, out, rounds = 5] = process.argv.slice(2), build = fileURLToPath(new URL('../../build/', import.meta.url)), NAMES = ['ubol', 'darkreader', 'sponsorblock', 'bitwarden'];
const { port } = await listen(files(`${build}speedometer`)), texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const malloc = kind => { process.env.MallocSpaceEfficient = kind === 'on' ? '1' : '0'; delete process.env.MallocLargeCache; if (kind === 'cache') process.env.MallocLargeCache = '0'; };
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }), ready = temporary('rules'), model = temporary('model');
{ const app = await launch({ blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
const copy = (from, name) => { const to = path.join(temporary(name), 'copy'); fs.cpSync(from, to, { recursive: true, verbatimSymlinks: true }); return to; };
{ const app = await launch({ extensions: `${model}/e`, profile: `${model}/p`, keeps_data: true }, 'about:blank'); await app.loaded();
  for (const [i, name] of NAMES.entries()) { await app.send(`do install-extension ${packages}/${name}.zip`); await until('question', async () => (await app.state()).dialog); await app.send('answer Instalar'); await until(name, async () => (await app.state()).extensions.length > i); await sleep(2500); }
  await sleep(3000); await app.quit(); }

const total = (a, f) => a.procs.reduce((n, p) => n + f(p), 0), mid = v => v.toSorted((a, b) => a - b)[v.length >> 1];
/** Extensions come back each minute, so with them it looks for a whole one or more: a part of it says more of when it looked than of what they cost. */
const look = async (pid, seconds = 20) => { const all = []; for (let i = 0; i <= seconds / 2; i++) { all.push(usage(pid)); await sleep(2000); } const own = a => a.procs.find(p => p.pid === pid)?.mb ?? 0, cost = spent(all[0], all.at(-1), seconds);
  const kinds = {}; for (const a of all) for (const p of a.procs) kinds[p.name] = (kinds[p.name] ?? 0) + p.mb / all.length;
  return { mean: +(total({ procs: all }, a => a.mb) / all.length).toFixed(1), kinds: Object.fromEntries(Object.entries(kinds).map(([k, v]) => [k, +v.toFixed(1)])), mb: +mid(all.map(a => a.mb)).toFixed(1), least: +Math.min(...all.map(a => a.mb)).toFixed(1), own: +mid(all.map(own)).toFixed(1), wakeups: +cost.idle_wakeups_s.toFixed(3), interrupts: +cost.wakeups_s.toFixed(3), mw: +cost.mw.toFixed(2) }; };
const scenes = {
  async rest(kind) { const home = copy(model, 'home'); malloc(kind); const app = await launch({ extensions: `${home}/e`, profile: `${home}/p`, keeps_data: true }, 'about:blank'); try { await until('all', async () => (await app.state()).extensions.length === 4); await sleep(20_000); return await look(app.pid, 120); } finally { await app.kill(); } },
  async ten(kind) {
    if (kind === 'shell') return shell();
    malloc(kind); const app = await launch({ blocking: blocking(ready) }, url(0, port)); try { await app.loaded(url(0, port)); for (let n = 1; n < 10; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); } await sleep(26_000); return await look(app.pid); } finally { await app.kill(); }
  },
};
async function shell() {
  malloc('off');
  const p = spawn(`${build}disclaim`, [`${build}webkit-tabs`, '-DebugWebProcessSuspensionDelay', '20'], { stdio: ['pipe', 'pipe', 'inherit'], env: { ...process.env, AT: '-9000,-9000' } }), waiting = []; createInterface({ input: p.stdout }).on('line', l => waiting.shift()?.(l));
  const line = () => new Promise(ok => waiting.push(ok)); await line();
  try { for (let n = 0; n < 10; n++) { const ok = line(); p.stdin.write(`open ${url(n, port)}\n`); await ok; await sleep(200); } await sleep(26_000); return await look(p.pid); } finally { p.kill('SIGKILL'); }
}
const kinds = [['rest', 'off'], ['rest', 'off2'], ['rest', 'on'], ['rest', 'cache'], ['ten', 'off'], ['ten', 'off2'], ['ten', 'on'], ['ten', 'cache'], ['ten', 'shell']].filter(([scene]) => !process.env.SCENE || scene === process.env.SCENE);
for (let i = 0; i < rounds; i++) {
  // The first of each round is another one every time.
  const order = kinds.map((_, k) => kinds[(k + i) % kinds.length]);
  await Promise.all(order.map(async ([scene, kind], k) => { await sleep(k * 400); const seen = await scenes[scene](kind); fs.appendFileSync(out, JSON.stringify({ scene, kind, round: i, ...seen }) + '\n'); }));
}
process.exit();
