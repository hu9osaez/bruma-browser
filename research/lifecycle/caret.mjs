// caret.mjs <out.jsonl> [rounds=5]: what the caret of a text field costs while nobody types, in the smallest window with WebKit (build/webkit-tabs) and with nothing on the screen.
// `caret` has the keyboard in a field, `none` has it in the page, and `caret, no keyboard` is a window behind another app. All at once in each round. Looks at 10 s.
import { spawn } from 'node:child_process'; import { createInterface } from 'node:readline'; import fs from 'node:fs'; import { fileURLToPath } from 'node:url';
import { sleep, spent, usage } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
const [out, rounds = 5] = process.argv.slice(2), build = fileURLToPath(new URL('../../build/', import.meta.url)), SECONDS = 10;
const { port } = await listen((q, s) => s.setHeader('content-type', 'text/html').end(`<!doctype html><title>t</title><input id=f ${q.url === '/caret' ? 'autofocus' : ''}>`));
const run = async (kind, round, page, KEY) => {
  const p = spawn(`${build}disclaim`, [`${build}webkit-tabs`], { stdio: ['pipe', 'pipe', 'inherit'], env: { ...process.env, AT: '-9000,-9000', ...(KEY && { KEY }) } }), waiting = []; createInterface({ input: p.stdout }).on('line', l => waiting.shift()?.(l));
  const line = () => new Promise(ok => waiting.push(ok)), say = what => { const answer = line(); p.stdin.write(`${what}\n`); return answer; };
  try {
    await line(); await say(`open http://localhost:${port}/${page}`); await sleep(15_000); const was = usage(p.pid); await sleep(SECONDS * 1000); const is = usage(p.pid), cost = spent(was, is, SECONDS);
    const focus = await say('js 0 document.hasFocus() + " " + document.activeElement.id'); fs.appendFileSync(out, JSON.stringify({ kind, round, focus, ...Object.fromEntries(Object.entries(cost).map(([k, v]) => [k, +v.toFixed(2)])) }) + '\n');
  } finally { p.kill('SIGKILL'); }
};
for (let i = 0; i < rounds; i++) await Promise.all([run('caret', i, 'caret', '1'), run('none', i, 'plain', '1'), run('caret, no keyboard', i, 'caret')]);
process.exit();
