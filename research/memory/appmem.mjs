// node appmem.mjs <reps> <tabs> <row|column> <name>=<binary> ... : footprint of the app process alone, by turns; also start time
import { execFileSync } from 'node:child_process'; import http from 'node:http';
const [reps, tabs, side, ...variants] = process.argv.slice(2);
const drive = {}; for (const v of variants) { const [n, b] = v.split('='); process.env.BRUMA = b; drive[n] = await import('../../bench/app.mjs?' + n); }
const sleep = ms => new Promise(r => setTimeout(r, ms));
const server = http.createServer((q, r) => { if (process.env.ICON && q.url.includes('favicon')) { r.setHeader('content-type', 'image/svg+xml'); return r.end('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><circle cx="4" cy="4" r="4" fill="red"/></svg>'); } const t = decodeURIComponent(q.url.slice(1)); r.setHeader('content-type', 'text/html; charset=utf-8'); r.end(`<title>${t}</title><body>${t}`); }).listen(0); await new Promise(r => server.once('listening', r));
const url = t => `http://127.0.0.1:${server.address().port}/${encodeURIComponent(t)}`, got = {};
const mb = s => { const m = s?.match(/([\d.]+) (KB|MB|B)/); return m ? +m[1] / { MB: 1, KB: 1024, B: 1 << 20 }[m[2]] : 0; };
for (let r = 0; r < +reps; r++) for (const v of variants) {
  const [name, bin] = v.split('='); const at = performance.now();
  const app = await drive[name].launch(process.env.IDLE ? { memory: { idle_ms: +process.env.IDLE } } : {}, url('uno')).catch(e => { console.log(e.message); process.exit(1); });
  await app.loaded(); const start = performance.now() - at;
  for (let i = 1; i < +tabs; i++) { await app.send(`do new-tab ${url('Pestaña número ' + i)}`); await app.loaded(); }
  if (side === 'column') await app.send('do toggle-column');
  await sleep(+(process.env.WAIT ?? 3000));
  const text = execFileSync('footprint', ['-p', String(app.pid)], { encoding: 'utf8' });
  const part = c => mb(text.split('\n').find(l => l.trimEnd().endsWith('  ' + c)));
  const row = { total: mb(text.match(/Footprint: [\d.]+ \w+/)?.[0]), small: part('MALLOC_SMALL'), surface: part('IOSurface'), ca: part('CoreAnimation'), cg: part('CG image'), owned: part('Owned physical footprint (unmapped) (graphics)'), start };
  (got[name] ??= []).push(row); await app.kill();
}
for (const [n, rows] of Object.entries(got)) console.log(n.padEnd(8), Object.keys(rows[0]).map(k => { const a = rows.map(r => r[k]).sort((x, y) => x - y); return `${k} ${a[a.length >> 1].toFixed(1)} (${a[0].toFixed(1)}-${a.at(-1).toFixed(1)})`; }).join('  '));
process.exit();
