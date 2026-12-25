// node back.mjs [bin] : one tab goes through real sites; which processes stay for the way back, and for how long
const [bin] = process.argv.slice(2); if (bin) process.env.BRUMA = bin;
const { launch, sleep, usage } = await import('../../bench/app.mjs');
const sites = ['https://en.wikipedia.org/wiki/Chile', 'https://github.com/WebKit/WebKit', 'https://www.xataka.com/', 'https://www.theguardian.com/international', 'https://example.com/'];
const app = await launch({ memory: { idle_ms: +(process.env.IDLE ?? 300000) } }, sites[0]);
const show = what => { const u = usage(app.pid); const w = u.procs.filter(p => /WebContent/.test(p.name)); console.log(what.padEnd(26), 'total', u.procs.reduce((a, p) => a + p.mb, 0).toFixed(0), '| pages', w.map(p => p.mb.toFixed(0)).join(' ')); };
try { await app.loaded().catch(() => {}); await sleep(3000); show('wikipedia');
  for (const s of sites.slice(1)) { await app.send(`do go ${s}`); await app.loaded().catch(() => {}); await sleep(4000); show(new URL(s).host); }
  await sleep(15000); show('15 s later'); } finally { await app.kill(); process.exit(); }
