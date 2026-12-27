import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const script = readFileSync(new URL('../../../crates/bruma/src/extensions/offscreen_copy.js', import.meta.url), 'utf8');

// Model only the outgoing event store and the message to Bruma, never a pasteboard.
function copy(html, overrides = {}) {
  const listeners = new Map(), sent = [];
  const window = { addEventListener: (name, fn) => listeners.set(name, fn) };
  const webkit = { messageHandlers: { copied: { postMessage: message => sent.push(message) } } };
  runInNewContext(script, { window, webkit });
  const data = new Map([['text/plain', 'Sample']]);
  if (html) data.set('text/html', html);
  const clipboardData = { getData: type => data.get(type) ?? '', clearData: () => data.clear() };
  listeners.get('copy')?.({ isTrusted: true, defaultPrevented: true, clipboardData, ...overrides });
  // The message is an object of the other context.
  return { sent: JSON.parse(JSON.stringify(sent)), left: Object.fromEntries(data) };
}

const fragment = '<design-fragment><div style="height: 20px"></div><div style="width: 100%"><b>Sample</b></div></design-fragment>';

test('copied HTML goes to Bruma as it is, and WebKit is left with nothing to write', () => {
  for (const html of [fragment, '<b>Sample</b>', '<design-fragment id="card">Sample</design-fragment>']) {
    assert.deepEqual(copy(html), { sent: [{ html, text: 'Sample' }], left: {} });
  }
});

test('half of a pair of UTF-16 becomes U+FFFD', () => {
  assert.deepEqual(copy('<b>\ud83d</b>').sent, [{ html: '<b>\ufffd</b>', text: 'Sample' }]);
});

test('a copy with no HTML, one that is not trusted and one that is not replaced stay with WebKit', () => {
  assert.deepEqual(copy(undefined), { sent: [], left: { 'text/plain': 'Sample' } });
  for (const overrides of [{ isTrusted: false }, { defaultPrevented: false }, { clipboardData: null }]) {
    assert.deepEqual(copy(fragment, overrides), { sent: [], left: { 'text/plain': 'Sample', 'text/html': fragment } });
  }
});
