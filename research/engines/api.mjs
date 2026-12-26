// api.mjs <engine> [out folder]: the tests of mdn-bcd-collector, which look for each API, CSS property, HTML attribute and
// JavaScript feature that MDN knows. Needs its server on port 8080, with bcd-auto.patch.
import fs from 'node:fs'; import path from 'node:path'; import http from 'node:http';
import { engines, sleep } from './drive.mjs';
const [, , name, out = '.'] = process.argv;
await fetch('http://localhost:8765/forget');
const hear = address => new Promise((done, no) => http.get(address, answer => {
  let text = ''; answer.on('data', part => { text += part; }).on('end', () => done(answer.statusCode === 200 ? JSON.parse(text) : null));
}).on('error', no));
const engine = await engines[name]();
try {
  const parts = {}, whole = process.env.WHOLE;
  for (const part of whole ? [''] : ['api', 'css', 'html', 'svg', 'mathml', 'javascript', 'webassembly']) {
    const report = hear(`http://localhost:8765/wait?kind=bcd&at=/tests/${part}&ms=240000`);
    engine.open(`http://localhost:8080/tests/${part}?auto`).catch(error => console.error(name, part, String(error).slice(0, 200)));
    const said = await report; Object.assign(parts, said?.results); console.log(name, part || 'all', said ? Object.keys(said.results).length : 'nothing'); await sleep(500);
  }
  fs.writeFileSync(path.join(out, `bcd-${name}.json`), JSON.stringify({ engine: name, version: engine.version, results: parts }));
} finally { await engine.stop(); }
process.exit(0);
