// Saves the pages of pages.json as WebKit has them after a normal load, without their scripts. They belong to their sites, so they stay out of the repo.
// Usage: node research/reader/snapshot.mjs <folder> [name…]. Needs the network and bundle.sh.
import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, until } from '../../bench/app.mjs';

const [folder, ...names] = process.argv.slice(2);
const { articles, others } = JSON.parse(fs.readFileSync(new URL('pages.json', import.meta.url)));
const pages = [...articles, ...others].filter(page => !names.length || names.includes(page.name));
fs.mkdirSync(folder, { recursive: true });

const still = `(() => {
  const copy = document.documentElement.cloneNode(true);
  copy.querySelectorAll('script:not([type="application/ld+json"]), iframe, base, link[rel=preload], link[rel=modulepreload], meta[http-equiv]').forEach(e => e.remove());
  const base = document.createElement('base'); base.href = document.baseURI; copy.querySelector('head').prepend(base);
  return '<!DOCTYPE html>' + copy.outerHTML;
})()`.replaceAll('\n', ' ');

async function save({ name, url }) {
  const app = await launch({}, url);
  try {
    // Some never stop loading.
    await until('load', async () => { const { tabs: [tab] } = await app.state(); return tab.url && !tab.loading; }, 20_000).catch(() => {});
    await sleep(1500);
    const html = await app.js(still);
    fs.writeFileSync(path.join(folder, `${name}.html`), html);
    console.log(name, `${Math.round(html.length / 1024)} KB`);
  } catch (error) { console.log(name, 'failed:', error.message); } finally { await app.kill(); }
}
const queue = [...pages];
await Promise.all(Array.from({ length: 5 }, async () => { for (let page; page = queue.shift();) await save(page); }));
