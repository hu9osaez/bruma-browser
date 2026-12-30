// gpu.mjs <output folder> [quick]: `quick` ends when they are frozen.
// what the GPU process keeps for the front pages that are frozen. Five pages, 30 s to freeze, and then they are discarded one by one: what goes away with each was its own.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs';
import { LISTS, launch, sleep, temporary, usage } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
const out = process.argv[2], texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const NEWS = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://en.wikipedia.org/wiki/WebKit'];
const app = await launch({ blocking: { store: temporary('rules'), lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) } }, 'about:blank');
const now = () => { const { procs, mb } = usage(app.pid), of = n => procs.filter(p => p.name.includes(n)); return { all: Math.round(mb), gpu: Math.round(of('GPU')[0]?.mb ?? 0), web: of('WebContent').map(p => Math.round(p.mb)).sort((a, b) => b - a), pid: of('GPU')[0]?.pid }; };
try {
  await app.blocking('on'); for (const url of NEWS) { await app.send(`do new-tab ${url}`); if (!await Promise.race([app.loaded(url), sleep(12_000)])) console.log('still loading', url); await sleep(1000); const n = now(); console.log('open', new URL(url).host.slice(0, 20), n.all, 'gpu', n.gpu); }
  await sleep(30_000); const n = now(); console.log('frozen', JSON.stringify(n)); fs.writeFileSync(`${out}/gpu-footprint.txt`, execFileSync('footprint', ['-p', String(n.pid)])); fs.writeFileSync(`${out}/gpu-vmmap.txt`, execFileSync('vmmap', ['-summary', String(n.pid)], { stdio: ['ignore', 'pipe', 'ignore'] }));
  if (process.argv[3]) throw 0;
  // The one in front stays, and it is the last. The first is the empty page.
  for (let i = 1; i < NEWS.length; i++) { await app.send(`do sleep-tab ${i}`); await sleep(2500); const m = now(), { tabs } = await app.state(); console.log(tabs[i].asleep ? 'discarded' : 'STAYED', tabs[i].title.slice(0, 24), m.all, 'gpu', m.gpu, JSON.stringify(m.web)); }
} catch (error) { if (error) { console.log(String(error)); process.exitCode = 1; } } finally { await app.kill(); process.exit(); }
