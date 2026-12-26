// Memory of the four real extensions right after using each one, and how long they take to rest.
//   node bench/extensions-memory.mjs <folder with ubol.zip, darkreader.zip, sponsorblock.zip and bitwarden.zip> [reps=3]
// Each repetition also measures the same tabs without extensions. Needs bench/setup.sh, bundle.sh and the network.
import { launch, sleep, temporary, until, usage } from './app.mjs';

const [packages, reps = 3] = process.argv.slice(2);
const PACKAGES = ['ubol', 'darkreader', 'sponsorblock', 'bitwarden'];
/** WebKit looks every 30 s, and lets an extension with an open port work for up to two minutes. */
const LONGEST_REST = 170_000;

const samples = {};
const add = (name, value) => (samples[name] ??= []).push(value);

async function run(names) {
  const app = await launch({ front: true, extensions: temporary('extensions') }, 'about:blank');
  const extensions = async () => (await app.state()).extensions;
  for (const [i, name] of names.entries()) {
    await app.send(`do install-extension ${packages}/${name}.zip`);
    await until('the question', async () => (await app.state()).dialog);
    await app.send('answer Instalar');
    await until(`${name} installed`, async () => (await extensions()).length > i);
  }
  await sleep(3000); // their welcome pages
  while ((await app.state()).tabs.length > 1) await app.send('do close-tab');
  await app.send('do new-tab https://example.com/');
  await app.loaded();
  await sleep(8000);

  const all = await extensions();
  for (const { id } of all) {
    await app.send(`do press-extension ${id}`);
    await sleep(1500);
    const { name, memory_mb } = (await extensions()).find(one => one.id === id);
    add(`${name.split(' ')[0]} in use, MB`, memory_mb);
    await app.send('close-popup');
  }
  if (names.length) add('app in use, MB', usage(app.pid).mb);

  const closed = Date.now(), rested = new Set();
  let awake = all;
  while (awake.length && Date.now() - closed < LONGEST_REST) {
    await sleep(1000);
    const now = await extensions();
    awake = now.filter(one => one.memory_mb != null);
    for (const one of now) {
      if (awake.includes(one) || rested.has(one.id)) continue;
      rested.add(one.id);
      add(`${one.name.split(' ')[0]} rests after, s`, (Date.now() - closed) / 1000);
    }
  }
  if (awake.length) console.log(`still awake: ${awake.map(one => one.name)}`);
  else add(names.length ? 'app with all at rest, MB' : 'app without extensions, MB', usage(app.pid).mb);
  await app.kill();
}

for (let i = 0; i < reps; i++) { await run([]); await run(PACKAGES); }
for (const [name, list] of Object.entries(samples)) {
  const sorted = list.map(value => Math.round(value)).sort((a, b) => a - b);
  console.log(`${name.padEnd(30)} ${sorted[sorted.length >> 1]} (${sorted[0]}-${sorted.at(-1)}), n=${sorted.length}`);
}
