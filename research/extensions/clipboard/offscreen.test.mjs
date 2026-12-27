import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync(new URL('../../../crates/bruma/src/extensions/offscreen_copy.js', import.meta.url), 'utf8');

// Model only the outgoing event store, never the system pasteboard.
function copy(html, overrides = {}) {
  const listeners = new Map();
  const window = { addEventListener: (name, fn) => listeners.set(name, fn) };
  runInNewContext(script, { window });
  const data = new Map([['text/plain', 'Sample']]);
  if (html) data.set('text/html', html);
  const clipboardData = {
    getData: type => data.get(type) ?? '',
    setData: (type, value) => data.set(type, value),
  };
  listeners.get('copy')?.({ isTrusted: true, defaultPrevented: true, clipboardData, ...overrides });
  assert.equal(data.get('text/plain'), 'Sample');
  return data.get('text/html');
}

const fragment = '<design-fragment><div style="padding: 14px"><b>Sample</b></div></design-fragment>';

test('offscreen copy protects the marker with and without an empty first block', () => {
  const spacer = '<div style="height: 20px"></div>';
  for (const html of [fragment, fragment.replace('<design-fragment>', '<design-fragment>' + spacer)]) {
    assert.equal(copy(html), '<div style="display:table">' + html + '</div>');
  }
});

test('other clipboard formats, ordinary markup and authored root attributes are left alone', () => {
  for (const html of [undefined, '<b>Sample</b>', '<div>Sample</div>', fragment + fragment,
    '<design-fragment id="card">Sample</design-fragment>', '<x-item>Sample</x-other>']) {
    assert.equal(copy(html), html);
  }
});

test('only a trusted copy with replacement data is handled', () => {
  assert.equal(copy(fragment, { isTrusted: false }), fragment);
  assert.equal(copy(fragment, { defaultPrevented: false }), fragment);
  assert.equal(copy(fragment, { clipboardData: null }), fragment);
});
