// Opens each engine without taking the keyboard, with a throwaway profile, and gives back { pid, open(url), stop() }.
// ENGINES is the folder that setup.sh fills. AT="x,y" is where windows go, in screen points from the top left.
import { spawn, execFileSync } from 'node:child_process';
import { createInterface } from 'node:readline';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';

const root = process.env.ENGINES ?? path.join(os.homedir(), '.cache/bruma-engines');
const bin = path.join(root, 'bin');
const [left, top] = (process.env.AT ?? '300,1130').split(',').map(Number);
const size = { width: 1280, height: 800 };
const mainHeight = Number(process.env.MAIN_HEIGHT ?? 1080);
export const sleep = ms => new Promise(done => setTimeout(done, ms));
export const usage = pid => JSON.parse(execFileSync(path.join(bin, 'memtree'), [String(pid)]));
export const seen = pid => JSON.parse(execFileSync(path.join(bin, 'seen'), usage(pid).procs.map(p => String(p.pid))));

export async function until(what, check, ms = 60_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) {
    try { const got = await check(); if (got) return got; } catch { /* not there yet */ }
  }
  throw Error(`timeout: ${what}`);
}

/** Starts an app bundle in the background. `mark` is an argument that no other process has. */
async function background(app, args, mark, env = {}, said) {
  execFileSync('open', ['-g', '-n', '-a', app, ...(said ? ['--stderr', said, '--stdout', said] : []), ...Object.entries(env).flatMap(([k, v]) => ['--env', `${k}=${v}`]), '--args', ...args]);
  return until('process', () => {
    const list = execFileSync('ps', ['-Axo', 'pid=,ppid=,command=']).toString().split('\n');
    const mine = list.find(l => l.includes(mark) && /^\s*\d+\s+1\s/.test(l));
    return mine && Number(mine.trim().split(/\s+/)[0]);
  });
}
function stopper(pid, dir) {
  return async () => {
    const pids = usage(pid).procs.map(p => p.pid);
    try { process.kill(pid, 'SIGTERM'); } catch { /* gone */ }
    await sleep(1500);
    for (const p of pids) try { process.kill(p, 'SIGKILL'); } catch { /* gone */ }
    if (dir) fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
  };
}
const profile = () => fs.mkdtempSync(path.join(os.tmpdir(), 'bruma-engine-'));
const freePort = () => 20_000 + Math.floor(Math.random() * 20_000);

const webkitVersion = () => execFileSync('defaults', ['read', '/System/Library/Frameworks/WebKit.framework/Resources/Info', 'CFBundleVersion']).toString().trim();
async function webkit(args = [], env = {}) {
  // The shell counts from the bottom left of the main screen, as AppKit does.
  const child = spawn(path.join(bin, 'disclaim'), [process.env.SHELL_BIN ?? path.join(bin, 'webkit-tabs'), ...args],
    { stdio: ['pipe', 'pipe', 'ignore'], env: { ...process.env, ...env, AT: `${left},${mainHeight - top - size.height - 28}` } });
  // A page that never ends to load must not take the answer of a script.
  const answers = { js: [], other: [] };
  createInterface({ input: child.stdout }).on('line', line => answers[line.startsWith('js ') ? 'js' : 'other'].shift()?.(line));
  const answer = kind => new Promise(done => answers[kind].push(done));
  await answer('other');
  const send = line => { const done = answer(line.startsWith('js ') ? 'js' : 'other'); child.stdin.write(`${line}\n`); return done; };
  let last = -1;
  return { pid: child.pid, version: `WebKit ${webkitVersion()}`, stop: stopper(child.pid), send, open: url => { last++; return send(`open ${url}`); },
    run: async script => { const said = await send(`js ${last} JSON.stringify((() => { ${script.replace(/\n\s*/g, ' ')} })())`); return JSON.parse(said.slice(3)); } };
}

