// node back.mjs [bin] : one tab goes through real sites; which processes stay for the way back, and for how long
const [bin] = process.argv.slice(2); if (bin) process.env.BRUMA = bin;
const { launch, sleep, until, usage } = await import('../../bench/app.mjs');
const sites = ['https://en.wikipedia.org/wiki/Chile', 'https://github.com/WebKit/WebKit', 'https://www.xataka.com/', 'https://www.theguardian.com/international', 'https://example.com/'];
const app = await launch({ memory: { idle_ms: +(process.env.IDLE ?? 300000) } }, sites[0]);
const show = what => { const u = usage(app.pid); const w = u.procs.filter(p => /WebContent/.test(p.name)); console.log(what.padEnd(26), 'total', u.procs.reduce((a, p) => a + p.mb, 0).toFixed(0), '| pages', w.map(p => p.mb.toFixed(0)).join(' ')); };
/** Says it with the name of the site only once its own page is there, and not the one before or the one that tells an error. */
const visit = async (s, ms) => {
  const { host } = new URL(s), there = async () => { const { tabs: [tab] } = await app.state(); return !tab.loading && tab.url && new URL(tab.url).host === host && tab.title !== 'No se puede abrir la página'; };
  const came = await until(host, there).catch(error => { if (!error.message.startsWith('timeout')) throw error; }); await sleep(ms); show(came ? host : `${host}, not loaded`);
};
try { await visit(sites[0], 3000); for (const s of sites.slice(1)) { await app.send(`do go ${s}`); await visit(s, 4000); }
  await sleep(15000); show('15 s later'); } finally { await app.kill(); }
process.exit();
