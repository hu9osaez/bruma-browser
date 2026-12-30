// Six times to the first request, as bench/gate.mjs measures it. By turns: for v in <old> <new>; do BRUMA=$v node research/memory/start.mjs; done
import fs from 'node:fs';
import { EXE, LISTS, launch, sleep, start, temporary, until } from '../../bench/app.mjs'; import { files, listen } from '../../bench/server.mjs'; import { url } from '../../bench/pages.mjs';
let served = []; const { port } = await listen(files(new URL('../../build/speedometer', import.meta.url).pathname, r => served.push(performance.now()))); const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
const store = temporary('rules'), extensions = temporary('extensions'), config = { blocking: { store, lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) }, extensions };
const app = await launch(config, url(0, port)); await app.loaded(url(0, port)); await app.blocking('on'); await app.kill();
const times = [];
for (let i = 0; i < 6; i++) { served = []; const t0 = performance.now(), p = start(config, [url(0, port)], ['pipe', 'ignore', 'ignore']); await until('first', () => served[0]); times.push(served[0] - t0); p.stdin.end(); await until('the last one closed', () => p.exitCode !== null || p.signalCode); await sleep(300); }
times.sort((a, b) => a - b); console.log(EXE, times.map(t => t.toFixed(0)).join(' ')); process.exit();
