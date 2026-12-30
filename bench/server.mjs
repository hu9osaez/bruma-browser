// Static file server that counts what it serves. Any *.localhost host works, so each tab can be its own site.
// CLI: server.mjs <root> [port]. /probe/ serves the small pages next to this file.
import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path'; import { once } from 'node:events'; import { fileURLToPath } from 'node:url';
const here = path.dirname(fileURLToPath(import.meta.url));
/** What each kind of file is served as. */
export const T = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg', '.webp': 'image/webp', '.json': 'application/json', '.woff2': 'font/woff2' };

/** Listens on both loopback addresses, because browsers may resolve localhost to either. Port 0 picks a free one. */
export async function listen(handler, port = 0) {
  const servers = [];
  for (const host of ['127.0.0.1', '::1']) {
    const s = http.createServer(handler).listen(port, host); await once(s, 'listening');
    port = s.address().port; servers.push(s);
  }
  return { port, close: () => servers.forEach(s => { s.closeAllConnections(); s.close(); }) };
}

/** Answers for every http site a page asks for, so nothing reaches the network. `onHost` sees each `host:port` a browser connects to. */
export async function proxy(handler, onHost = () => {}) {
  const inner = http.createServer(handler), outer = http.createServer(), open = new Set();
  outer.on('connect', (q, socket) => {
    onHost(q.url); open.add(socket); socket.on('close', () => open.delete(socket)).on('error', () => {});
    if (!q.url.endsWith(':80')) return socket.destroy();
    socket.write('HTTP/1.1 200 OK\r\n\r\n'); inner.emit('connection', socket);
  });
  outer.listen(0, '127.0.0.1'); await once(outer, 'listening');
  return { port: outer.address().port, close: () => { open.forEach(s => s.destroy()); outer.close(); } };
}

export function files(root, onServed = () => {}) {
  root = path.resolve(root);
  return (q, s) => {
    let u; try { u = decodeURIComponent(new URL(q.url, 'http://x').pathname); } catch { return s.writeHead(400).end(); }
    const base = u.startsWith('/probe/') ? here : root;
    let f = path.join(base, u);
    const end = (status, headers, body) => { onServed({ host: q.headers.host, path: u, status }); s.writeHead(status, headers).end(body); };
    if (!f.startsWith(base + path.sep)) return end(403);
    if (f.endsWith('/')) f += 'index.html';
    fs.readFile(f, (e, b) => e ? end(404) : end(200, { 'content-type': T[path.extname(f)] ?? 'application/octet-stream' }, b));
  };
}

const attribute = u => u.replace(/&/g, '&amp;').replace(/"/g, '&quot;');
const TAG = {
  script: u => `<script async src="${attribute(u)}"></script>`, image: u => `<img src="${attribute(u)}">`, stylesheet: u => `<link rel=stylesheet href="${attribute(u)}">`,
  xmlhttprequest: u => `<script>fetch(${JSON.stringify(u).replace(/</g, '\\u003c')}, { mode: 'no-cors' }).catch(() => {})</script>`,
};
/** A page that makes each of those recorded requests again. */
export const asking = requests => '<!doctype html><meta charset=utf-8>' + requests.map(r => TAG[r.type](r.url)).join('\n');

if (process.argv[1] === fileURLToPath(import.meta.url)) await listen(files(process.argv[2]), +(process.argv[3] ?? 8765));
