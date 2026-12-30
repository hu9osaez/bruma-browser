// looks.mjs <folder> [scene…]: a picture of each part of the interface, light and dark, with the same made-up data every time.
// looks.mjs pair <before> <after> [out]: puts two of those folders side by side and says how much each picture changed.
// Needs bench/setup.sh and bundle.sh. BRUMA picks the binary, and LANGUAGE the language ("es" or "en").
import { execFileSync } from 'node:child_process'; import fs from 'node:fs'; import path from 'node:path';
import { launch, sleep, temporary, until } from './app.mjs'; import { proxy, listen } from './server.mjs';
import { CHROME, chrome, firefox } from '../tests/browsers.mjs';

const root = new URL('..', import.meta.url).pathname, PIXELS = `${root}build/pixels`;
if (!fs.existsSync(PIXELS)) execFileSync('swiftc', ['-O', `${root}bench/pixels.swift`, '-o', PIXELS]);
const [out, ...wanted] = process.argv.slice(2);
if (out === 'pair') {
  const [before, after, both = path.join(after, 'pares')] = wanted; fs.mkdirSync(both, { recursive: true });
  const all = [...new Set([before, after].flatMap(d => fs.readdirSync(d)))].filter(f => f.endsWith('.png')).sort();
  for (const f of all) {
    let said; try { said = execFileSync(PIXELS, ['pair', path.join(before, f), path.join(after, f), path.join(both, f)], { stdio: ['ignore', 'pipe', 'ignore'] }).toString().trim(); } catch { said = 'sin par'; }
    console.log(said.padEnd(28), f);
  }
  process.exit();
}

const sites = { 'noticias.test': 'Noticias del día', 'recetas.test': 'Recetas de la semana', 'mapas.test': 'Mapas', 'musica.test': 'Música en vivo', 'libros.test': 'Biblioteca pública', 'viajes.test': 'Viajes por el sur' };
const text = 'La niebla entra por el valle antes de que salga el sol y se queda hasta el mediodía. Los pescadores la conocen por su nombre y saben cuándo conviene esperar. ';
const svg = hue => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="hsl(${hue} 60% 50%)"/></svg>`;
const web = await proxy((q, s) => {
  const host = q.headers.host, page = new URL(q.url, 'http://x').pathname, send = (type, body) => s.writeHead(200, { 'content-type': type }).end(body);
  if (host === 'roto.test') return q.socket.destroy();
  if (page === '/icon.svg') return send('image/svg+xml', svg(Object.keys(sites).indexOf(host) * 55));
  if (page === '/largo.zip') { s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': 'attachment; filename="fotos de la costa.zip"', 'content-length': 4e7 }); return s.write(Buffer.alloc(16e6)); }
  if (page === '/corto.zip') return s.writeHead(200, { 'content-type': 'application/zip', 'content-disposition': 'attachment; filename="apuntes.zip"' }).end(Buffer.alloc(20480));
  if (page === '/ventanas') return send('text/html', `<title>Ventanas</title><p>Hola<script>window.open('/a'); window.open('/b')</script>`);
  if (page === '/articulo') return send('text/html; charset=utf-8', `<!doctype html><title>La niebla</title><article><h1>La niebla del valle</h1>${`<p>${text.repeat(5)}</p>`.repeat(6)}</article>`);
  send('text/html; charset=utf-8', `<!doctype html><title>${sites[host] ?? host}</title><link rel="icon" href="/icon.svg"><style>body{font:16px system-ui;margin:48px;color-scheme:light dark}</style><h1>${sites[host] ?? host}</h1><p>${text}</p><input placeholder="Escribe aquí">`);
});
const day = { current: { temperature_2m: 18.4, weather_code: 2, is_day: 1 }, daily: { temperature_2m_max: [21.6], temperature_2m_min: [11.2] } };
const places = [{ name: 'Valparaíso', latitude: -33.036, longitude: -71.62963, admin1: 'Región de Valparaíso', country: 'Chile' }, { name: 'Valparaíso', latitude: 22.7681, longitude: -103.5686, admin1: 'Zacatecas', country: 'México' }];
const asked = await listen((q, s) => {
  const url = new URL(q.url, 'http://x'); s.writeHead(200, { 'content-type': 'application/json' });
  s.end(JSON.stringify(url.pathname.includes('geocoding') ? { results: places } : url.pathname.includes('forecast') ? day : ['niebla', ['niebla en el valle', 'niebla de mar', 'niebla significado', 'niebla en la carretera']]));
});

const extension = (name, description, permissions) => {
  const folder = temporary('extension'), icon = path.join(folder, 'icon.svg');
  fs.writeFileSync(icon, svg(name.length * 40)); fs.writeFileSync(path.join(folder, 'popup.html'), '<!doctype html><body style="width:220px;font:14px system-ui">Hola');
  fs.writeFileSync(path.join(folder, 'manifest.json'), JSON.stringify({ manifest_version: 3, name, description, version: '1.4', permissions, icons: { 128: 'icon.svg' }, action: { default_popup: 'popup.html' } }));
  return folder;
};
const visit = async (app, ...hosts) => { for (const h of hosts) for (const p of ['', '1']) { await app.send(`do go http://${h}/${p}`); await app.loaded(`http://${h}/${p}`); } };
const open = async (app, ...hosts) => { for (const h of hosts) { await app.send(`do new-tab http://${h}/`); await app.loaded(`http://${h}/`); } };
const install = async (app, ...all) => { for (const folder of all) { await app.send(`do install-extension ${folder}`); await until('question', async () => (await app.state()).dialog); await app.send('answer Instalar').catch(() => app.send('answer Install')); await sleep(700); } };
const keep = async (app, ...hosts) => { for (const h of hosts) { await open(app, h); await app.send('do keep-page'); await sleep(200); await app.send('bookmarks done'); } };

