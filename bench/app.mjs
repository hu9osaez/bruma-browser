// Drives a real Bruma build through `--automation`: one command per line on stdin, one JSON answer per line on stdout.
import { spawn, execFileSync } from 'node:child_process'; import { createInterface } from 'node:readline'; import { once } from 'node:events'; import { fileURLToPath } from 'node:url'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const build = fileURLToPath(new URL('../build/', import.meta.url));
export const EXE = process.env.BRUMA ?? `${build}Bruma.app/Contents/MacOS/bruma`;
/** EasyList and EasyPrivacy as they were on a fixed day, so that results can be compared. */
export const LISTS = ['easylist', 'easyprivacy'].map(n => `${build}adblock-rust/data/easylist.to/easylist/${n}.txt`);
export const sleep = ms => new Promise(r => setTimeout(r, ms));

/** Kernel footprint, CPU, wakeups and energy of the app and every WebKit helper macOS attributes to it. */
export const usage = pid => JSON.parse(execFileSync(`${build}memtree`, [String(pid)]));
/** How many processes with pages may read the file at `path`, of the app with that `pid`. The sandbox always allows the temporary folder. */
export const readers = (pid, path) => usage(pid).procs.filter(p => p.name.includes('WebContent') && execFileSync(`${build}reads`, [String(p.pid), path], { encoding: 'utf8' }) === 'yes\n').length;

/** What every process spent between two `usage`, by second. One that came or went in between has no two numbers to compare, and counts from its start or not at all. */
export function spent(was, is, seconds) {
  const old = new Map(was.procs.map(p => [p.pid, p])), rate = what => is.procs.reduce((sum, p) => sum + p[what] - (old.get(p.pid)?.[what] ?? 0), 0) / seconds;
  return { cpu_pct: 100 * rate('cpu_s'), wakeups_s: rate('interrupts'), idle_wakeups_s: rate('wakeups'), mw: 1000 * rate('energy_j') };
}

const folders = [];
process.on('exit', () => folders.forEach(folder => fs.rmSync(folder, { recursive: true, force: true, maxRetries: 3 })));
/** A new folder that is deleted when this process ends. */
export function temporary(name) {
  folders.push(fs.mkdtempSync(path.join(os.tmpdir(), `bruma-${name}-`)));
  return folders.at(-1);
}

// Terminals made with Electron have it, and no app that a person opens does. It changes how the memory is kept.
delete process.env.MallocNanoZone;

/** What macOS gives an app that a person opens, and not a process that starts on its own. Nothing for a binary without a bundle. */
const environments = {}, environment = exe => environments[exe] ??= (() => { try { return JSON.parse(execFileSync('plutil', ['-extract', 'LSEnvironment', 'json', '-o', '-', path.join(exe, '../../Info.plist')], { stdio: ['ignore', 'pipe', 'ignore'] })); } catch { return {}; } })();

/** `disclaim` makes Bruma responsible for its own helpers; without it macOS charges them to the terminal. Without `front` the process that this gives is not Bruma, but it ends with it. */
export function start({ exe = EXE, ...config }, urls, stdio) {
  const env = { ...environment(exe), ...process.env };
  if (config.extensions) fs.mkdirSync(env.CFFIXED_USER_HOME = path.join(config.extensions, 'home'), { recursive: true });
  return spawn(`${build}disclaim`, [...config.front ? [] : ['--orphan'], exe, '--automation', JSON.stringify(config), ...urls], { stdio, env });
}

/** The time is for a busy computer: with every suite at once, a process took 16 s to end. */
export async function until(what, check, ms = 30_000) {
  const end = Date.now() + ms; let timer;
  // A Bruma that hangs never answers the check either.
  const late = new Promise((_, no) => { timer = setTimeout(no, ms, Error(`timeout: ${what}`)); });
  try { for (; Date.now() < end; await sleep(25)) { const r = await Promise.race([check(), late]); if (r) return r; } return await late; } finally { clearTimeout(timer); }
}

