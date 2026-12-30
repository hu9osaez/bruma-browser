// extensions.mjs <chromium|ardia|ladybird> <packages> [name,name]: installs each official package alone in a new profile, and says
// whether the engine takes it, which backgrounds run with it, each with the extension that owns it, and what it does to probe.html. `apis` is the list of API of apis/.
import fs from 'node:fs'; import path from 'node:path';
import { engines, ladybirdWith, sleep } from './drive.mjs';
const [, , name, packages, only] = process.argv;
const here = path.dirname(new URL(import.meta.url).pathname);
const PROBE = 'http://localhost:8765/__probe.html';
const all = only?.split(',') ?? ['apis', ...fs.readdirSync(packages).filter(f => f.endsWith('.crx')).map(f => f.slice(0, -4)), 'none'];
const hear = async (kind, ms) => { const said = await fetch(`http://localhost:8765/wait?kind=${kind}&ms=${ms}`); return said.ok ? said.json() : null; };

/** Chromium and what is made from it: the switch loads a folder, and chrome://extensions says how that went. */
async function chromium(folder) {
  const engine = await engines[name](folder ? [`--load-extension=${folder}`, '--disable-features=DisableLoadExtensionCommandLineSwitch'] : []);
  const say = async () => {
    const { result: { targetId } } = await engine.send('Target.createTarget', { url: 'chrome://extensions' });
    const { result: { sessionId } } = await engine.send('Target.attachToTarget', { targetId, flatten: true }); await sleep(1500);
    const { result } = await engine.send('Runtime.evaluate', { awaitPromise: true, returnByValue: true, expression: `chrome.developerPrivate.getExtensionsInfo({includeDisabled:true,includeTerminated:true}).then(all => all.filter(e => e.location !== 'COMPONENT').map(e => ({ id: e.id, name: e.name, version: e.version, state: e.state, reasons: e.disableReasons, manifestErrors: e.manifestErrors.map(x => x.message), runtimeErrors: e.runtimeErrors.map(x => x.message) })))` }, sessionId);
    const targets = (await engine.send('Target.getTargets')).result.targetInfos.filter(t => ['service_worker', 'background_page'].includes(t.type)).map(t => `${t.type} ${t.url.split('/')[2]}`);
    await engine.send('Target.closeTarget', { targetId });
    return { installed: result.result?.value ?? result.exceptionDetails?.text ?? result.result?.description, background: targets };
  };
  return { engine, say };
}
/** Ladybird takes the packages of Firefox, and unpacked folders. The page comes with the start, with the extension already there. */
async function ladybird(source) {
  const engine = await ladybirdWith(source, `${PROBE}?wait=15000`);
  return { engine, say: async () => ({ installed: engine.said().split('\n').filter(l => /extension|manifest/i.test(l)).slice(0, 6) }) };
}
for (const extension of all) {
  const folder = extension === 'apis' ? path.join(here, 'apis') : path.resolve(packages, extension), xpi = `${folder}.xpi`;
  const sources = extension === 'none' ? [null] : name === 'ladybird' && fs.existsSync(xpi) ? [xpi, folder] : [folder];
  for (const source of sources) {
    await fetch('http://localhost:8765/forget'); let engine;
    try {
      const run = await (name === 'ladybird' ? ladybird : chromium)(source); engine = run.engine;
      await sleep(5000); const said = await run.say();
      const apis = extension === 'apis' ? (await hear('apis', 8000))?.results : undefined;
      if (engine.open) await engine.open(PROBE); const probe = await hear('probe', 40000);
      if (probe) for (const key of ['kind', 'url', 'ua', 'errors']) delete probe[key];
      console.log(JSON.stringify({ engine: name, version: engine.version, extension, package: source && path.basename(source), ...said, probe, apis }));
    } catch (error) { console.log(JSON.stringify({ engine: name, extension, package: source && path.basename(source), failed: String(error) })); } finally { await engine?.stop(); }
  }
}
process.exit(0);