export async function devtools(port) {
  const version = await until('devtools', async () => (await fetch(`http://127.0.0.1:${port}/json/version`)).json());
  const socket = new WebSocket(version.webSocketDebuggerUrl); await new Promise(done => { socket.onopen = done; });
  let last = 0; const waiting = new Map();
  socket.onmessage = m => { const d = JSON.parse(m.data); if (d.id) { waiting.get(d.id)?.(d); waiting.delete(d.id); } };
  const send = (method, params = {}, sessionId) => new Promise(done => { waiting.set(++last, done); socket.send(JSON.stringify({ id: last, method, params, sessionId })); });
  return { version: version.Browser, send };
}
async function chromium(app, args = [], env = {}, flag = '--user-data-dir=', prepare = () => {}) {
  const dir = profile(), port = freePort(); prepare(dir);
  const pid = await background(app, [...(flag.endsWith('=') ? [flag + dir] : [flag, dir]), ...(flag.endsWith('=') ? [`--remote-debugging-port=${port}`] : ['--remote-debugging-port', String(port)]), ...args], dir, env);
  const { version, send } = await devtools(port);
  let first = (await send('Target.getTargets')).result.targetInfos.filter(t => t.type === 'page').map(t => t.targetId);
  let last;
  /** The addresses of the pages that are open, without those of extensions. */
  const pages = async () => (await send('Target.getTargets')).result.targetInfos.filter(t => t.type === 'page' && t.url.startsWith('http')).map(t => t.url);
  return { pid, version, send, dir, pages, stop: stopper(pid, dir), run: async script => {
    const { result: attached, error } = await send('Target.attachToTarget', { targetId: last, flatten: true });
    if (error) throw Error(`${error.message}: ${last}`);
    const { sessionId } = attached, { result } = await send('Runtime.evaluate', { returnByValue: true, expression: `(() => { ${script} })()` }, sessionId);
    await send('Target.detachFromTarget', { sessionId }); return result.result.value;
  }, shot: async () => {
    const { result: { sessionId } } = await send('Target.attachToTarget', { targetId: last, flatten: true });
    return Buffer.from((await send('Page.captureScreenshot', {}, sessionId)).result.data, 'base64');
  }, open: async url => {
    const { result, error } = await send('Target.createTarget', { url }); if (error) throw Error(error.message);
    for (const targetId of first) await send('Target.closeTarget', { targetId });
    first = []; last = result.targetId; return last;
  } };
}
const plain = ['--no-first-run', '--no-default-browser-check', '--use-mock-keychain', `--window-size=${size.width},${size.height}`, `--window-position=${left},${top}`];

export async function webdriver(port, capabilities = { alwaysMatch: { webSocketUrl: true } }) {
  const call = async (method, at, body) => {
    const value = (await (await fetch(`http://127.0.0.1:${port}${at}`, { method, body: body && JSON.stringify(body), headers: { 'content-type': 'application/json' } })).json()).value;
    if (value?.error) throw Error(`${value.error}: ${value.message}`);
    return value;
  };
  const made = await until('webdriver', () => call('POST', '/session', { capabilities }).catch(() => call('POST', '/session', { capabilities: {} })));
  const session = made.sessionId, socket = made.capabilities?.webSocketUrl;
  await call('POST', `/session/${session}/window/rect`, { x: left, y: top, ...size }).catch(() => {});
  let first = true;
  return { call, session, socket, open: async url => {
    if (!first) { const { handle } = await call('POST', `/session/${session}/window/new`, { type: 'tab' }); await call('POST', `/session/${session}/window`, { handle }); }
    first = false; await call('POST', `/session/${session}/url`, { url });
  }, run: script => call('POST', `/session/${session}/execute/sync`, { script, args: [] }),
    shot: async () => Buffer.from(await call('GET', `/session/${session}/screenshot`), 'base64') };
}
async function servo() {
  const port = freePort(), app = path.join(root, 'apps/servo/Servo.app');
  const pid = await background(app, [`--webdriver=${port}`, '--temporary-storage', `--window-size=${size.width}x${size.height}`, 'about:blank'], `--webdriver=${port}`);
  return { pid, version: 'Servo 0.9.0', stop: stopper(pid), ...await webdriver(port) };
}
/** What the person had in front, to give it back after an engine that comes forward by itself. */
function front() {
  const asn = execFileSync('lsappinfo', ['front']).toString().trim();
  return execFileSync('lsappinfo', ['info', '-only', 'bundleid', asn]).toString().match(/="(.+)"/)?.[1];
}
async function ladybird() {
  const port = freePort(), dir = profile(), out = path.join(root, 'apps/ladybird/Ladybird.app/Contents/MacOS'), before = front();
  const child = spawn(path.join(bin, 'disclaim'), ['--orphan', path.join(out, 'ladybird-driver'), `--port=${port}`, `--profile-path=${dir}/p`], { stdio: 'ignore' });
  child.unref();
  const pid = await until('process', () => Number(execFileSync('ps', ['-Axo', 'pid=,command=']).toString().split('\n').find(l => l.trim().split(/\s+/)[1]?.endsWith('/ladybird-driver') && l.includes(`--port=${port}`))?.trim().split(/\s+/)[0]));
  const driven = await webdriver(port);
  if (before && before !== front()) execFileSync('open', ['-b', before]);
  return { pid, version: 'Ladybird 2026.52.0', stop: stopper(pid, dir), ...driven };
}

