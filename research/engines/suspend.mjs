// suspend.mjs <default|slow|soon|both> [apps|timers|news]: background tabs in the WebKit shell, read over time.
// `soon` asks WebKit to suspend a hidden page after 20 s and not after minutes. `slow` lets it space the timers of hidden pages.
// `timers` pages keep the processor busy 10% of the time. At the end, whether a page kept its state and how long it takes to come back.
import { engines, usage, seen, sleep } from './drive.mjs';
import { url } from '../../bench/pages.mjs';
const [, , mode, pages = 'apps'] = process.argv;
const soon = mode === 'soon' || mode === 'both', slow = mode === 'slow' || mode === 'both';
const shell = await engines.webkit(soon ? ['-DebugWebProcessSuspensionDelay', '20'] : [], slow ? { SLOW_TIMERS: '1' } : {});
const news = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://www.theverge.com/', 'https://en.wikipedia.org/wiki/WebKit'];
const addresses = pages === 'news' ? news : Array.from({ length: 10 }, (_, n) => pages === 'apps' ? url(n) : `http://s${n}0.localhost:8765/__timer.html`);
const read = async (after, span = 10) => {
  const first = usage(shell.pid); await sleep(span * 1000); const last = usage(shell.pid);
  const contents = last.procs.filter(p => p.name.includes('WebContent')).map(p => p.mb).sort((a, b) => a - b);
  return { after, mb: last.mb, contents: +contents.reduce((a, b) => a + b, 0).toFixed(1), cpu: +(100 * (last.cpu_s - first.cpu_s) / span).toFixed(2), mw: +(1000 * (last.energy_j - first.energy_j) / span).toFixed(1) };
};
try {
  for (const address of addresses) { await Promise.race([shell.open(address), sleep(12_000)]); await sleep(pages === 'news' ? 4000 : 700); }
  // The page in front is the same small one in every run.
  await shell.open('http://s99.localhost:8765/__probe.html?quiet'); await shell.send('js 1 window.kept = "yes"; 1');
  const began = Date.now(), at = [];
  for (const second of [14, 45, 90]) { await sleep(Math.max(0, second * 1000 - (Date.now() - began))); at.push(await read(second)); }
  const before = Date.now(); await shell.send('activate 1'); const kept = await shell.send('js 1 String(window.kept)');
  console.log(JSON.stringify({ mode, pages, at, kept: kept.slice(3), back_ms: Date.now() - before, seen: seen(shell.pid).seen }));
} finally { await shell.stop(); }
process.exit(0);
