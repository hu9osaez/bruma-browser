// site.mjs <speedometer> <jetstream> [port=8765]
// Serves both suites (JetStream on port+1) and adds one script to every HTML page, so that each engine reports
// what it really did without a driver: GET /wait?id=&ms= answers with what the page sent.
import fs from 'node:fs'; import path from 'node:path';
import { listen } from '../../bench/server.mjs';
const [, , speedometer, jetstream, port = '8765'] = process.argv;
const T = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg',
  '.webp': 'image/webp', '.json': 'application/json', '.woff2': 'font/woff2', '.wasm': 'application/wasm', '.gif': 'image/gif' };
const BEACON = `(function(){if(top!==self)return;var e=[],P="http://localhost:${port}/__report";
addEventListener('error',function(x){e.push(String(x.message||x.type).slice(0,160))},true);addEventListener('unhandledrejection',function(x){e.push('promise '+String(x.reason).slice(0,160))});
function send(k,d){d.kind=k;d.url=location.href;d.ua=navigator.userAgent;d.errors=e.slice(0,8);try{fetch(P,{method:'POST',mode:'no-cors',body:JSON.stringify(d)})}catch(_){var x=new XMLHttpRequest();x.open('POST',P);x.send(JSON.stringify(d))}}
globalThis.__send=send;
addEventListener('load',function(){setTimeout(function(){var c=document.querySelector('canvas');send('page',{nodes:document.querySelectorAll('*').length,text:(document.body.innerText||'').length,canvas:c?c.width:0,seen:document.visibilityState,w:innerWidth,h:innerHeight,dpr:devicePixelRatio,ms:Math.round(performance.now())})},1500)});
addEventListener('SpeedometerDone',function(){var m=benchmarkClient._metrics,o={};for(var k in m)if(k.indexOf('Iteration')<0&&k.indexOf('/')<0)o[k]=m[k].mean;send('speedometer',{score:m.Score.mean,metrics:o})});
addEventListener('JetStreamDone',function(x){send('jetstream',{results:x.detail})});
})();`;
const got = [], waiting = [];
const settle = () => { for (let i = waiting.length; i--;) { const w = waiting[i], k = got.findIndex(r => w.match(r)); if (k >= 0) { waiting.splice(i, 1); clearTimeout(w.t); w.done(got.splice(k, 1)[0]); } } };
const cors = { 'access-control-allow-origin': '*' };
const site = root => (q, s) => {
  const u = new URL(q.url, 'http://x');
  if (u.pathname === '/__beacon.js') return s.writeHead(200, { 'content-type': 'text/javascript' }).end(BEACON);
  if (u.pathname === '/__report') { let b = ''; q.on('data', d => b += d); return q.on('end', () => { s.writeHead(204, cors).end(); try { got.push(JSON.parse(b)); settle(); } catch (e) { console.error('bad report', e.message, b.slice(0, 200)); } }); }
  if (u.pathname === '/wait') { // kind and the part of the address after the host
    const kind = u.searchParams.get('kind'), at = u.searchParams.get('at') ?? '';
    const w = { match: r => r.kind === kind && r.url.includes(at), done: r => s.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(r)) };
    w.t = setTimeout(() => { waiting.splice(waiting.indexOf(w), 1); s.writeHead(408).end(); }, +(u.searchParams.get('ms') ?? 30000)); waiting.push(w); return settle();
  }
  if (u.pathname === '/forget') { got.length = 0; return s.end('ok'); }
  const own = { '/__probe.html': 'probe.html', '/__timer.html': '../../bench/probe/timer.html' }[u.pathname];
  const list = u.pathname.match(/^\/__lists\/(\w+\.txt)$/)?.[1];
  const probe = list ? path.join(process.env.LISTS ?? '.', list) : own && new URL(own, import.meta.url).pathname;
  const f = probe || path.join(root, path.normalize(decodeURIComponent(u.pathname))), g = f.endsWith('/') ? f + 'index.html' : f;
  if (!probe && !g.startsWith(root)) return s.writeHead(403).end();
  fs.readFile(g, (e, d) => {
    if (e) return s.writeHead(404).end();
    const x = path.extname(g); if (x === '.html') d = Buffer.from(String(d).replace(/<head[^>]*>/i, m => m + '<script src="/__beacon.js"></script>'));
    s.writeHead(200, { 'content-type': T[x] ?? 'application/octet-stream', 'content-length': d.length, 'cache-control': 'no-store' }).end(d);
  });
};
await listen(site(path.resolve(speedometer)), +port); await listen(site(path.resolve(jetstream)), +port + 1);
console.log(`site on ${port} and ${+port + 1}`);
