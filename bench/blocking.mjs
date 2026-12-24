// blocking.mjs [list-file...]: fails when Bruma and Brave's engine disagree on more than 1 % of recorded requests.
// Recorded pages are visited in the real app, once with the lists and once without. A local proxy answers everything,
// so nothing reaches the network. A request that Bruma did not make without lists says nothing and is not counted.
// Needs setup.sh, bundle.sh and `cargo build --release --example verdicts`.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
import { LISTS, launch, sleep, temporary } from './app.mjs'; import { listen, proxy } from './server.mjs';

const MIN_AGREEMENT = 99, PAGES = 300, ARMS = 4;
const root = fileURLToPath(new URL('..', import.meta.url)), files = process.argv.length > 2 ? process.argv.slice(2) : LISTS;
const verdicts = path.join(process.env.CARGO_TARGET_DIR ?? `${root}target`, 'release/examples/verdicts');
const pages = execFileSync(verdicts, [`${root}build/adblock-rust/data/requests.json`, String(PAGES), ...files], { maxBuffer: 1e9, encoding: 'utf8' }).trim().split('\n').map(JSON.parse);

const attribute = u => u.replace(/&/g, '&amp;').replace(/"/g, '&quot;');
const TAG = {
  script: u => `<script async src="${attribute(u)}"></script>`, image: u => `<img src="${attribute(u)}">`, stylesheet: u => `<link rel=stylesheet href="${attribute(u)}">`,
  xmlhttprequest: u => `<script>fetch(${JSON.stringify(u).replace(/</g, '\\u003c')}, { mode: 'no-cors' }).catch(() => {})</script>`,
};
const html = page => '<!doctype html><meta charset=utf-8>' + page.requests.map(r => TAG[r.type](r.url)).join('\n');

/** What each page got to ask for: full URLs over http, and only `host:443` for sites that WebKit always opens with https. Null for a page of such a site. */
async function visit(some, blocking) {
  let seen, document, body;
  const web = await proxy((q, s) => {
    const url = `http://${q.headers.host}${q.url}`, type = url === document ? 'text/html' : 'text/plain';
    seen.add(url); s.writeHead(200, { 'content-type': type, 'access-control-allow-origin': '*', 'cache-control': 'no-store' }).end(url === document ? body : '');
  }, host => seen.add(host));
  const app = await launch({ proxy: web.port, ...(blocking && { blocking }) }), out = [];
  if (blocking) await app.blocking('on');
  for (const page of some) {
    seen = new Set(); document = new URL(page.page).href.replace(/[{}|\\^`]/g, encodeURIComponent); body = html(page); await app.send(`do go ${document}`);
    const secure = () => !seen.has(document) && seen.has(`${new URL(document).host}:443`);
    for (let size = -1, still = 0, i = 0; still < 5 && i < 60 && !secure(); i++) { await sleep(100); still = seen.size === size && seen.has(document) ? still + 1 : 0; size = seen.size; }
    if (secure()) { await app.loaded(); out.push(null); continue; }
    if (!seen.has(document)) throw Error(`page not loaded: ${document}`);
    out.push(seen);
  }
  await app.kill(); web.close(); return out;
}

const lists = await listen((q, s) => fs.createReadStream(files[+q.url.slice(1)]).pipe(s)), store = temporary('blocking');
const blocking = { store, lists: files.map((_, i) => `http://localhost:${lists.port}/${i}`) };
{ const app = await launch({ blocking }); await app.blocking('on'); await app.kill(); }
const size = Math.ceil(pages.length / ARMS), parts = Array.from({ length: ARMS }, (_, i) => pages.slice(i * size, (i + 1) * size));
const runs = await Promise.all(parts.map(some => Promise.all([visit(some), visit(some, blocking)])));
lists.close(); fs.rmSync(store, { recursive: true });

const count = { both_block: 0, both_allow: 0, only_brave: 0, only_bruma: 0, not_comparable: 0 }, differ = []; let visited = 0;
parts.forEach((some, k) => some.forEach((page, i) => {
  const [free, blocked] = [runs[k][0][i], runs[k][1][i]];
  if (!free && !blocked) return;
  if (!free || !blocked) throw Error(`only one of the two visits loaded ${page.page}`);
  visited++; const sites = Map.groupBy(page.requests, r => new URL(r.url).host);
  for (const r of page.requests) {
    const url = new URL(r.url).href, host = `${new URL(r.url).host}:443`;
    const same = sites.get(new URL(r.url).host).every(o => o.block === r.block), key = free.has(url) ? url : same && free.has(host) ? host : null;
    if (!key) { count.not_comparable++; continue; }
    const bruma = !blocked.has(key), result = r.block ? (bruma ? 'both_block' : 'only_brave') : bruma ? 'only_bruma' : 'both_allow';
    count[result]++; if (result.startsWith('only')) differ.push(`${result}: ${r.type} ${url.slice(0, 140)} on ${page.page.slice(0, 80)}`);
  }
}));
const compared = count.both_block + count.both_allow + differ.length, agreement = 100 * (compared - differ.length) / compared;
console.log(differ.slice(0, 20).join('\n')); console.table(count);
console.log(JSON.stringify({ date: new Date().toISOString(), macos: execFileSync('sw_vers', ['-productVersion']).toString().trim(), pages: visited, compared, ...count, agreement_pct: +agreement.toFixed(2) }));
process.exit(agreement >= MIN_AGREEMENT && compared > 2500 ? 0 : 1);
