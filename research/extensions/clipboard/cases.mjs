import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

export function manifest(mode) {
  assert.ok(['absent', 'optional', 'required', 'withheld'].includes(mode));
  const matches = ['http://127.0.0.1/*'];
  return {
    manifest_version: 3, name: 'Clipboard control', version: '1.0', description: 'Synthetic clipboard policy check',
    permissions: mode === 'required' || mode === 'withheld' ? ['clipboardWrite'] : [],
    optional_permissions: mode === 'optional' ? ['clipboardWrite'] : [],
    host_permissions: matches, content_scripts: [{ matches, js: ['content.js'] }],
    background: { service_worker: 'background.js' }, action: { default_popup: 'popup.html' },
  };
}

export function verify(grant, result, board, expectWrite) {
  assert.equal(grant.read, false);
  assert.equal(result.outcome, expectWrite ? 'fulfilled' : 'rejected');
  if (!expectWrite) assert.equal(result.error.name, 'NotAllowedError');
  assert.equal(board, expectWrite ? 'written' : 'unchanged');
}

export function checkPolicy({ page, popup, granted, requested, optional }, mode) {
  const expected = manifest(mode);
  if (granted) {
    assert.deepEqual(requested, expected.permissions);
    assert.deepEqual(optional, expected.optional_permissions);
    assert.equal(granted.clipboardWrite, mode === 'required');
    assert.equal(granted.clipboardRead, false);
  }
  for (const result of [page, page.content, popup]) {
    assert.equal(result.active, false);
    if (result === popup && mode === 'required') {
      assert.equal(result.outcome, 'pending', 'payload must stay unresolved');
    } else {
      assert.equal(result.outcome, 'rejected');
      assert.equal(result.error.name, 'NotAllowedError');
    }
  }
  assert.equal(popup.background.outcome, 'unavailable');
}

// Runs unchanged in each world. No page message can initiate an extension write.
function probe(context, { target, delay, click, marker, origin }) {
  const api = globalThis.browser ?? globalThis.chrome;
  const describe = e => ({ name: e.name, message: e.message });
  async function attempt() {
    const clipboard = navigator.clipboard;
    const state = {
      context, secure: isSecureContext, active: navigator.userActivation?.isActive ?? null,
      focused: globalThis.document?.hasFocus() ?? null,
      writeText: typeof clipboard?.writeText, write: typeof clipboard?.write,
    };
    if (target !== 'all' && target !== context) return { ...state, outcome: 'skipped' };
    if (!clipboard) return { ...state, outcome: 'unavailable' };
    try {
      // Never provide a payload on a shared desktop. A pending write proves nothing about completion.
      const write = marker ? clipboard.writeText(marker)
        : clipboard.write([new ClipboardItem({ 'text/plain': new Promise(() => {}) })]);
      const outcome = await Promise.race([
        write.then(() => 'fulfilled'),
        new Promise(resolve => setTimeout(() => resolve('pending'), marker ? 3000 : 300)),
      ]);
      return { ...state, outcome };
    } catch (e) { return { ...state, outcome: 'rejected', error: describe(e) }; }
  }
  function run() {
    if (!delay) return attempt();
    return new Promise(resolve => setTimeout(() => resolve(attempt()), delay));
  }
  if (context === 'background') {
    const result = run();
    api.runtime.onMessage.addListener((message, sender, respond) => {
      if (message !== 'result') return;
      result.then(respond);
      return true;
    });
    return;
  }
  if (context === 'content' && location.href !== origin + '/') return;
  const root = document.documentElement;
  async function finish() {
    const result = await run();
    if (context === 'content') {
      root.dataset.content = JSON.stringify(result);
      return;
    }
    if (context === 'popup') {
      const declared = api.runtime.getManifest();
      result.declared = {
        required: declared.permissions?.includes('clipboardWrite') ?? false,
        optional: declared.optional_permissions?.includes('clipboardWrite') ?? false,
      };
      result.permissions = (await api.permissions.getAll()).permissions;
      result.grant = {
        write: await api.permissions.contains({ permissions: ['clipboardWrite'] }),
        read: result.permissions.includes('clipboardRead'),
      };
      try { result.background = await api.runtime.sendMessage('result'); }
      catch (e) { result.background = { error: describe(e) }; }
    } else {
      while (!root.dataset.content) await new Promise(resolve => setTimeout(resolve, 30));
      result.content = JSON.parse(root.dataset.content);
    }
    publish(result);
  }
  function publish(result) {
    root.dataset.result = JSON.stringify(result);
    document.body.append(JSON.stringify(result));
    document.title = 'finished';
  }
  if (click && context === target) {
    const button = document.createElement('button');
    button.textContent = 'Copy synthetic text';
    button.addEventListener('click', e => {
      if (!e.isTrusted || !navigator.userActivation.isActive) return;
      button.disabled = true;
      finish().catch(e => publish({ error: describe(e) }));
    });
    document.body.append(button);
  } else finish().catch(e => publish({ error: describe(e) }));
}

export function fixture(dir, mode, options) {
  const put = (name, text) => fs.writeFileSync(path.join(dir, name), text);
  const script = context => '(' + probe + ')(' + JSON.stringify(context) + ',' + JSON.stringify(options) + ');';
  put('manifest.json', JSON.stringify(manifest(mode), null, 2));
  put('popup.html', '<!doctype html><title>Clipboard</title><body><script src="popup.js"></script>');
  for (const context of ['popup', 'content', 'background']) put(context + '.js', script(context));
  return '<!doctype html><title>Clipboard</title><body><script>' + script('page') + '</script>';
}
