// speed.mjs <hemoglobin|chromium>: Speedometer inside the container, in a window. Only the score, to compare the two there.
import { spawn } from 'node:child_process'; import fs from 'node:fs'; import http from 'node:http';
const name = process.argv[2], home = fs.mkdtempSync('/tmp/engine-'), address = 'http://localhost:8765/index.html?startAutomatically=true&iterationCount=10';
await fetch('http://localhost:8765/forget');
const [exe, ...args] = name === 'hemoglobin' ? ['/engines/hemo/bin/hemo', '--private'] : ['chromium', '--no-sandbox', '--no-first-run', '--window-size=1280,1000', `--user-data-dir=${home}`];
const child = spawn(exe, [...args, address], { stdio: 'ignore', env: { ...process.env, HOME: home } }), began = Date.now();
const said = await new Promise(done => http.get('http://localhost:8765/wait?kind=speedometer&ms=400000', answer => { let text = ''; answer.on('data', part => { text += part; }).on('end', () => done(answer.statusCode === 200 ? JSON.parse(text) : null)); }));
console.log(JSON.stringify({ engine: name, score: said?.score ?? null, seconds: (Date.now() - began) / 1000 }));
child.kill('SIGKILL'); await new Promise(done => setTimeout(done, 1000));
try { fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch { /* one that is still there writes again */ }
process.exit(0);
