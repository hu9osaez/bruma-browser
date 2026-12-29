// Whether crates/bruma/src/reader/article_probe.js tells the articles from the other pages, and how long it takes. Usage: node research/reader/probe.mjs <folder of snapshot.mjs>
import fs from 'node:fs'; import path from 'node:path';
import { launch } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';

const [folder] = process.argv.slice(2);
const { articles, others } = JSON.parse(fs.readFileSync(new URL('pages.json', import.meta.url)));
const probe = fs.readFileSync(new URL('../../crates/bruma/src/reader/article_probe.js', import.meta.url), 'utf8').replace(/^\s*\/\/.*$/gm, '').replace(/\n\s*/g, ' ');
const server = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(fs.readFileSync(path.join(folder, `${q.url.slice(1)}.html`))));
const app = await launch({}), times = [];
for (const { name, body } of [...articles, ...others]) {
  const url = `http://localhost:${server.port}/${name}`;
  await app.send(`do go ${url}`); await app.loaded(url).catch(() => {});
  // The clock of a page only has whole milliseconds.
  const [is, first, ms] = (await app.js(`(() => { const probe = () => Boolean(${probe}); const zero = performance.now(); const is = probe(); const start = performance.now(); for (let i = 0; i < 50; i++) probe(); return [is, start - zero, (performance.now() - start) / 50].join(); })()`)).split(',');
  times.push(+ms); console.log(`${name}: ${is}${(is === 'true') === !!body ? '' : '  <- wrong'}  first ${first} ms, then ${ms} ms`);
}
console.log(`mean ${(times.reduce((a, b) => a + b) / times.length).toFixed(2)} ms, worst ${Math.max(...times).toFixed(2)} ms`);
await app.quit(); server.close(); process.exit(0);
