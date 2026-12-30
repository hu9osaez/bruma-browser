// own.mjs <folder with the four packages> <output folder> [names=ubol,darkreader,sponsorblock,bitwarden]: what the process of Bruma keeps with extensions, just after they are
// installed and after it opens again with them. Writes `footprint`, `vmmap` and `heap` of both.
import { execFileSync } from 'node:child_process'; import fs from 'node:fs';
import { launch, sleep, temporary, until, usage } from '../../bench/app.mjs';
const [packages, out, names = 'ubol,darkreader,sponsorblock,bitwarden'] = process.argv.slice(2), extensions = temporary('extensions'), profile = temporary('profile');
const look = (app, when) => {
  const { procs, mb } = usage(app.pid), own = procs.find(p => p.pid === app.pid).mb; console.log(names, when, 'bruma', own, 'all', mb);
  if (out !== '-') for (const [tool, args] of [['footprint', ['-p', app.pid]], ['vmmap', ['-summary', app.pid]], ['heap', ['-s', app.pid]]]) fs.writeFileSync(`${out}/${when}-${tool}.txt`, execFileSync(tool, args.map(String), { maxBuffer: 1e9, stdio: ['ignore', 'pipe', 'ignore'] }));
};
const config = { extensions, profile, keeps_data: true };
let app = await launch(config, 'about:blank'); await app.loaded(); await sleep(2000); look(app, 'none');
for (const [i, name] of names.split(',').entries()) {
  await app.send(`do install-extension ${packages}/${name}.zip`); await until('question', async () => (await app.state()).dialog); await app.send('answer Instalar');
  await until(name, async () => (await app.state()).extensions.length > i); await sleep(2500); console.log('  +', name, usage(app.pid).procs.find(p => p.pid === app.pid).mb);
}
await sleep(6000); look(app, 'installed'); await app.quit();
app = await launch(config, 'about:blank'); await until('loaded', async () => (await app.state()).extensions.length === names.split(',').length);
const opened = Date.now();
for (const s of [2, 8, 20]) { await sleep(s * 1000); if (s < 20) console.log('  reopened, after', Math.round((Date.now() - opened) / 1000), usage(app.pid).procs.find(p => p.pid === app.pid).mb); }
look(app, 'reopened'); await app.kill(); process.exit();
