// measure.mjs <runs> <name=path>... : memory of the window's own process after 7 s and its CPU in the last 3 s of them, in percent of one core. Runs are interleaved. BIN is the folder with memtree, build/ without it.
import { spawn, execFileSync } from 'node:child_process'; import fs from 'node:fs';
const tree = pid => JSON.parse(execFileSync(`${process.env.BIN ?? new URL('../../build', import.meta.url).pathname}/memtree`, [String(pid)])).procs.find(p => p.pid === pid);
const sleep = ms => new Promise(r => setTimeout(r, ms)); const [runs, ...apps] = process.argv.slice(2); const got = {};
for (let i = 0; i < +runs; i++) for (const a of apps) {
  const [name, path] = a.split('='); const p = spawn(path, { stdio: 'ignore' }); let dead = false; p.on('exit', () => dead = true); await sleep(4000);
  got[name] ??= []; if (dead) { console.log(name, 'died'); process.exitCode = 1; continue; }
  const one = tree(p.pid); await sleep(3000); const two = tree(p.pid); got[name].push([two.mb, (two.cpu_s - one.cpu_s) / 3 * 100]); p.kill('SIGKILL'); await sleep(200);
}
const mid = l => { const s = [...l].sort((a, b) => a - b); return `${s[s.length >> 1].toFixed(1)} (${s[0].toFixed(1)}-${s.at(-1).toFixed(1)})`; };
for (const [name, l] of Object.entries(got)) console.log(name.padEnd(12), `${l.length}/${runs}`, ...l.length ? ['MB', mid(l.map(x => x[0])), 'CPU%', mid(l.map(x => x[1]))] : ['no data'], 'exe MB', (fs.statSync(apps.find(a => a.startsWith(name + '=')).split('=')[1]).size / 1e6).toFixed(1));
