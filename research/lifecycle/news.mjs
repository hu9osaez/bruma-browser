// What the experiments with real front pages share: the pages, and `blocking` with its rules ready. Importing it opens Bruma once to compile them.
import fs from 'node:fs'; import { LISTS, launch, temporary } from '../../bench/app.mjs'; import { listen } from '../../bench/server.mjs';
export const NEWS = ['https://www.theguardian.com/international', 'https://edition.cnn.com/', 'https://www.emol.com/', 'https://www.latercera.com/', 'https://en.wikipedia.org/wiki/WebKit'];
const texts = LISTS.map(f => fs.readFileSync(f)), lists = await listen((q, s) => s.end(texts[+q.url.slice(1)]));
export const blocking = { store: temporary('rules'), lists: texts.map((_, i) => `http://localhost:${lists.port}/${i}`) };
{ const app = await launch({ blocking }); await app.blocking('on'); await app.kill(); }