/** Without a window: on macOS it has none yet. */
async function hemoglobin() {
  const port = freePort(), dir = profile();
  const child = spawn(path.join(bin, 'disclaim'), [path.join(root, 'dl/hemo-mac/x/hemo'), '--size', `${size.width}x${size.height}@2`, 'driver', String(port)],
    { stdio: 'ignore', env: { ...process.env, XDG_CONFIG_HOME: dir, XDG_DATA_HOME: dir, XDG_CACHE_HOME: dir, HOME: dir } });
  return { pid: child.pid, version: 'Hemoglobin 61199f0', hidden: true, stop: stopper(child.pid, dir), ...await webdriver(port) };
}
/** Bruma as it is, without extensions. Needs a build with bruma-at.patch for its window to be in sight, and another bundle name
 *  (`app.bruma.bench`), so that `soon` does not touch the preferences of the person. `lists` turns on the blocking, as people have it;
 *  `soon` has WebKit suspend a hidden page after 20 s. */
async function bruma({ lists = [], soon = false } = {}) {
  try { execFileSync('defaults', ['delete', 'app.bruma.bench'], { stdio: 'ignore' }); } catch { /* there is none */ }
  if (soon) execFileSync('defaults', ['write', 'app.bruma.bench', 'DebugWebProcessSuspensionDelay', '-int', '20']);
  const config = { front: true, ...(lists.length && { blocking: { store: profile(), lists } }) };
  const child = spawn(path.join(bin, 'disclaim'), ['--orphan', path.join(root, 'bruma/Bruma.app/Contents/MacOS/bruma'), '--automation', JSON.stringify(config), 'about:blank'],
    { stdio: ['pipe', 'pipe', 'ignore'], env: { ...process.env, BENCH_AT: `${left},${mainHeight - top - size.height}` } });
  const answers = [];
  const answer = () => new Promise(done => answers.push(done));
  createInterface({ input: child.stdout }).on('line', line => answers.shift()?.(JSON.parse(line)));
  const { pid } = await answer(); let first = true;
  const send = async line => { const done = answer(); child.stdin.write(`${line}\n`); const said = await done; if (said.error) throw Error(said.error); return said; };
  if (lists.length) await until('the rules', async () => (await send('state')).blocking === 'on', 120_000);
  return { pid, version: 'Bruma f96af3c', stop: stopper(pid), send,
    open: url => { const line = `do ${first ? 'go' : 'new-tab'} ${url}`; first = false; return send(line); },
    run: async script => JSON.parse((await send(`js JSON.stringify((() => { ${script.replace(/\n\s*/g, ' ')} })())`)).js) };
}

/** Ladybird without its driver, which cannot load extensions. `said` has what it wrote. */
export async function ladybirdWith(extension, url) {
  const dir = profile(), said = `${dir}/said.txt`;
  const pid = await background(path.join(root, 'apps/ladybird/Ladybird.app'), [`--profile-path=${dir}/p`, ...(extension ? [`--load-extension=${extension}`] : []), url], dir, {}, said);
  return { pid, version: 'Ladybird 2026.52.0', stop: stopper(pid, dir), said: () => fs.readFileSync(said, 'utf8') };
}

const lists = ['easylist', 'easyprivacy', 'easylistspanish'].map(list => `http://localhost:8765/__lists/${list}.txt`);

export const engines = { webkit, bruma: () => bruma(), 'bruma-blocking': () => bruma({ lists }), 'bruma-soon': () => bruma({ lists, soon: true }), 'bruma-suspends': () => bruma({ soon: true }), servo, ladybird, hemoglobin,
  // Google's own build of Chromium, with the optimizations that the public snapshots lack.
  chromium: (more = []) => chromium(path.join(root, 'apps/cft/chrome-mac-arm64/Google Chrome for Testing.app'), [...plain, ...more, 'about:blank']),
  ardia: (more = []) => chromium(path.join(root, 'apps/ardia/Ardia.app'), ['--no-onboarding', '--no-ipc', '--use-mock-keychain', ...more], {}, '--data-dir', dir => {
    // Ardia takes its place from the session of the profile.
    const session = JSON.parse(fs.readFileSync(new URL('ardia-session.json', import.meta.url)));
    session.windows[0].frame = [left, mainHeight - top - size.height, size.width, size.height];
    fs.writeFileSync(`${dir}/session.json`, JSON.stringify(session));
  }),
};
