// start.mjs <folder with the four packages, or - for none> <NAME=value or ->... : ms until the first page is drawn when Bruma opens with those settings of malloc (`-` is without any), by turns, with the four extensions or alone.
// The binary is the same for all. REPS=<n> of each (12). BRUMA=<binary>.
import { launch, sleep, temporary, until } from '../../bench/app.mjs'; import { sum } from '../../bench/frames.mjs'; import { listen } from '../../bench/server.mjs';
const [packages, ...kinds] = process.argv.slice(2), extensions = temporary('extensions'), profile = temporary('profile'), config = { extensions, profile, keeps_data: true }, times = kinds.map(() => []);
const { port } = await listen((q, s) => s.setHeader('content-type', 'text/html').end('<title>t</title><h1>Hello</h1>')), url = `http://localhost:${port}/`, now = Date.now;
{ const app = await launch(config, 'about:blank'); await app.loaded();
  if (packages !== '-') for (const [i, name] of ['ubol', 'darkreader', 'sponsorblock', 'bitwarden'].entries()) { await app.send(`do install-extension ${packages}/${name}.zip`); await until('question', async () => (await app.state()).dialog); await app.send('answer Instalar'); await until(name, async () => (await app.state()).extensions.length > i); await sleep(2500); }
  await sleep(3000); await app.quit(); }
const drawn = `(p => p ? performance.timeOrigin + p.startTime : 0)(performance.getEntriesByName('first-contentful-paint')[0]) + ''`;
for (let i = 0; i < (process.env.REPS ?? 12); i++) for (const [k, kind] of kinds.entries()) { const [name, value] = kind.split('='); process.env.MallocSpaceEfficient = '0'; if (value) process.env[name] = value; const t0 = now(), app = await launch(config, url); delete process.env[name]; try { times[k].push(+(await until('drawn', async () => +(await app.js(drawn).catch(() => 0)) && app.js(drawn))) - t0); await sleep(1000); } finally { await app.quit(); } }
for (const [k, kind] of kinds.entries()) console.log(JSON.stringify({ kind, extensions: packages !== '-', ...sum(times[k]), all: times[k].map(ms => +ms.toFixed(1)) })); process.exit();
