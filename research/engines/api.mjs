// api.mjs <engine> [out folder]: the tests of mdn-bcd-collector, which look for each API, CSS property, HTML attribute and
// JavaScript feature that MDN knows. Needs its server on port 8080, with bcd-auto.patch. Without every group it writes bcd-<engine>.partial.json, which bcd.py does not read.
import fs from 'node:fs'; import path from 'node:path';
import { engines, hear, sleep } from './drive.mjs';
const [, , name, out = '.'] = process.argv;
await fetch('http://localhost:8765/forget');
const engine = await engines[name](), missing = [];
try {
  const parts = {}, whole = process.env.WHOLE;
  for (const part of whole ? [''] : ['api', 'css', 'html', 'svg', 'mathml', 'javascript', 'webassembly']) {
    const report = hear(`http://localhost:8765/wait?kind=bcd&at=/tests/${part}&ms=240000`);
    engine.open(`http://localhost:8080/tests/${part}?auto`).catch(error => console.error(name, part, String(error).slice(0, 200)));
    const said = await report; if (!said) missing.push(part || 'all'); Object.assign(parts, said?.results); console.log(name, part || 'all', said ? Object.keys(said.results).length : 'nothing'); await sleep(500);
  }
  fs.writeFileSync(path.join(out, `bcd-${name}${missing.length ? '.partial' : ''}.json`), JSON.stringify({ engine: name, version: engine.version, results: parts }));
} finally { await engine.stop(); }
if (missing.length) console.error(name, 'did not finish', missing.join(', '));
process.exit(missing.length ? 1 : 0);
