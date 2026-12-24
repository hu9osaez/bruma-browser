// judge.mjs <judge.jsonl> <rules.json>...: does WebKit, running the converted rules, block what Brave's engine blocks?
// Each page is replayed twice in real WebKit, with and without rules. A local proxy answers everything and
// logs what got through, so nothing reaches the network. Only requests seen in the run without rules count.
import net from 'node:net'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
import { spawn } from 'node:child_process'; import { createInterface } from 'node:readline';
const [, , file, ...rules] = process.argv, pages = fs.readFileSync(file, 'utf8').trim().split('\n').map(JSON.parse);
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bruma-judge-')), sleep = ms => new Promise(r => setTimeout(r, ms));
const TAG = { script: u => `<script async src="${u}"></script>`, image: u => `<img src="${u}">`, stylesheet: u => `<link rel=stylesheet href="${u}">`, xmlhttprequest: u => `<script>fetch(${JSON.stringify(u).replace(/</g, '\\u003c')},{mode:'no-cors'}).catch(()=>{})</script>` };
const esc = u => u.replace(/&/g, '&amp;').replace(/"/g, '&quot;');
async function replay(mine, list) {
  let seen = new Set();
  const srv = net.createServer(c => { c.on('error', () => {}); let host, buf = ''; c.on('data', d => { buf += d.toString('latin1'); let i;
    while ((i = buf.indexOf('\r\n\r\n')) >= 0) { const [m, u] = buf.slice(0, i).split('\r\n')[0].split(' '); buf = buf.slice(i + 4);
      if (m === 'CONNECT') { host = u.replace(/:80$/, ''); c.write('HTTP/1.1 200 OK\r\n\r\n'); }
      else { seen.add(`http://${host}${u}`); c.write('HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\naccess-control-allow-origin: *\r\ncache-control: no-store\r\ncontent-length: 0\r\n\r\n'); } } }); });
  await new Promise(r => srv.listen(0, '127.0.0.1', r));
  const p = spawn(process.env.SHELL_BIN, [], { env: { ...process.env, PROXY: String(srv.address().port) }, stdio: ['pipe', 'pipe', 'ignore'] }), q = [];
  createInterface({ input: p.stdout }).on('line', l => q.shift()?.(l)); const next = () => new Promise(r => q.push(r)); await next();
  const send = s => { const r = next(); p.stdin.write(s + '\n'); return r; };
  const compile = []; for (const [i, r] of list.entries()) compile.push(await send(`rules r${i} ${r}`));
  const out = [];
  for (const [i, g] of mine.entries()) {
    const f = `${dir}/${process.hrtime.bigint()}.html`; fs.writeFileSync(f, '<!doctype html><meta charset=utf-8>' + g.requests.map(r => TAG[r.type](r.type === 'xmlhttprequest' ? r.url : esc(r.url))).join('\n'));
    seen = new Set(); await Promise.race([send(`html ${g.page} ${f}`), sleep(4000)]); await sleep(350); out.push(seen);
  }
  p.stdin.write('quit\n'); srv.close(); return { out, compile };
}
const half = Math.ceil(pages.length / 2), parts = [pages.slice(0, half), pages.slice(half)];
const runs = await Promise.all(parts.flatMap(m => [replay(m, []), replay(m, rules)]));
const n = { both_block: 0, both_allow: 0, only_brave_blocks: 0, only_webkit_blocks: 0 }; let skipped = 0; const ex = { only_brave_blocks: [], only_webkit_blocks: [] };
parts.forEach((m, k) => m.forEach((g, i) => g.requests.forEach(r => { const u = new URL(r.url).href;
  if (!runs[2 * k].out[i].has(u)) return skipped++;
  const w = !runs[2 * k + 1].out[i].has(u), key = r.block ? (w ? 'both_block' : 'only_brave_blocks') : (w ? 'only_webkit_blocks' : 'both_allow'); n[key]++; ex[key]?.push(`${g.page} -> ${r.type} ${u}`.slice(0, 200)); })));
const t = Object.values(n).reduce((a, b) => a + b);
console.log(JSON.stringify({ pages: pages.length, compared: t, skipped, ...n, agreement_pct: +(100 * (n.both_block + n.both_allow) / t).toFixed(2), compile_ms: runs[1].compile }));
fs.writeFileSync(process.env.EXAMPLES ?? '/dev/null', JSON.stringify(ex, null, 1)); fs.rmSync(dir, { recursive: true }); process.exit(0);
