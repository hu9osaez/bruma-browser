// What the scripts of Bruma do, without a window: each one runs with only what it needs of a page. Run: node --test 'tests/*.test.mjs'
import { test } from 'node:test'; import assert from 'node:assert/strict'; import fs from 'node:fs'; import path from 'node:path'; import v8 from 'node:v8'; import vm from 'node:vm';

const ROOT = process.env.ROOT ?? path.join(import.meta.dirname, '..');
/** Runs a script of the crates with `given` as its global things. `end` goes after its text. */
const run = (file, given, end = '') => { const world = vm.createContext(given); world.window = world; vm.runInContext(fs.readFileSync(path.join(ROOT, 'crates', file), 'utf8') + end, world); return world; };

test('what somebody edits does not keep in memory what the page takes away', async () => {
  const listeners = {}, page = run('bruma/src/page/unsent.js', { addEventListener: (name, listener) => { listeners[name] = listener; }, webkit: { messageHandlers: { edited: { postMessage() {} } } } });
  const field = isConnected => ({ isConnected, defaultValue: '', value: 'x', closest: () => null }), edit = one => listeners.input({ composedPath: () => [one] });
  const kept = field(true); edit(kept); const gone = Array.from({ length: 50 }, () => { const one = field(false); edit(one); return new WeakRef(one); });
  v8.setFlagsFromString('--expose-gc'); const collect = vm.runInNewContext('gc');
  // A WeakRef holds what it was made with until the turn ends.
  for (let i = 0; i < 5; i++) { await new Promise(done => setTimeout(done, 10)); collect(); }
  assert.deepEqual([gone.filter(one => one.deref()).length, page.brumaUnsent()], [0, true]); kept.value = ''; assert.equal(page.brumaUnsent(), false);
});

test('the store hears an error only when there is one', async () => {
  const store = answer => {
    const document = new EventTarget; document.addEventListener('bruma-store-ask', ({ detail }) => { const { number } = JSON.parse(detail); queueMicrotask(() => document.dispatchEvent(new CustomEvent('bruma-store-answer', { detail: JSON.stringify({ number, ...answer }) }))); });
    const source = fs.readFileSync(path.join(ROOT, 'crates/bruma/src/extensions/store.js'), 'utf8'), world = vm.createContext({ document, CustomEvent, location: { origin: 'https://store.test' } }); world.window = world;
    vm.runInContext(`(${source.trim().replace(/;$/, '')})('https://store.test')`, world); return world.chrome;
  };
  const install = chrome => new Promise(done => chrome.webstorePrivate.beginInstallWithManifest3({ id: 'a' }, value => done([value, chrome.runtime.lastError?.message])));
  assert.deepEqual(await install(store({ value: { result: '', reason: null } })), ['', undefined]);
  assert.equal(await store({ value: { result: '', reason: null } }).webstorePrivate.beginInstallWithManifest3({ id: 'a' }), '');
  assert.deepEqual(await install(store({ value: { result: 'user_cancelled', reason: 'No' } })), ['user_cancelled', 'No']);
});

test('a listener of onInstalled is there once, and can go', () => {
  const event = () => { const all = new Set; return { all, addListener: one => { all.add(one); }, removeListener: one => { all.delete(one); }, hasListener: one => all.has(one) }; };
  const onInstalled = event(), runtime = { onInstalled, getManifest: () => ({ version: '1' }) }, { all } = onInstalled;
  run('bruma-extensions/src/compat.js', { chrome: { runtime }, console, setTimeout });
  const mine = () => {}; runtime.onInstalled.addListener(mine); runtime.onInstalled.addListener(mine); assert.deepEqual([all.size, runtime.onInstalled.hasListener(mine)], [1, true]);
  runtime.onInstalled.removeListener(mine); assert.deepEqual([all.size, runtime.onInstalled.hasListener(mine)], [0, false]);
});

const PLAYER = 'https://www.youtube.com/youtubei/v1/player?a=1';
/** YouTube, whose first answer is `first`. `asked` has the bodies of what the page and Bruma ask for. */
const youtube = first => {
  const asked = [], url = '/player', site = { on: ['www.youtube.com'], off: [] }, preview = { playabilityStatus: { status: 'OK' }, videoDetails: { videoId: 'v' }, streamingData: 'fast' };
  const answer = async (input, options) => { const request = new Request(new URL(input.url ?? input, PLAYER), input instanceof Request ? new Request(input, options) : options); asked.push(await request.json()); return Response.json(asked.length > 1 ? preview : first); };
  const rules = [...['adSlots', 'adPlacements'].map(key => ({ ...site, do: 'key', by: 'fetch', key, url })), { ...site, do: 'again', sign: 'adSlots', params: 'p', url }];
  const world = run('bruma-blocking/src/scriptlets.js', { location: { hostname: 'www.youtube.com' }, document: { baseURI: PLAYER, getElementById: () => null }, URL, Request, Response, Headers, Blob, DecompressionStream, AbortSignal, XMLHttpRequest: class {}, fetch: answer }, `(${JSON.stringify(rules)});`);
  return { asked, fetch: (...given) => world.fetch(...given).then(answer => answer.json()) };
};
const video = more => ({ videoDetails: { videoId: 'v', title: 'adSlots' }, streamingData: 'slow', ...more }), body = JSON.stringify({ context: 1, videoId: 'v' });

test('a video keeps a title that is the name of an ad', async () => {
  const { asked, fetch } = youtube(video({})); assert.deepEqual(await fetch(PLAYER, { method: 'POST', body }), video({})); assert.equal(asked.length, 1, 'nothing to ask again');
});

test('a video with ads comes fast, however the page asks for it', async () => {
  const ways = [[PLAYER, { method: 'POST', body }], [new Request(PLAYER, { method: 'POST', body })], [new Request(PLAYER), { method: 'POST', body }], [new Request(PLAYER, { method: 'POST', body }), { credentials: 'include' }]];
  for (const [index, way] of ways.entries()) {
    const { asked, fetch } = youtube(video({ adSlots: [1] })), got = await fetch(...way);
    assert.deepEqual([got.streamingData, got.adSlots, asked.length, asked[1]], ['fast', undefined, 2, { context: 1, videoId: 'v', params: 'p' }], `way ${index}`);
  }
});
