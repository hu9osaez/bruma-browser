// tabs.mjs <hemoglobin|chromium|webkitgtk> [counts] [settle_s] [window_s]: the same as ../tabs.mjs inside the container.
// Memory is PSS, where a page that n processes share counts 1/n for each.
import { spawn, execFileSync } from 'node:child_process'; import fs from 'node:fs';
import { webdriver, sleep } from '../drive.mjs';
import { url } from '../../../bench/pages.mjs';
const [, , name, counts = '1,10,30', settle = '15', span = '10'] = process.argv, port = 20_000 + Math.floor(Math.random() * 20_000), dir = fs.mkdtempSync('/tmp/engine-');
const env = { ...process.env, HOME: dir };
const { command, capabilities } = {
  hemoglobin: {},
  chromium: { command: ['chromedriver', `--port=${port}`], capabilities: { alwaysMatch: { 'goog:chromeOptions': { args: ['--no-sandbox', '--no-first-run', '--window-size=1280,800'], excludeSwitches: ['enable-automation'] } } } },
  webkitgtk: { command: ['WebKitWebDriver', `--port=${port}`], capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: fs.readFileSync('/tmp/minibrowser', 'utf8').trim(), args: ['--automation'] } } } },
}[name];
let child = command && spawn(command[0], command.slice(1), { stdio: 'ignore', env });
const read = () => {
  const parents = {}, all = {};
  for (const pid of fs.readdirSync('/proc').filter(p => /^\d+$/.test(p))) try {
    const stat = fs.readFileSync(`/proc/${pid}/stat`, 'utf8'), rest = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
    parents[pid] = rest[1]; all[pid] = { name: stat.slice(stat.indexOf('(') + 1, stat.lastIndexOf(')')), cpu: (Number(rest[11]) + Number(rest[12])) / 100 };
  } catch { /* gone */ }
  // Hemoglobin leaves the process that started it, and its pages are called exe.
  const mine = pid => { if (!command) return ['hemo', 'exe'].includes(all[pid].name); for (let p = pid; p && p !== '0'; p = parents[p]) if (p === String(child.pid)) return true; return false; };
  let mb = 0, cpu = 0, procs = 0; const by = {};
  for (const pid of Object.keys(all).filter(mine)) try {
    const pss = Number(fs.readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8').match(/^Pss:\s+(\d+)/m)[1]) / 1024;
    procs++; mb += pss; cpu += all[pid].cpu; by[all[pid].name] = [(by[all[pid].name]?.[0] ?? 0) + 1, Math.round((by[all[pid].name]?.[1] ?? 0) + pss)];
  } catch { /* gone */ }
  return { mb, cpu, procs, by };
};
const nodes = async at => { const said = await fetch(`http://localhost:8765/wait?kind=page&at=${new URL(at).host}&ms=30000`); return said.ok ? (await said.json()).nodes : 0; };
const engine = command && await webdriver(port, capabilities), pages = []; let open = 0;
for (const count of counts.split(',').map(Number)) {
  if (!command) { // Its driver has no window, so the window starts again with all the tabs.
    if (child) { execFileSync('pkill', ['-9', '-f', 'hemo ']); await sleep(2000); } await fetch('http://localhost:8765/forget'); pages.length = 0;
    child = spawn('/engines/hemo/bin/hemo', ['--private', ...Array.from({ length: count }, (_, n) => url(n))], { stdio: 'ignore', env });
    for (let n = 0; n < count; n++) pages.push(await nodes(url(n)));
  } else while (open < count) { const at = url(open++); await engine.open(at); pages.push(await nodes(at)); }
  await sleep(settle * 1000); const first = read(); await sleep(span * 1000); const last = read();
  console.log(JSON.stringify({ engine: name, tabs: count, mb: +last.mb.toFixed(1), procs: last.procs, idle_cpu: +(100 * (last.cpu - first.cpu) / span).toFixed(2), pages: pages.slice(0, 10), whole: pages.filter(Boolean).length, by: last.by }));
}
// Its driver takes the browser with it.
if (engine) await engine.call('DELETE', `/session/${engine.session}`).catch(() => {}); else try { execFileSync('pkill', ['-9', '-f', 'hemo ']); } catch { /* gone */ }
child.kill('SIGKILL'); await sleep(1000);
try { fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch { /* one that is still there writes again */ }
process.exit(0);
