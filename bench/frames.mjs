// frames.mjs <binary>... : ms until a page is drawn, by turns between the binaries: when Bruma starts, when a frozen tab is back and when a discarded one is.
//   REPS=<n> starts of each (10), WAKES=<n> times back of each kind (100). Everything runs hidden. Prints median, p95 and range.
// A page says when it was drawn: `first-contentful-paint` for one that loads, and the second frame after it is selected for one that was frozen.
import fs from 'node:fs'; import { fileURLToPath } from 'node:url';
import { EXE, LISTS, launch, sleep, temporary, until } from './app.mjs'; import { files, listen } from './server.mjs'; import { url } from './pages.mjs';

const TABS = 10;
/** When the page in front was first drawn, or 0. */
export const PAINT = `(p => p ? performance.timeOrigin + p.startTime : 0)(performance.getEntriesByName('first-contentful-paint')[0]) + ''`;
const root = fileURLToPath(new URL('../build/speedometer', import.meta.url));

/** Gives one function for each number. Every page is local, and each call uses one app of its own. */
export async function frames() {
  const { port, close } = await listen(files(root)), texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
  const store = temporary('rules'), blocking = { store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }, extensions = temporary('extensions');
  { const app = await launch({ blocking, extensions }); await app.blocking('on'); await app.kill(); }
  // Both sides read the clock of the system: the ones that only go forward drift apart by some ms.
  const now = Date.now, painted = async app => +(await until('drawn', async () => +(await app.js(PAINT)) && app.js(PAINT)));
  const open = async (exe, more) => {
    const app = await launch({ exe, blocking, extensions, ...more }, url(0, port)); await app.loaded(url(0, port));
    for (let n = 1; n < TABS; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); }
    return app;
  };
  return {
    close: () => { close(); lists.close(); },
    async start(exe) { const t0 = now(), app = await launch({ exe, blocking, extensions }, url(0, port)); try { await app.loaded(url(0, port)); return (await painted(app)) - t0; } finally { await app.kill(); } },
    /** A frozen page does not tick, and one that is only hidden does every second. Up to 9 s go by before they freeze. */
    async frozen(exe, count) {
      const app = await open(exe, { suspends_s: 1 }), times = []; let awake = 0;
      try {
        for (let n = 0; n < TABS; n++) { await app.send(`do select-tab ${n}`); await app.js('tick = Date.now(); gap = 0; setInterval(() => { gap = Math.max(gap, Date.now() - tick); tick = Date.now(); }, 100); 0'); }
        await sleep(9000);
        for (let i = 0; i < count; i++) {
          const t0 = now(); await app.send(`do select-tab ${i % TABS}`);
          await app.js(`drawn = 0; requestAnimationFrame(() => requestAnimationFrame(() => drawn = Date.now())); 0`);
          const ms = +(await until('drawn', async () => +(await app.js(`drawn + ''`)) && app.js(`drawn + ''`))) - t0; await sleep(150);
          if (+(await app.js(`{ const was = gap; gap = 0; was + '' }`)) < 2000) awake++; else times.push(ms); await sleep(750);
        }
      } finally { await app.kill(); }
      if (awake > count / 20) throw Error(`${awake} of ${count} were not frozen`);
      return times;
    },
    async discarded(exe, count) {
      const app = await open(exe), times = [];
      try {
        for (let i = 0; i < count; i++) {
          const n = i % TABS; await app.wake((n + 1) % TABS); await app.loaded(url((n + 1) % TABS, port));
          await app.send(`do sleep-tab ${n}`); await until('asleep', async () => (await app.state()).tabs[n].asleep); await sleep(100);
          const t0 = now(); await app.wake(n); await app.loaded(url(n, port)); times.push((await painted(app)) - t0);
        }
      } finally { await app.kill(); }
      return times;
    },
  };
}
export const sum = all => { const v = [...all].sort((a, b) => a - b), at = q => +v[Math.min(v.length - 1, Math.max(0, Math.ceil(q * v.length) - 1))].toFixed(2); return { median: +((v[(v.length - 1) >> 1] + v[v.length >> 1]) / 2).toFixed(2), p95: at(.95), min: at(0), max: at(1), n: v.length }; };

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { REPS = 10, WAKES = 100 } = process.env, exes = process.argv.slice(2), of = exes.length ? exes : [EXE], f = await frames(), all = of.map(() => ({ start: [], frozen: [], discarded: [] }));
  for (let i = 0; i < REPS; i++) for (const [k, exe] of of.entries()) all[k].start.push(await f.start(exe));
  for (let i = 0; i < WAKES; i += 50) for (const [k, exe] of of.entries()) { const n = Math.min(50, WAKES - i); all[k].frozen.push(...await f.frozen(exe, n)); all[k].discarded.push(...await f.discarded(exe, n)); }
  for (const [k, exe] of of.entries()) for (const [what, v] of Object.entries(all[k])) console.log(JSON.stringify({ app: exe.split('/').at(-4), what, ...sum(v), all: v.map(ms => +ms.toFixed(1)) }));
  process.exit();
}
