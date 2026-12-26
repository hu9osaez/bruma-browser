// try.mjs <engine> [url]: opens one page and says what the page and the window report. For checking a driver.
import { engines, usage, seen, sleep } from './drive.mjs';
import { url as app } from '../../bench/pages.mjs';
const [, , name, url = app(0)] = process.argv;
const engine = await engines[name]();
try {
  await fetch('http://localhost:8765/forget'); await engine.open(url);
  const page = await fetch(`http://localhost:8765/wait?kind=page&at=${encodeURIComponent(new URL(url).host)}&ms=20000`);
  console.log(name, engine.version, page.ok ? JSON.stringify(await page.json()) : 'no report');
  await sleep(1000); const used = usage(engine.pid);
  console.log(JSON.stringify(seen(engine.pid)), used.mb, used.procs.map(p => `${p.name}:${p.mb}`).join(' '));
} finally { await engine.stop(); }
process.exit(0);
