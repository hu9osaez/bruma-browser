import { test } from 'node:test';
import assert from 'node:assert/strict';
import { checkPolicy, verify, manifest } from './cases.mjs';

test('the fixture never requests read access or pre-grants an optional write', () => {
  for (const mode of ['absent', 'optional', 'required']) {
    const m = manifest(mode);
    assert.deepEqual(m.permissions, mode === 'required' ? ['clipboardWrite'] : []);
    assert.deepEqual(m.optional_permissions, mode === 'optional' ? ['clipboardWrite'] : []);
  }
});

const grant = { write: true, read: false };
const denied = { outcome: 'rejected', error: { name: 'NotAllowedError' }, active: false };
const success = { outcome: 'fulfilled', active: false };
test('a resolved promise alone does not prove a write', () => {
  verify(grant, success, 'written', true);
  for (const board of ['unchanged', undefined, 'other']) assert.throws(() => verify(grant, success, board, true));
  assert.throws(() => verify(grant, denied, 'unchanged', true));
});
test('a rejected write must preserve the sentinel', () => {
  const none = { write: false, read: false };
  verify(none, denied, 'unchanged', false);
  for (const board of ['written', undefined, 'other']) assert.throws(() => verify(none, denied, board, false));
  for (const result of [success, { outcome: 'pending' }, { ...denied, error: { name: 'TypeError' } }])
    assert.throws(() => verify(none, result, 'unchanged', false));
});
test('an unexpected or unknown read permission fails closed', () => {
  for (const read of [true, undefined]) assert.throws(() => verify({ ...grant, read }, success, 'written', true));
});

test('policy checks catch an overly permissive control and missing observations', () => {
  const page = { ...denied, content: denied };
  const popup = { active: false, outcome: 'pending', background: { outcome: 'unavailable' } };
  checkPolicy({ page, popup }, 'required');
  assert.throws(() => checkPolicy({ page: { ...page, content: success }, popup }, 'required'));
  assert.throws(() => checkPolicy({ page, popup }, 'absent'));
  assert.throws(() => checkPolicy({ page, popup: { ...popup, background: undefined } }, 'required'));
});

test('the host must recognize the optional declaration', () => {
  const page = { ...denied, content: denied };
  const popup = { ...denied, background: { outcome: 'unavailable' } };
  const host = { page, popup, granted: { clipboardWrite: false, clipboardRead: false }, requested: [] };
  checkPolicy({ ...host, optional: ['clipboardWrite'] }, 'optional');
  assert.throws(() => checkPolicy({ ...host, optional: [] }, 'optional'));
});
