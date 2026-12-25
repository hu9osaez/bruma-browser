// node behind.mjs <reps> name=binary… : processor time of the app process while 12 tabs load behind the one in front
import { execFileSync } from 'node:child_process'; import http from 'node:http';
const [reps, ...variants] = process.argv.slice(2), drive = {}, got = {}; const sleep = ms => new Promise(r => setTimeout(r, ms));
for (const v of variants) { const [n, b] = v.split('='); process.env.BRUMA = b; drive[n] = await import('../../bench/app.mjs?' + n); }
const server = http.createServer((q, r) => { if (q.url.includes('.png')) return setTimeout(() => r.writeHead(200, { 'content-type': 'image/png', 'cache-control': 'no-store' }).end(Buffer.alloc(30000)), 50 * +q.url.match(/(\d+)\.png/)[1]);
  r.setHeader('content-type', 'text/html'); r.end(`<title>${q.url}</title>` + Array.from({ length: 40 }, (_, i) => `<img src="${q.url}-${i}.png">`).join('')); }).listen(0);
const url = t => `http://127.0.0.1:${server.address().port}/${t}`;
const cpu = pid => { const [m, s] = execFileSync('ps', ['-o', 'cputime=', '-p', pid]).toString().trim().split(':').slice(-2); return +m * 60 + +s; };
for (let r = 0; r < +reps; r++) for (const v of r % 2 ? variants.toReversed() : variants) {
  const [name] = v.split('='), app = await drive[name].launch({}, url('a')); await app.loaded(); await sleep(1500);
  for (let i = 0; i < 12; i++) await app.send(`do new-tab ${url('t' + i)}`); await app.send('do new-tab'); const from = cpu(app.pid);
  await sleep(4500); (got[name] ??= []).push((cpu(app.pid) - from) * 1000); await app.kill();
}
for (const [n, all] of Object.entries(got)) { all.sort((a, b) => a - b); console.log(n.padEnd(9), all[all.length >> 1].toFixed(0) + ' ms', `(${all[0].toFixed(0)}-${all.at(-1).toFixed(0)})`); }
process.exit();
