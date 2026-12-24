// Drives a real Bruma build through `--automation`: one command per line on stdin, one JSON answer per line on stdout.
import { spawn, execFileSync } from 'node:child_process'; import { createInterface } from 'node:readline'; import { once } from 'node:events'; import { fileURLToPath } from 'node:url';
const build = fileURLToPath(new URL('../build/', import.meta.url));
export const EXE = process.env.BRUMA ?? `${build}Bruma.app/Contents/MacOS/bruma`;
export const sleep = ms => new Promise(r => setTimeout(r, ms));

/** Kernel footprint and CPU of the app and every WebKit helper macOS attributes to it. */
export const usage = pid => JSON.parse(execFileSync(`${build}memtree`, [String(pid)]));

/** `disclaim` makes Bruma responsible for its own helpers; without it macOS charges them to the terminal. */
export const start = (args, options) => spawn(`${build}disclaim`, [EXE, ...args], options);

export async function until(what, check, ms = 10_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(25)) { const r = await check(); if (r) return r; }
  throw Error(`timeout: ${what}`);
}

export async function launch(...urls) {
  const p = start(['--automation', ...urls], { stdio: ['pipe', 'pipe', 'inherit'] }), waiting = [];
  const exited = once(p, 'exit').then(([code, signal]) => { waiting.splice(0).forEach(w => w.no(Error(`Bruma exited: ${code ?? signal}`))); return code; });
  createInterface({ input: p.stdout }).on('line', l => waiting.shift()?.ok(JSON.parse(l)));
  const answer = () => new Promise((ok, no) => waiting.push({ ok, no }));
  const send = async line => { const a = answer(); p.stdin.write(line + '\n'); const r = await a; if (r.error) throw Error(`${line}: ${r.error}`); return r; };
  await answer();
  const state = () => send('state');
  const js = async code => (await send(`js ${code}`)).js;
  return {
    pid: p.pid, exited, send, state, js,
    /** A real mouse click on the middle of the first element that matches. */
    click: async (selector, keys = '') => {
      const at = await js(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return (r.x + r.width / 2) + " " + (r.y + r.height / 2) })()`);
      await send(`click ${at} ${keys}`.trim());
    },
    /** Waits until the active tab has finished loading `url` (or whatever it is loading, without an argument). */
    loaded: url => until(`load ${url ?? ''}`, async () => { const s = await state(), t = s.tabs[s.active]; return !t.loading && t.url && (!url || t.url === url) && s; }),
    kill: async () => { p.kill('SIGKILL'); await exited; },
  };
}
