// relief.mjs <old bruma> <out.jsonl> [rounds=3]: what a warning of little memory frees by second, and how many of five real front pages sleep for it. Both versions at once, each with its own app, and the old one takes `pressure` without a level.
import fs from 'node:fs'; import { EXE, LISTS, launch, sleep, temporary, usage } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
const NEWS = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://en.wikipedia.org/wiki/WebKit'];
const [old, out, rounds = 3] = process.argv.slice(2), texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const blocking = store => ({ store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }), ready = temporary('rules'); { const app = await launch({ blocking: blocking(ready) }); await app.blocking('on'); await app.kill(); }
async function run(version, exe, signal, round) {
  const app = await launch({ exe, blocking: blocking(ready), suspends_s: 5 }, 'about:blank');
  try {
    for (const url of NEWS) { await app.send(`do new-tab ${url}`); await Promise.race([app.loaded(url).catch(() => {}), sleep(5_000)]); }
    await app.send('do select-tab 0'); await sleep(15_000);
    const before = usage(app.pid).mb, steps = []; await app.send(signal);
    for (let second = 1; second <= 7; second++) { await sleep(900); steps.push({ freed: Math.round(before - usage(app.pid).mb), asleep: (await app.state()).tabs.map((t, i) => t.asleep ? i : 0).filter(Boolean) }); }
    fs.appendFileSync(out, JSON.stringify({ round, version, before: Math.round(before), steps }) + '\n');
  } finally { await app.kill(); }
}
for (let round = 0; round < +rounds; round++) await Promise.all([run('old', old, 'pressure', round), run('new', EXE, 'pressure warning', round)]);
process.exit();
