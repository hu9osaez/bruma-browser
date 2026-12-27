import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import assert from 'node:assert/strict';
import { launch, temporary, until, sleep } from '../../../bench/app.mjs';
import { listen } from '../../../bench/server.mjs';
import { checkPolicy, fixture, verify } from './cases.mjs';

const exec = promisify(execFile);
async function bruma(dir, url, options) {
  const app = await launch({ extensions: temporary('clipboard-profile'), front: true }, 'about:blank');
  try {
    await app.send('do install-extension ' + dir);
    await until('install prompt', async () => (await app.state()).dialog);
    await app.send('answer Instalar');
    const extension = await until('extension', async () => (await app.state()).extensions.find(e => e.on));
    await app.send('do new-tab ' + url);
    await app.loaded(url);
    await until('page and content', async () => {
      const state = await app.state();
      return state.tabs[state.active].title === 'finished';
    });
    const page = JSON.parse(await app.js('document.documentElement.dataset.result'));
    await app.send('do press-extension ' + extension.id);
    // A JS poll can activate the popup. Read it once, after the self-starting probe.
    await sleep(options.delay + (options.click && options.target === 'popup' ? 12000 : 4500));
    const popup = JSON.parse((await app.send('popup return document.documentElement.dataset.result')).js);
    return { page, popup };
  } finally { await app.quit(); }
}

async function webkit(dir, url, options, mode) {
  const args = mode === 'withheld' ? [dir, url, '--withhold-write'] : [dir, url];
  const { stdout } = await exec(process.env.HOST, args, { timeout: 40000 });
  return JSON.parse(stdout);
}

async function run(engine, mode, options) {
  const dir = temporary('clipboard-fixture');
  let html;
  const web = await listen((request, response) => {
    if (request.url !== '/') return response.writeHead(404).end();
    response.setHeader('Content-Type', 'text/html').end(html);
  });
  try {
    const origin = 'http://127.0.0.1:' + web.port;
    html = fixture(dir, mode, { ...options, origin });
    if (engine === 'manual') {
      console.log('Temporary extension:', dir, 'Test page:', origin + '/');
      await new Promise(resolve => process.once('SIGINT', resolve));
      return;
    }
    const result = await engine(dir, origin + '/', options, mode);
    console.log(JSON.stringify({ engine: engine.name, mode, delay: options.delay, ...result }));
    assert.equal(result.popup.grant.read, false);
    assert.equal(result.popup.grant.write, mode === 'required');
    assert.deepEqual(result.popup.declared, {
      required: mode === 'required' || mode === 'withheld', optional: mode === 'optional',
    });
    if (engine === webkit) {
      assert.deepEqual(result.manifest_errors, []);
      assert.deepEqual(result.context_errors, []);
      assert.equal(result.granted.clipboardRead, false);
      assert.equal(result.granted.clipboardWrite, result.popup.grant.write);
    }
    return result;
  } finally { web.close(); }
}

const engines = { bruma, webkit };
const [command = 'matrix', name, mode, target, timing, trigger, expectation] = process.argv.slice(2);

if (command === 'matrix') {
  for (const variant of ['required', 'absent', 'optional', 'withheld']) {
    for (const delay of [0, 1500]) {
      for (const engine of variant === 'withheld' ? [webkit] : [bruma, webkit]) {
        try { checkPolicy(await run(engine, variant, { delay, target: 'all' }), variant); }
        catch (e) {
          console.error(engine.name, variant, delay, e.stdout || e.message);
          process.exitCode = 1;
        }
      }
    }
  }
} else {
  assert.ok(Object.hasOwn(engines, name) || (command === 'probe' && name === 'manual'));
  assert.ok(['absent', 'optional', 'required'].includes(mode) || (name === 'webkit' && mode === 'withheld'));
  assert.ok(['popup', 'content', 'page', 'background'].includes(target));
  assert.ok(['now', 'later'].includes(timing));
  assert.ok(trigger === 'auto' || (trigger === 'click' && target !== 'background'));
  const options = { target, click: trigger === 'click', delay: timing === 'now' ? 0 : 1500 };
  if (command === 'probe') {
    await run(name === 'manual' ? name : engines[name], mode, options);
  } else {
    assert.equal(command, 'isolated-write');
    assert.equal(process.env.DISPOSABLE_GUI, 'no-clipboard-sharing');
    assert.ok(['allow', 'deny'].includes(expectation));
    const id = crypto.randomUUID().toUpperCase();
    const board = async (...args) => (await exec(process.env.BOARD, ['isolated', id, ...args])).stdout.trim();
    const before = await board();
    const { page, popup } = await run(engines[name], mode, { ...options, marker: 'after-' + id });
    const observation = await board(before);
    const result = { popup, page, content: page.content, background: popup.background }[target];
    console.log(JSON.stringify({ target, observation, expectation }));
    if (!options.click) assert.equal(result.active, false);
    if (options.click && !options.delay) assert.equal(result.active, true);
    verify(popup.grant, result, observation, expectation === 'allow');
  }
}
