// Uses four real extensions in Bruma the way a person does: uBlock Origin Lite, Dark Reader, SponsorBlock and Bitwarden.
// Needs bench/setup.sh, bundle.sh, the network, and a folder with their official packages for Chrome:
//   node bench/extensions.mjs <folder with ubol.zip, darkreader.zip, sponsorblock.zip and bitwarden.zip> [vault.json]
// vault.json has a test account of a Bitwarden server, never a real one: { server, email, password, login: { port, username, password } }.
// The account has `login` saved for http://localhost:<port>. Without the file, Bitwarden only shows its first screen.
import fs from 'node:fs';
import path from 'node:path';
import { launch, sleep, temporary, until } from './app.mjs';
import { sum } from './frames.mjs';
import { listen } from './server.mjs';

const [packages, vaultFile] = process.argv.slice(2);
const vault = vaultFile && JSON.parse(fs.readFileSync(vaultFile));
/** Videos with a segment that SponsorBlock skips. One can lose it, so there are several. */
const VIDEOS = ['2Dnj9Dw-lX0', 'ERxntvNp4Kc'];

const start = Date.now();
const say = text => console.log(`${((Date.now() - start) / 1000).toFixed(1).padStart(6)} s  ${text}`);
let failed = 0;
const check = async (name, body) => {
  try { say(`ok    ${name}: ${await body()}`); } catch (error) { failed++; say(`FAIL  ${name}: ${error.message}`); }
};

const app = await launch({ extensions: temporary('extensions') }, 'about:blank');
const visit = async url => { await app.send(`do new-tab ${url}`); await app.loaded(); };
const extension = async name => (await app.state()).extensions.find(one => one.name.includes(name));

/** What a person does in the open pop-up: reads it, presses what has a text, and writes. */
const popup = async code => (await app.send(`popup ${code.replace(/\n\s*/g, ' ')}`)).js;
const read = () => popup('return location.hash + " " + document.body.innerText.replace(/\\s+/g, " ")');
const see = (what, limit = 10_000) => until(`${what} in the pop-up`, async () => { const text = await read().catch(() => ''); return what.test(text) && text; }, limit);
const tryPress = what => popup(`
  const all = [...document.querySelectorAll("button, a, [role=menuitem]")].filter(b => b.offsetHeight && !b.disabled);
  const button = all.findLast(b => ${what}.test(b.innerText.trim() || b.ariaLabel || ""));
  button?.click(); return button ? "yes" : "";`).catch(() => '');
const press = what => until(`the button ${what}`, () => tryPress(what));
const write = (selector, text) => until(`the field ${selector}`, () => popup(`
  const field = [...document.querySelectorAll(${JSON.stringify(selector)})].find(f => f.offsetHeight); if (!field) return "";
  field.focus(); field.value = ${JSON.stringify(text)}; field.dispatchEvent(new Event("input", { bubbles: true })); return "yes";`).catch(() => ''));
const open = async name => { await app.send('close-popup'); await app.send(`do press-extension ${(await extension(name)).id}`); };

// WebKit takes what loads in its first seconds for something that was there before, and nobody installs that soon.
await sleep(6000);
const ask = async (url, what) => {
  await app.js(`window.got = ""; delete window.google_tag_data; (() => { const s = document.createElement("script"); s.src = "${url}?" + Math.random(); s.onload = () => window.got = ${what}; s.onerror = () => window.got = "blocked"; document.head.append(s); })(); 0`);
  return until(`an answer of ${url}`, () => app.js('window.got'));
};
const clarity = () => ask('https://www.clarity.ms/tag/abc', '"loaded"');
// uBlock gives this one a harmless copy, because sites break without it.
const analytics = () => ask('https://www.google-analytics.com/analytics.js', 'window.google_tag_data ? "loaded" : "replaced"');
await check('trackers load without extensions', async () => {
  await visit('https://example.com/'); const got = [await clarity(), await analytics()].join(', ');
  if (got !== 'loaded, loaded') throw Error(`the network or the trackers fail on their own: ${got}`);
  return got;
});
await check('the four install', async () => {
  const times = [];
  for (const file of ['ubol', 'darkreader', 'sponsorblock', 'bitwarden']) {
    const before = Date.now();
    await app.send(`do install-extension ${path.resolve(packages, `${file}.zip`)}`);
    await until('the question', async () => (await app.state()).dialog?.buttons.includes('Instalar'));
    await app.send('answer Instalar');
    await until(`${file} installed`, async () => (await app.state()).extensions.filter(one => one.on).length === times.length + 1);
    times.push(Date.now() - before);
  }
  return `${sum(times).median} ms each (${Math.min(...times)}-${Math.max(...times)}): ${(await app.state()).extensions.map(e => `${e.name} ${e.version}`).join(', ')}`;
});

