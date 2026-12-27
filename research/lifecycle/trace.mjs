// trace.mjs <scene> <out.jsonl> [reps=1] [at once=1]: the counters of the kernel, by process and by second, of a hidden Bruma.
//   ten       ten local apps, opened one by one as bench/gate.mjs does, and then nobody touches them
//   news      six real front pages with blocking. LAST=<text> puts the one with that text in its address in front
//   packages  one tab, and the four extensions of PACKAGES=<folder>, each one used a moment before
// HIDE=<s> hides the app at that second: its pages know that nobody sees them.
// SUSPENDS=<s> and IDLE_MS=<ms> change how long a tab behind runs and stays. SECONDS=<n> is how long it looks (45). BRUMA=<binary> is another build.
// One line per second: { run, t, procs: [[pid, name, mb, cpu_s, wakeups, interrupts, energy_j]] }, and `t` counts from the last page.
import fs from 'node:fs'; import { fileURLToPath } from 'node:url'; import os from 'node:os';
import { LISTS, launch, sleep, temporary, until, usage } from '../../bench/app.mjs'; import { files, listen } from '../../bench/server.mjs'; import { url } from '../../bench/pages.mjs';

const [scene, out, reps = 1, atOnce = 1] = process.argv.slice(2), { SUSPENDS, IDLE_MS, SECONDS = 45, FRONT, TABS = 10, LAST = 'wikipedia', HIDE, PACKAGES } = process.env;
const { port } = await listen(files(fileURLToPath(new URL('../../build/speedometer', import.meta.url))));
const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }), ready = temporary('rules');
{ const app = await launch({ blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }

const NEWS = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://www.theverge.com/', 'https://en.wikipedia.org/wiki/WebKit'].sort((a, b) => a.includes(LAST) - b.includes(LAST));
const first = { ten: url(0, port), news: NEWS[0], packages: 'about:blank' }[scene];
/** A front page with a request that never ends is as whole as it gets. */
const calm = (app, url) => Promise.race([app.loaded(url).catch(() => {}), sleep(15_000)]);
const scenes = {
  async news(app) { await calm(app); for (const url of NEWS.slice(1)) { await app.send(`do new-tab ${url}`); await calm(app); await sleep(1000); } },
  async packages(app) {
    const extensions = async () => (await app.state()).extensions;
    for (const [i, name] of ['ubol', 'darkreader', 'sponsorblock', 'bitwarden'].entries()) {
      await app.send(`do install-extension ${PACKAGES}/${name}.zip`); await until('the question', async () => (await app.state()).dialog);
      await app.send('answer Instalar'); await until(name, async () => (await extensions()).length > i);
    }
    await sleep(3000); while ((await app.state()).tabs.length > 1) await app.send('do close-tab');
    await app.send('do new-tab https://example.com/'); await app.loaded(); await sleep(8000);
    for (const { id } of await extensions()) { await app.send(`do press-extension ${id}`); await sleep(1500); await app.send('close-popup'); }
  },
  async ten(app) { await app.loaded(url(0, port)); for (let n = 1; n < TABS; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(300); } },
};
async function one(run) {
  const app = await launch({ ...(FRONT && { front: true }), blocking: blocking(ready), extensions: temporary('extensions'), ...(SUSPENDS && { suspends_s: +SUSPENDS }), ...(IDLE_MS && { memory: { idle_ms: +IDLE_MS } }) }, first);
  try {
    await scenes[scene](app); const t0 = performance.now();
    for (let i = 0; i <= SECONDS; i++) {
      await sleep(Math.max(0, t0 + i * 1000 - performance.now()));
      if (i === +HIDE) await app.send('hide-app');
      const t = +((performance.now() - t0) / 1000).toFixed(2), { procs } = usage(app.pid);
      fs.appendFileSync(out, JSON.stringify({ scene, run, suspends: SUSPENDS ?? 'default', hide: HIDE ? +HIDE : null, load: +os.loadavg()[0].toFixed(1), t, procs: procs.map(p => [p.pid, p.name.replace('com.apple.', ''), p.mb, p.cpu_s, p.wakeups, p.interrupts, p.energy_j]), ...(scene === 'packages' && { extensions: (await app.state()).extensions.map(e => [e.name.split(' ')[0], e.memory_mb]) }) }) + '\n');
    }
  } finally { await app.kill(); }
}
const stamp = Date.now().toString(36);
for (let i = 0; i < reps; i += +atOnce) await Promise.all(Array.from({ length: Math.min(atOnce, reps - i) }, (_, k) => one(`${stamp}-${i + k}`)));
process.exit();
