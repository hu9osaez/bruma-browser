// tabs.mjs <browser> [counts=1,10,30] [settle_s=10] [window_s=10]
// Opens tabs one by one in the foreground, then reads kernel footprint, CPU and energy for the whole app.
// Paths come from the environment: BIN (disclaim, memtree), SHELL_BIN (webkit-tabs), SERVO, CEF.
import { spawn, execFileSync } from 'node:child_process';
import { createInterface } from 'node:readline';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
import { spent } from '../../bench/app.mjs'; import { url } from '../../bench/pages.mjs';
const [, , name, counts = '1,10,30', settle = '10', win = '10'] = process.argv;
const B = process.env.BIN, sleep = ms => new Promise(r => setTimeout(r, ms));
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bruma-bench-'));
const port = 20000 + Math.floor(Math.random() * 20000);
const start = (exe, args, o = {}) => spawn(`${B}/disclaim`, [exe, ...args], { stdio: ['pipe', 'pipe', 'ignore'], ...o });
const until = async (f, n = 100) => { for (let i = 0; i < n; i++) { try { const r = await f(); if (r) return r; } catch {} await sleep(200); } throw Error('timeout'); };

async function webkit() {
  const p = start(process.env.SHELL_BIN, []); const q = [];
  createInterface({ input: p.stdout }).on('line', l => q.shift()?.(l));
  const next = () => new Promise(r => q.push(r)); await next();
  const send = async s => { const r = next(); p.stdin.write(s + '\n'); const said = await r; if (said.startsWith('error')) throw Error(`${s}: ${said}`); return said; };
  return { p, send, open: u => send(`open ${u}`) };
}
async function chromium(exe, extra = []) {
  const p = start(exe, [`--remote-debugging-port=${port}`, `--user-data-dir=${dir}`, `--cache-path=${dir}/c`, '--no-first-run', '--no-default-browser-check',
    '--use-mock-keychain', '--window-size=1280,800', '--window-position=40,60', ...extra, 'about:blank']);
  p.stdout.resume();
  const v = await until(async () => (await fetch(`http://127.0.0.1:${port}/json/version`)).json());
  const ws = new WebSocket(v.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
  let id = 0; const w = new Map();
  ws.onmessage = m => { const d = JSON.parse(m.data); if (d.id) { w.get(d.id)?.(d); w.delete(d.id); } };
  const cmd = (method, params = {}, sessionId) => new Promise(r => { w.set(++id, r); ws.send(JSON.stringify({ id, method, params, sessionId })); });
  let first = (await cmd('Target.getTargets')).result.targetInfos.find(t => t.type === 'page')?.targetId;
  return { p, version: v.Browser, open: async u => {
    const t = (await cmd('Target.createTarget', { url: u })).result.targetId;
    const s = (await cmd('Target.attachToTarget', { targetId: t, flatten: true })).result.sessionId;
    // The page that says that there is no server has another protocol.
    await until(async () => (await cmd('Runtime.evaluate', { expression: 'location.protocol=="http:"&&document.readyState=="complete"' }, s)).result?.result?.value);
    await cmd('Target.detachFromTarget', { sessionId: s });
    if (first) { await cmd('Target.closeTarget', { targetId: first }); first = null; }
  } };
}
async function servo() {
  const p = start(process.env.SERVO, [`--webdriver=${port}`, '--temporary-storage', '--window-size=1280x800', 'about:blank']); p.stdout.resume();
  const rq = async (m, u, b) => { const { value } = await (await fetch(`http://127.0.0.1:${port}${u}`, { method: m, body: b && JSON.stringify(b), headers: { 'content-type': 'application/json' } })).json(); if (value?.error) throw Error(`${u}: ${value.error}`); return value; };
  const s = await until(async () => (await rq('POST', '/session', { capabilities: {} })).sessionId); let first = true;
  return { p, open: async u => {
    if (!first) { const h = await rq('POST', `/session/${s}/window/new`, { type: 'tab' }); await rq('POST', `/session/${s}/window`, { handle: h.handle }); }
    first = false; await rq('POST', `/session/${s}/url`, { url: u });
  } };
}
const go = { webkit, servo, chrome: () => chromium('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'),
  brave: () => chromium('/Applications/Brave Browser.app/Contents/MacOS/Brave Browser'), cef: () => chromium(process.env.CEF) };
const read = pid => JSON.parse(execFileSync(`${B}/memtree`, [String(pid)]));
const b = await go[name](); let n = 0;
try {
  for (const c of counts.split(',').map(Number)) {
    while (n < c) { await b.open(url(n++)); await sleep(1000); }
    await sleep(settle * 1000); const x = read(b.p.pid); await sleep(win * 1000); const y = read(b.p.pid), idle = spent(x, y, win);
    const by = {}; for (const q of y.procs) { const k = q.name.replace(/^com\.apple\./, ''); (by[k] ??= [0, 0]); by[k][0]++; by[k][1] = +(by[k][1] + q.mb).toFixed(1); }
    console.log(JSON.stringify({ browser: name, version: b.version, tabs: c, mb: y.mb, procs: y.count, cpu_pct: +idle.cpu_pct.toFixed(2), mw: +idle.mw.toFixed(1), by }));
  }
} finally { b.p.kill('SIGTERM'); await sleep(1500); b.p.kill('SIGKILL'); fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); }
process.exit(0);
