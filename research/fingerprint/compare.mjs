// What a page can use to recognize Bruma, with FingerprintJS 5.3.0 (MIT). Needs bundle.sh. Run: node research/fingerprint/compare.mjs <folder with the npm package> <plain, built from plain.swift>
import { spawn } from 'node:child_process'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
const [pack, plain] = process.argv.slice(2), library = fs.readFileSync(path.join(pack, 'dist/fp.esm.js')), got = {};
const html = `<title>fp</title><body><script type=module>import FP from '/fp.js'; const { visitorId, components } = await (await FP.load({ monitoring: false })).get();
const own = o => Object.getOwnPropertyNames(o).sort(); await fetch('/got' + location.search, { method: 'POST', body: JSON.stringify({ visitorId, components: Object.fromEntries(Object.entries(components).map(([k, c]) => [k, JSON.stringify(c.value) ?? 'error'])), names: { window: own(window), navigator: own(Navigator.prototype), document: own(document) } }) });</script>`;
const server = await listen((q, s) => {
  if (q.url === '/fp.js') return s.writeHead(200, { 'content-type': 'text/javascript' }).end(library);
  if (!q.url.startsWith('/got')) return s.writeHead(200, { 'content-type': 'text/html' }).end(html);
  let body = ''; q.on('data', d => body += d).on('end', () => { got[new URL(q.url, 'http://x').searchParams.get('who')] = JSON.parse(body); s.end(); });
});
const at = (who, host = 'localhost') => `http://${host}:${server.port}/?who=${encodeURIComponent(who)}`, answer = async who => { for (let i = 0; i < 100 && !got[who]; i++) await sleep(100); if (!got[who]) throw Error(`no answer from ${who}`); return got[who]; };
const bare = spawn(plain, [at('plain')], { stdio: 'ignore' }); await answer('plain'); bare.kill();
const OPEN = [['private', 'do new-private-tab', 'localhost'], ['private again', 'do new-private-tab', 'localhost'], ['private, another site', 'do new-private-tab', '127.0.0.1'], ['another site', 'do new-tab', '127.0.0.1']];
for (const run of ['first', 'second run']) { const app = await launch({}, at(run)); await answer(run); for (const [who, command, host] of run === 'first' ? OPEN : [['private, second run', 'do new-private-tab', 'localhost']]) { await app.send(`${command} ${at(who, host)}`); await answer(who); } await app.kill(); }
server.close();
const { plain: base, first, ...rest } = got, differ = (a, b) => Object.keys(a.components).filter(k => a.components[k] !== b.components[k]);
console.log('signals', Object.keys(first.components).length); for (const [who, one] of Object.entries({ plain: base, ...rest })) console.log(who.padEnd(21), one.visitorId === first.visitorId ? 'same visitor' : 'another visitor', '| differs in', differ(first, one).join(', ') || 'nothing');
const [one, two] = [got.private, got['private again']]; console.log('two private tabs of a site', one.visitorId === two.visitorId ? 'same visitor' : 'another visitor', '| differ in', differ(one, two).join(', ') || 'nothing');
for (const k of differ(first, one)) console.log(' ', k, '| normal', first.components[k].slice(0, 90), '| private', one.components[k].slice(0, 90));
for (const k of ['window', 'navigator', 'document']) console.log(k, '| only bruma', first.names[k].filter(n => !base.names[k].includes(n)).join(' ') || 'nothing', '| only plain', base.names[k].filter(n => !first.names[k].includes(n)).join(' ') || 'nothing');
process.exit();