const scenes = {
  pagina: async app => { await open(app, ...Object.keys(sites).slice(0, 4)); await app.send('do group-tab 1'); const [group] = (await app.state()).groups; await app.send(`do name-group ${group.id} Viaje`); },
  columna: async app => { await open(app, ...Object.keys(sites).slice(0, 4)); await app.send('do toggle-column'); },
  sugerencias: async app => { await visit(app, 'noticias.test', 'viajes.test'); await app.send('type n'); await app.send('type niebla'); },
  buscador: async app => { await open(app, ...Object.keys(sites).slice(0, 4)); await app.send('do search-tabs'); },
  nueva: async app => { await visit(app, ...Object.keys(sites)); await app.send('do new-tab'); },
  clima: async app => { await visit(app, 'mapas.test'); await app.send('do new-tab'); await app.send('inner press Agregar el clima').catch(() => app.send('inner press Add the weather')); await app.send('inner write valpo'); await sleep(800); },
  sitio: async app => { await visit(app, 'mapas.test'); await app.send('do new-tab'); await app.send('do edit-tile http://mapas.test/'); },
  bienvenida: async () => {},
  bienvenida2: async app => { await next(app); },
  bienvenida3: async app => { await next(app); await next(app); },
  historial: async app => { await visit(app, ...Object.keys(sites)); await app.send('do show-history'); },
  descargas: async app => { await visit(app, 'mapas.test'); await fetchFiles(app); await app.send('do show-downloads'); },
  bajando: async app => { await visit(app, 'mapas.test'); await fetchFiles(app); await app.send('do toggle-download-list'); },
  extensiones: async app => { await install(app, extension('Notas', 'Guarda notas de cada página', ['storage', 'tabs']), extension('Lupa', 'Agranda lo que miras', ['activeTab'])); await app.send('do manage-extensions'); },
  'sin-extensiones': async app => { await app.send('do manage-extensions'); },
  puzle: async app => { await install(app, extension('Notas', 'Guarda notas de cada página', ['storage', 'tabs']), extension('Lupa', 'Agranda lo que miras', ['activeTab'])); await visit(app, 'mapas.test'); await app.send('do show-extensions'); },
  marcadores: async app => { await keep(app, 'mapas.test', 'recetas.test', 'libros.test'); await app.send('do toggle-bookmark-bar'); await app.send('do show-bookmarks'); },
  'barra-marcadores': async app => {
    await keep(app, ...Object.keys(sites)); const { tree } = await app.send('bookmarks'); for (const { id } of tree.bar.slice(3)) await app.send(`do rename-bookmark ${id} `);
    await app.send('do new-bookmark-folder 1 Recetas de casa'); await app.send(`do redirect-bookmark ${tree.bar[1].id} http://jardines.test/`); await app.send(`do rename-bookmark ${tree.bar[1].id} Jardines`); await app.send('do toggle-bookmark-bar');
  },
  enlace: async app => { await visit(app, 'mapas.test'); await app.js('document.body.insertAdjacentHTML("beforeend", "<p><a href=/rutas/costa-norte?dia=domingo>La ruta de la costa norte</a></p>"); 0'); await app.hover('a'); },
  estrella: async app => { await visit(app, 'mapas.test'); await app.send('do keep-page'); },
  importar: async app => { await app.send('do show-import'); },
  ajustes: async app => { await app.send('do show-settings'); },
  escudo: async app => { await visit(app, 'mapas.test'); await app.send('do show-site'); },
  consumo: async app => { await open(app, 'mapas.test', 'recetas.test'); await app.send('do show-usage'); await sleep(2500); },
  buscar: async app => { await visit(app, 'mapas.test'); await app.send('do find'); await app.send('find niebla'); },
  lectura: async app => { await app.send('do go http://mapas.test/articulo'); await app.loaded('http://mapas.test/articulo'); await app.send('do toggle-reader'); await sleep(800); await app.send('do show-reader-look'); },
  error: async app => { await app.send('do go http://roto.test/'); await sleep(1500); },
  privada: async app => { await app.send('do new-private-tab'); },
  grupo: async app => { await open(app, 'mapas.test', 'recetas.test'); await app.send('do group-tab 1'); const [group] = (await app.state()).groups; await app.send(`do edit-group ${group.id}`); },
  ventanas: async app => { await app.send('do go http://mapas.test/ventanas'); await sleep(1500); },
};
const next = async app => { let why; for (const name of ['Continuar', 'Siguiente', 'Continue', 'Next']) try { return await app.send(`inner press ${name}`); } catch (error) { why = error; } throw why; };
const fetchFiles = async app => { await app.send('do go http://mapas.test/corto.zip'); await sleep(900); await app.send('do go http://mapas.test/largo.zip'); await sleep(1200); };

