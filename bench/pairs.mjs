// pairs.mjs <binary> <binary> [pairs=3]: MB with two versions of Bruma, by turns, because the state of the computer moves this number more than most changes.
// Ten live tabs, or TABS of them. With IDLE the unused ones sleep after that many ms.
// Run setup.sh first. Do not cover the window: a hidden page works less.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import { fileURLToPath } from 'node:url';
import { LISTS, launch, sleep, temporary, usage } from './app.mjs'; import { files, listen } from './server.mjs'; import { url } from './pages.mjs'; import { sum } from './frames.mjs';

const [first, second, pairs = 3] = process.argv.slice(2), { TABS = 10, IDLE } = process.env;
if (second) {
  const mb = { [first]: [], [second]: [] }, self = fileURLToPath(import.meta.url);
  for (let i = 0; i < pairs; i++) for (const BRUMA of [first, second]) { mb[BRUMA].push(+execFileSync('node', [self], { env: { ...process.env, BRUMA } })); console.log(BRUMA, mb[BRUMA].at(-1)); }
  for (const [version, all] of Object.entries(mb)) { const { median, min, max } = sum(all); console.log(`${version}: median ${median} MB (${min}-${max})`); }
} else {
  const { port } = await listen(files(fileURLToPath(new URL('../build/speedometer', import.meta.url)), () => {}));
  const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
  const app = await launch({ front: true, blocking: { store: temporary('rules'), lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }, extensions: temporary('extensions'), ...(IDLE && { memory: { idle_ms: +IDLE, awake: 10 } }) }, url(0, port));
  try {
    await app.loaded(url(0, port)); for (let n = 1; n < TABS; n++) { await app.send(`do new-tab ${url(n, port)}`); await app.loaded(url(n, port)); await sleep(300); }
    // The GPU helper keeps drawings for up to 13 s after a page loads.
    await sleep(18_000); console.log(usage(app.pid).mb.toFixed(1));
  } finally { await app.kill(); }
  process.exit();
}
