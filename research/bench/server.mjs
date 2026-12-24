// server.mjs <root> [port]: static file server. Any *.localhost host works, so each tab can be its own site.
import http from 'node:http'; import fs from 'node:fs'; import path from 'node:path';
// /probe/ serves the small test pages next to this file; everything else comes from <root> (a Speedometer checkout).
const here = path.dirname(new URL(import.meta.url).pathname);
const root = path.resolve(process.argv[2]), port = +(process.argv[3] ?? 8765);
const T = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg', '.webp': 'image/webp', '.json': 'application/json', '.woff2': 'font/woff2' };
const h = (q, s) => {
  const u = decodeURIComponent(new URL(q.url, 'http://x').pathname), base = u.startsWith('/probe/') ? here : root;
  let f = path.join(base, u);
  if (!f.startsWith(base)) return s.writeHead(403).end();
  if (f.endsWith('/')) f += 'index.html';
  fs.readFile(f, (e, b) => e ? s.writeHead(404).end() : s.writeHead(200, { 'content-type': T[path.extname(f)] ?? 'application/octet-stream' }).end(b));
};
for (const a of ['127.0.0.1', '::1']) http.createServer(h).listen(port, a);
