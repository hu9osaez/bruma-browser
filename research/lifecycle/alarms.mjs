// alarms.mjs <out.jsonl> [rounds=2]: what an extension with four alarms each minute costs, ten seconds apart as the ones of Bitwarden (`spread`) and all of them when the minute starts (`together`, what ed41e91 does).
// It is made here, small, and does nothing else, so the MB are the least that a real one takes. Both run at once, for two minutes after the first alarm. BRUMA=<binary>.
// `wakeups_s` are all the wakeups, as in bench/gate.mjs. In the results of 2026-12-27 it has only the idle ones, which are now `idle_wakeups_s`.
import fs from 'node:fs'; import path from 'node:path'; import { launch, sleep, temporary, until, usage } from '../../bench/app.mjs';
const [out, rounds = 2] = process.argv.slice(2);
const make = gap => { const d = temporary('alarm'); fs.writeFileSync(path.join(d, 'worker.js'), `chrome.alarms.onAlarm.addListener(() => chrome.storage.local.set({ at: Date.now() })); chrome.runtime.onInstalled.addListener(() => { const start = Math.ceil(Date.now() / 60000) * 60000; for (let n = 0; n < 4; n++) chrome.alarms.create('tick' + n, { when: start + n * ${gap}, periodInMinutes: 1 }); });`);
  fs.writeFileSync(path.join(d, 'popup.html'), '<body>');
  fs.writeFileSync(path.join(d, 'manifest.json'), JSON.stringify({ manifest_version: 3, name: 'Alarms', version: '1.0', permissions: ['alarms', 'storage'], background: { service_worker: 'worker.js' }, action: { default_popup: 'popup.html' } })); return d; };
const scene = async (kind, round) => {
  const app = await launch({ extensions: temporary('extensions') }, 'about:blank');
  try {
    // WebKit takes what loads in its first seconds for something that was there before, and does not tell it that it was installed.
    await sleep(6000);
    await app.send(`do install-extension ${make(kind === 'spread' ? 10_000 : 0)}`); await until('question', async () => (await app.state()).dialog); await app.send('answer Instalar'); await until('installed', async () => (await app.state()).extensions.length);
    await sleep(70_000); const from = usage(app.pid), all = [], seen = new Map(from.procs.map(p => [p.pid, p])); let mj = 0, idle = 0, wakeups = 0;
    for (let s = 0; s < 120; s++) { await sleep(1000); const now = usage(app.pid); all.push([+now.mb.toFixed(1), now.procs.filter(p => p.name.includes('WebContent')).length]);
      for (const p of now.procs) { const old = seen.get(p.pid); mj += 1000 * (p.energy_j - (old?.energy_j ?? 0)); idle += p.wakeups - (old?.wakeups ?? 0); wakeups += p.interrupts - (old?.interrupts ?? 0); seen.set(p.pid, p); } }
    // Each minute has an alarm. Without them the extension only looks cheap.
    await app.send(`do press-extension ${(await app.state()).extensions[0].id}`); const at = await until('the last alarm', async () => (await app.send('popup return String((await chrome.storage.local.get("at")).at)').catch(() => ({}))).js);
    if (!(Date.now() - at < 70_000)) throw Error(`${kind}: the last alarm was ${at}`);
    fs.appendFileSync(out, JSON.stringify({ kind, round, mean_mb: +(all.reduce((n, a) => n + a[0], 0) / all.length).toFixed(1), least: Math.min(...all.map(a => a[0])), most: Math.max(...all.map(a => a[0])), mw: +(mj / 120).toFixed(2), idle_wakeups_s: +(idle / 120).toFixed(2), wakeups_s: +(wakeups / 120).toFixed(2), all }) + '\n');
  } finally { await app.kill(); }
};
await Promise.all(Array.from({ length: rounds }, (_, r) => ['spread', 'together'].map(kind => scene(kind, r))).flat()); process.exit();
