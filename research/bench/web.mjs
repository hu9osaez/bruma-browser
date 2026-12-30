// web.mjs <webkit|chrome> [rules.json...]: six public news pages, no login, fresh profile. Real pages change, so this
// is a sanity check on the fixed pages, not a precise benchmark. `opened` are the ones of `sites` that WebKit loaded, or that have a tab in Chrome.
import { spawn, execFileSync } from 'node:child_process'; import { createInterface } from 'node:readline'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path'; import { spent } from '../../bench/app.mjs';
const [, , who, ...rules] = process.argv, B = process.env.BIN, sleep = ms => new Promise(r => setTimeout(r, ms));
const SITES = ['https://www.theguardian.com/international', 'https://www.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://www.theverge.com/', 'https://en.wikipedia.org/wiki/Web_browser'];
const read = pid => JSON.parse(execFileSync(`${B}/memtree`, [String(pid)])); let p, dir, opened = 0;
if (who === 'webkit') {
  p = spawn(`${B}/disclaim`, [process.env.SHELL_BIN], { stdio: ['pipe', 'pipe', 'ignore'] }); const q = [];
  createInterface({ input: p.stdout }).on('line', l => q.shift()?.(l)); const next = () => new Promise(r => q.push(r)); await next();
  const send = s => { const r = next(); p.stdin.write(s + '\n'); return r; };
  for (const [i, r] of rules.entries()) { const said = await send(`rules r${i} ${r}`); if (!said.startsWith('ok')) throw Error(`${r}: ${said}`); }
  for (const u of SITES) { send(`open ${u}`).then(said => { if (said.startsWith('ok')) opened++; }); await sleep(5000); }
} else {
  dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bruma-web-')); const port = 20000 + Math.floor(Math.random() * 20000);
  p = spawn(`${B}/disclaim`, ['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', `--remote-debugging-port=${port}`, `--user-data-dir=${dir}`, '--no-first-run', '--no-default-browser-check', '--use-mock-keychain', '--window-size=1280,800', '--window-position=40,60', SITES[0]], { stdio: 'ignore' });
  await sleep(5000); for (const u of SITES.slice(1)) { await fetch(`http://127.0.0.1:${port}/json/new?${u}`, { method: 'PUT' }); await sleep(5000); }
  opened = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).filter(t => t.type === 'page' && t.url.startsWith('http')).length;
}
await sleep(8000); const a = read(p.pid); await sleep(8000); const b = read(p.pid), cost = spent(a, b, 8);
console.log(JSON.stringify({ who, rules: rules.length, sites: SITES.length, opened, mb: b.mb, procs: b.count, cpu_pct: +cost.cpu_pct.toFixed(1), mw: +cost.mw.toFixed(0) }));
p.kill('SIGTERM'); await sleep(1200); p.kill('SIGKILL'); if (dir) fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); process.exit(0);