/** `config`: `proxy` is a local port that answers for every site. `blocking` is `{ store, lists }`: a folder for the compiled rules and the URLs of the filter lists.
 *  `language` is the one of the system, `es` or `en`: without it Bruma speaks Spanish. `exe` is another build, and Bruma does not get it.
 *  `front` opens it in front, for what has to be measured as a person sees it. Without it nobody sees its windows.
 *  `profile` is a folder for what the run keeps for the next one, like its tabs.
 *  `keeps_data` keeps the data of the pages next to the one of the extensions, as in a person's run. Only with `extensions`.
 *  `extensions` is a folder for the installed extensions. WebKit keeps their data under the home folder, so such a run gets a home of its own inside it. */
export async function launch(config, ...urls) {
  const p = start(config, urls, ['pipe', 'pipe', 'inherit']), waiting = []; let end;
  const exited = once(p, 'exit').then(([code, signal]) => { end = Error(`Bruma exited: ${code ?? signal}`); waiting.splice(0).forEach(w => w.no(end)); return code; });
  createInterface({ input: p.stdout }).on('line', l => waiting.shift()?.ok(JSON.parse(l)));
  // One that comes too late still takes its own place, so the next ones get theirs.
  const answer = () => new Promise((ok, no) => { if (end) return no(end); waiting.push({ ok, no }); setTimeout(no, 60_000, Error('timeout: an answer of Bruma')).unref(); });
  const send = async line => { const a = answer(); p.stdin.write(line + '\n'); const r = await a; if (r.error) throw Error(`${line}: ${r.error}`); return r; };
  const { pid } = await answer();
  const state = () => send('state');
  const js = async code => (await send(`js ${code}`)).js;
  const middle = selector => js(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return (r.x + r.width / 2) + " " + (r.y + r.height / 2) })()`);
  return {
    pid, exited, send, state, js,
    /** A real mouse click on the middle of the first element that matches. */
    click: async (selector, keys = '') => send(`click ${await middle(selector)} ${keys}`.trim()),
    /** The pointer goes over the middle of the first element that matches, until its page shows the address of a link: WebKit may not look at the first time. Gives what the state says of it. */
    hover: selector => until(`a link in ${selector}`, async () => { await send(`hover ${await middle(selector)}`); await sleep(100); return (await state()).link; }),
    /** Waits until the active tab has finished loading `url` (or whatever it is loading, without an argument). A page may add a fragment to its own address. */
    loaded: url => until(`load ${url ?? ''}`, async () => { const s = await state(), t = s.tabs[s.active]; return !t.asleep && !t.loading && t.url && (!url || t.url.split('#')[0] === url) && s; }),
    /** Brings a tab to the front and, if it sleeps, wakes it as a person would: with a click on what waits in the place of its page. */
    wake: async index => { await send(`do select-tab ${index}`); const s = await state(); if (s.tabs[s.active].asleep) await send('click 100 100'); },
    blocking: value => until(`blocking ${value}`, async () => (await state()).blocking === value, 120_000),
    /** Ends it as a person would. */
    quit: async () => { p.stdin.end(); await until('the end of Bruma', () => exited.then(() => true)); },
    kill: async () => { if (!end) process.kill(pid, 'SIGKILL'); await exited; },
  };
}

/** Installs those real extensions one by one, closes the pages that they open to say hello, and leaves an ordinary page. */
export async function install(app, folder, names) {
  for (const [i, name] of names.entries()) {
    await app.send(`do install-extension ${folder}/${name}.zip`); await until('the question', async () => (await app.state()).dialog);
    await app.send('answer Instalar'); await until(`${name} on`, async () => (await app.state()).extensions.filter(one => one.on).length > i);
  }
  await sleep(3000); while ((await app.state()).tabs.length > 1) await app.send('do close-tab');
  await app.send('do new-tab https://example.com/'); await app.loaded(); await sleep(8000);
}
