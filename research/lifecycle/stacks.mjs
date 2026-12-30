// stacks.mjs <folder>: what every hidden page does while WebKit suspends it. Ten local apps, and `sample` in each page from second 12 to 21 after the last one.
import fs from 'node:fs'; import { spawn } from 'node:child_process'; import { once } from 'node:events'; import { fileURLToPath } from 'node:url';
import { launch, sleep, temporary, usage } from '../../bench/app.mjs'; import { files, listen } from '../../bench/server.mjs'; import { url } from '../../bench/pages.mjs';
const { port } = await listen(files(fileURLToPath(new URL('../../build/speedometer', import.meta.url)))), folder = process.argv[2];
const app = await launch({ extensions: temporary('extensions') }, url(0, port));
try {
  await app.loaded(url(0, port)); for (let n = 1; n < 10; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(300); }
  await sleep(12_000);
  const pages = usage(app.pid).procs.filter(p => p.name.includes('WebContent')); if (!pages.length) throw Error('no page has a process');
  await Promise.all(pages.map(p => once(spawn('sample', [p.pid, '9', '1', '-mayDie', '-file', `${folder}/${p.pid}.txt`], { stdio: 'ignore' }), 'exit')));
  // A page may die meanwhile.
  for (const p of pages) if (!fs.existsSync(`${folder}/${p.pid}.txt`)) console.log('no stacks of', p.pid);
} finally { await app.kill(); }
process.exit();
