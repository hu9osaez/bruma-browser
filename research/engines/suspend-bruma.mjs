// suspend-bruma.mjs [reps=3]: what suspending hidden pages after 20 s does inside Bruma, with six background tabs that keep
// the processor busy 10% of the time each. Its own bundle name keeps the preference away from the Bruma of the person.
import { engines, usage, sleep } from './drive.mjs'; import { spent } from '../../bench/app.mjs';
const [, , reps = '3'] = process.argv;
for (let rep = 0; rep < reps; rep++) for (const name of ['bruma', 'bruma-suspends']) {
  const app = await engines[name]();
  try {
    for (let n = 0; n < 6; n++) { await app.open(`http://s${n}0.localhost:8765/__timer.html`); await sleep(1200); }
    await app.open('http://s99.localhost:8765/__probe.html?quiet'); await sleep(45_000);
    const first = usage(app.pid); await sleep(10_000); const last = usage(app.pid);
    console.log(JSON.stringify({ engine: name, rep, tabs: 7, mb: last.mb, cpu: +spent(first, last, 10).cpu_pct.toFixed(2) }));
  } finally { await app.stop(); }
}
process.exit(0);