let turn = Promise.resolve(), wrong = 0;
async function take(name) {
  const home = temporary('home'), db = [], sources = name === 'importar' || name.startsWith('bienvenida');
  if (sources) {
    chrome(home, { Default: { name: 'Personal', bar: [['Mapas', 'http://mapas.test/']] }, 'Profile 1': { name: 'Trabajo', bar: [['Libros', 'http://libros.test/']] } }, CHROME);
    db.push(firefox(home, [['Recetas', 'http://recetas.test/']]));
  }
  // The home folder goes through the environment of this process, so only one starts at a time. The store of extensions brings its own home.
  const app = await (turn = turn.catch(() => {}).then(() => {
    process.env.CFFIXED_USER_HOME = home;
    return launch({ profile: temporary('profile'), proxy: web.port, answers: asked.port, welcome: name.startsWith('bienvenida'), ...(sources ? {} : { extensions: temporary('store') }), ...(process.env.LANGUAGE ? { language: process.env.LANGUAGE } : {}) });
  }));
  let failed = '';
  try {
    await app.send('look light');
    try { await scenes[name](app); } catch (e) { failed = String(e).slice(0, 140); }
    for (const look of ['light', 'dark']) {
      await app.send(`look ${look}`); await sleep(900);
      const windows = execFileSync(PIXELS, ['windows', String(app.pid)]).toString().trim().split('\n').map(l => l.split(' ').map(Number)).filter(([, w, h]) => w > 60 && h > 60);
      if (!windows.length) failed ||= 'no window to look at';
      windows.reverse().forEach(([id], n) => { try { execFileSync('/usr/sbin/screencapture', ['-x', '-o', '-l', String(id), path.join(out, `${name}-${look}-${n}.png`)]); } catch { failed ||= 'a window closed'; } });
    }
  } finally { await app.kill(); db.forEach(d => d.close()); }
  if (failed) wrong++;
  console.log(failed ? '✖' : '✔', name, failed);
}
fs.mkdirSync(out, { recursive: true });
const list = wanted.length ? wanted : Object.keys(scenes);
await Promise.all(Array.from({ length: +(process.env.P ?? 4) }, async () => { for (let name; (name = list.shift());) await take(name).catch(e => { wrong++; console.log('✖', name, String(e).slice(0, 200)); }); }));
web.close(); asked.close(); process.exit(wrong ? 1 : 0);
