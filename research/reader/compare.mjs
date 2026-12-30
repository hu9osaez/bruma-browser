// Compares what several extractors take out of the saved pages with the body of each article, which pages.json describes with selectors chosen by hand.
// Usage: node research/reader/compare.mjs <folder of snapshot.mjs> [folder with Readability.js] [binary of emblem/]
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
import { launch } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';

const [folder, library = fileURLToPath(new URL('../../vendor/readability', import.meta.url)), emblem] = process.argv.slice(2);
const { articles, others } = JSON.parse(fs.readFileSync(new URL('pages.json', import.meta.url)));
const own = new URL('own.js', import.meta.url);
const page = name => path.join(folder, `${name}.html`);
const server = await listen((q, s) => {
  const name = q.url.slice(1);
  if (name === 'readability.js') return s.writeHead(200, { 'content-type': 'text/javascript' }).end(fs.readFileSync(path.join(library, 'Readability.js')));
  if (name === 'own.js') return s.writeHead(200, { 'content-type': 'text/javascript' }).end(fs.readFileSync(own));
  if (!fs.existsSync(page(name))) return s.writeHead(404).end();
  const here = `http://localhost:${server.port}`;
  s.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(fs.readFileSync(page(name)) + `<script src="${here}/readability.js"></script><script src="${here}/own.js"></script>`);
});

/** Runs in the page. Each extractor gives a text and its time. */
function measure({ body, drop }) {
  const flat = root => { const out = []; const walk = n => { if (n.nodeType === 3) return void out.push(n.data); if (n.nodeType !== 1 || /^(STYLE|SCRIPT|NOSCRIPT|TEMPLATE|BUTTON)$/.test(n.tagName)) return; const inline = /^(A|B|I|EM|STRONG|SPAN|CODE|SUP|SUB|Q|CITE|TIME|SMALL|MARK|FONT|ABBR|S|U|WBR|BDI)$/.test(n.tagName); if (!inline) out.push(' '); n.childNodes.forEach(walk); if (!inline) out.push(' '); }; walk(root); return out.join(''); };
  const timed = run => { const start = performance.now(); let text, failed; try { text = run(); } catch (error) { failed = String(error); } return { text: text ?? '', failed, ms: Math.round(performance.now() - start) }; };
  const visible = () => {
    const copy = document.cloneNode(true), from = [...document.body.querySelectorAll('*')], to = [...copy.body.querySelectorAll('*')];
    from.forEach((e, i) => { if (e.tagName !== 'NOSCRIPT' && getComputedStyle(e).display === 'none') to[i].remove(); });
    return copy;
  };
  const read = copy => new Readability(copy, { serializer: e => e }).parse()?.content;
  const result = {
    reference: '',
    readability: timed(() => { const e = read(document.cloneNode(true)); return e && flat(e); }),
    'readability, only what is shown': timed(() => { const e = read(visible()); return e && flat(e); }),
    own: timed(() => ownArticle(document)?.text),
  };
  if (body) {
    const roots = [...document.querySelectorAll(body)].filter((e, _, all) => !all.some(o => o !== e && o.contains(e)));
    const text = e => { if (getComputedStyle(e).display === 'none' || (drop && e.matches(drop)) || /^(STYLE|SCRIPT|NOSCRIPT|TEMPLATE|BUTTON)$/.test(e.tagName)) return ' '; const inline = getComputedStyle(e).display === 'inline'; return (inline ? '' : ' ') + [...e.childNodes].map(c => c.nodeType === 3 ? c.data : c.nodeType === 1 ? text(c) : '').join('') + (inline ? '' : ' '); };
    result.reference = roots.map(text).join(' ');
  }
  return JSON.stringify(result);
}

const words = text => text.normalize('NFKC').toLowerCase().match(/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]|[\p{L}\p{N}]+/gu) ?? [];
/** Three words in a row, so that a common word of a menu is not one of the article. */
const pieces = text => { const list = words(text), count = new Map(); for (let i = 0; i + 2 < list.length; i++) { const key = list.slice(i, i + 3).join(' '); count.set(key, (count.get(key) ?? 0) + 1); } return count; };
const size = bag => [...bag.values()].reduce((a, b) => a + b, 0);
const less = (a, b) => { let n = 0; const which = []; for (const [key, count] of a) { const left = count - (b.get(key) ?? 0); if (left > 0) { n += left; which.push(key); } } return { n, which }; };

const app = await launch({}), rows = [];
for (const one of [...articles, ...others]) {
  if (!fs.existsSync(page(one.name))) { console.log(one.name, 'is not saved'); continue; }
  const url = `http://localhost:${server.port}/${one.name}`;
  await app.send(`do go ${url}`); if (!await app.loaded(url).catch(() => false)) { console.log(one.name, 'did not load'); continue; }
  const result = JSON.parse(await app.js(`(${measure})(${JSON.stringify({ body: one.body, drop: one.drop })})`.replace(/\n\s*/g, ' ').replace(/\/\*\*.*?\*\//g, '')));
  if (emblem) { const start = performance.now(); result.emblem = JSON.parse(execFileSync(emblem, [page(one.name)], { maxBuffer: 1e9 })); result.emblem.whole = performance.now() - start; }
  const { reference, ...found } = result, right = pieces(reference), total = size(right);
  if (one.body && !total) { console.log(one.name, 'has no text in', one.body); continue; }
  for (const [extractor, { text, ms }] of Object.entries(found)) {
    if (found[extractor].failed) console.log(one.name, extractor, 'failed:', found[extractor].failed);
    const got = pieces(text), missing = less(right, got), extra = less(got, right);
    rows.push({ page: one.name, article: !!one.body, extractor, words: words(text).length, reference: words(reference).length, missing: total ? 100 * missing.n / total : 0, extra: size(got) ? 100 * extra.n / size(got) : 0, ms });
    if (process.env.SHOW?.split(',').includes(one.name)) console.log(`\n${one.name}, ${extractor}\n  missing: ${missing.which.slice(0, 1e9).filter((_, i) => i % 6 === 0).slice(0, 40).join(' | ')}\n  extra: ${extra.which.filter((_, i) => i % 6 === 0).slice(0, 40).join(' | ')}`);
  }
}
await app.quit(); server.close();
const extractors = [...new Set(rows.map(r => r.extractor))], names = [...new Set(rows.filter(r => r.article).map(r => r.page))];
const cell = (page, extractor) => { const r = rows.find(r => r.page === page && r.extractor === extractor); return `${r.missing.toFixed(1)} / ${r.extra.toFixed(1)} / ${r.ms}`; };
console.log(`\n| missing % / extra % / ms | words | ${extractors.join(' | ')} |\n|---|---|${extractors.map(() => '---|').join('')}`);
for (const name of names) console.log(`| ${name} | ${rows.find(r => r.page === name).reference} | ${extractors.map(e => cell(name, e)).join(' | ')} |`);
const mean = (extractor, key) => { const of = rows.filter(r => r.article && r.extractor === extractor); return of.reduce((n, r) => n + r[key], 0) / of.length; };
console.log(`| mean | | ${extractors.map(e => `${mean(e, 'missing').toFixed(1)} / ${mean(e, 'extra').toFixed(1)} / ${mean(e, 'ms').toFixed(0)}`).join(' | ')} |`);
console.log(`\nWords taken from pages that are not an article:`);
for (const { name } of others) console.log(`${name}: ${extractors.map(e => `${e} ${rows.find(r => r.page === name && r.extractor === e)?.words}`).join(', ')}`);
process.exit(0);