// Three of them open a page to say hello.
await sleep(3000);
await check('Dark Reader darkens a page', async () => {
  // example.com is dark on its own.
  const white = await listen((_, answer) => answer.setHeader('content-type', 'text/html').end('<style>html { background: #fff; color: #000 }</style><title>white</title><p>Hello')); await visit(`http://localhost:${white.port}/`);
  return until('a dark page', async () => {
    const color = await app.js('getComputedStyle(document.documentElement).backgroundColor');
    const [r, g, b] = color.match(/\d+/g).map(Number);
    return r + g + b > 0 && r + g + b < 200 && color;
  });
});

await check('uBlock Origin Lite stops trackers', async () => {
  // Bruma blocks nothing in this run. The rules of the extension take some seconds to compile.
  await visit('https://example.com/');
  const before = [await clarity(), await analytics()];
  await until('the rules', async () => await clarity() === 'blocked' && await analytics() === 'replaced', 40_000);
  return `clarity.ms ${before[0]} and then blocked, analytics.js ${before[1]} and then replaced`;
});

if (vault) {
  const form = await listen((_, answer) => answer.setHeader('content-type', 'text/html').end('<title>login</title><form action=/x method=post><input name=username id=u autocomplete=username><input type=password id=p name=password><button>go</button></form>'), vault.login.port);
  await check('Bitwarden signs in', async () => {
    await visit(`http://localhost:${form.port}/`); await open('Bitwarden');
    // It first offers to be the password manager of the browser, and it ignores its buttons until it has loaded.
    await until('the sign-in form', async () => { await tryPress(/^(skip|log in)$/i); await sleep(400); return /Accessing/.test(await read()); });
    await press(/bitwarden\.com/i); await press(/self-hosted/i);
    await write('#self_hosted_env_settings_form_input_base_url', vault.server); await press(/^save$/i); await see(/Accessing: (?!bitwarden)/i);
    await write('input[type=email]', vault.email); await press(/^continue$/i); await see(/Master password/);
    await write('input[type=password]', vault.password); await press(/^log in/i);
    return (await see(/#\/(tabs|vault)/, 20_000)).slice(0, 60);
  });
  await check('Bitwarden locks and unlocks', async () => {
    await popup('location.hash = "#/account-switcher"; return 0'); await press(/lock now|^lock$/i); await see(/unlock|locked/i);
    // It starts again after it locks, and that closes the pop-up.
    await sleep(8000); await open('Bitwarden'); await see(/locked/i); await write('input[type=password]', vault.password);
    const before = Date.now(); await press(/^unlock$/i); await see(/#\/(tabs|vault)/, 20_000);
    return `${Date.now() - before} ms from the button to the vault`;
  });
  await check('Bitwarden fills a form', async () => {
    await press(/^fill$/i);
    const { username, password } = vault.login;
    await until('the form filled', async () => await app.js('document.querySelector("#u").value + " / " + document.querySelector("#p").value') === `${username} / ${password}`);
    return 'user and password';
  });
  await app.send('close-popup');
} else await check('Bitwarden opens', async () => { await open('Bitwarden'); return (await see(/log in/i)).slice(0, 60); });

await check('SponsorBlock skips a sponsor', async () => {
  for (const id of VIDEOS) {
    const answer = await fetch(`https://sponsor.ajay.app/api/skipSegments?videoID=${id}&categories=["sponsor"]`);
    if (!answer.ok) continue;
    const [from, to] = (await answer.json())[0].segment;
    await visit(`https://www.youtube.com/watch?v=${id}`);
    const video = code => app.js(`(() => { const v = document.querySelector("video"); if (!(v?.duration > 0) || document.querySelector(".ad-showing")) return 0; ${code} })()`);
    // YouTube goes back to the start when it has just loaded.
    const goThere = `if (v.currentTime < ${from - 5}) { v.muted = true; v.play().catch(() => 0); v.currentTime = ${from - 2}; }`;
    let last = 0, read = Date.now();
    // A skip crosses the end of the sponsor, and goes further than the video plays in the same time.
    const at = await until('the skip', async () => {
      const [now, before, played] = [Number(await video(`${goThere} return v.currentTime`)), last, (Date.now() - read) / 1000];
      last = now; read = Date.now();
      return before > from - 3 && before < to && now > to - 1 && now - before > played + 1 && now;
    }, 45_000);
    return `the sponsor goes from ${from.toFixed(1)} s to ${to.toFixed(1)} s, and the video jumped to ${at.toFixed(1)} s`;
  }
  throw Error('no video of the list has a sponsor any more');
});

say(`memory: ${(await app.state()).extensions.map(e => `${e.name.split(' ')[0]} ${e.memory_mb?.toFixed(0) ?? 0} MB`).join(', ')}`);
await app.kill();
process.exit(failed ? 1 : 0);
