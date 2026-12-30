// idle.mjs <discard|mixed|timers|rules> ...: what background tabs cost in the WebKit shell, and what can be recovered.
import { spawn, execFileSync } from 'node:child_process'; import { createInterface } from 'node:readline'; import { url } from '../../bench/pages.mjs'; import { spent } from '../../bench/app.mjs';
const [, , mode, ...rest] = process.argv, B = process.env.BIN, sleep = ms => new Promise(r => setTimeout(r, ms));
const host = 'http://s90.localhost:8765/probe/';
async function shell(env = {}) {
  const p = spawn(`${B}/disclaim`, [process.env.SHELL_BIN], { env: { ...process.env, ...env }, stdio: ['pipe', 'pipe', 'ignore'] }), q = [];
  createInterface({ input: p.stdout }).on('line', l => q.shift()?.(l)); const next = () => new Promise(r => q.push(r)); await next();
  return { p, read: () => JSON.parse(execFileSync(`${B}/memtree`, [String(p.pid)])), end: async () => { p.kill('SIGKILL'); await sleep(500); }, send: s => { const r = next(); p.stdin.write(s + '\n'); return r; } };
}
const say = o => console.log(JSON.stringify({ mode, ...o }));
if (mode === 'discard') {
  const s = await shell(); for (let i = 0; i < 10; i++) { await s.send(`open ${url(i)}`); await sleep(700); }
  await s.send(`open ${host}form.html`); await sleep(500);
  await s.send('js 10 document.querySelector("input").value="typed";window.memory="kept";scrollTo(0,1500);history.replaceState({a:1},"","?page=2");1'); await sleep(8000);
  const full = s.read(); for (let i = 0; i < 11; i++) await s.send(`discard ${i}`); await sleep(6000); const empty = s.read();
  const ms = []; for (let i = 0; i < 10; i++) ms.push(+(await s.send(`restore ${i}`)).split(' ')[1]);
  await s.send('restore 10'); await sleep(800);
  const state = await s.send('js 10 JSON.stringify({input:document.querySelector("input").value,js:window.memory||null,scroll:scrollY,url:location.search})');
  say({ tabs: 11, mb_before: full.mb, mb_after_discarding_all: empty.mb, restore_ms: ms.map(Math.round), state_after: state.slice(3) }); await s.end();
}
if (mode === 'mixed') {   // 30 open tabs, only the last 10 alive
  const s = await shell(); for (let i = 0; i < 30; i++) { await s.send(`open ${url(i)}`); await sleep(500); if (i >= 10) await s.send(`discard ${i - 10}`); }
  await sleep(8000); const m = s.read(); say({ tabs: 30, alive: 10, mb: m.mb, procs: m.count }); await s.end();
}
if (mode === 'timers') for (const policy of ['default', 'throttle', 'suspend', 'none']) {
  const s = await shell({ INACTIVE: policy }); for (let i = 0; i < 10; i++) await s.send(`open ${host}timer.html?${i}`);
  await s.send('open ' + host + 'form.html'); await sleep(6000);
  const a = s.read(); await sleep(8000); const b = s.read(); say({ policy, background_tabs: 10, cpu_pct: +spent(a, b, 8).cpu_pct.toFixed(1), mb: b.mb }); await s.end();
}
if (mode === 'rules') for (const list of [[], rest]) {
  const s = await shell(); for (const [i, r] of list.entries()) { const said = await s.send(`rules r${i} ${r}`); if (!said.startsWith('ok')) throw Error(`${r}: ${said}`); }
  for (let i = 0; i < 10; i++) { await s.send(`open ${url(i)}`); await sleep(600); } await sleep(8000); const m = s.read();
  say({ rule_files: list.length, tabs: 10, mb: m.mb, shell_mb: m.procs.find(x => x.pid === s.p.pid).mb, net_mb: m.procs.filter(x => /Networking/.test(x.name)).map(x => x.mb)[0] }); await s.end();
}
process.exit(0);
