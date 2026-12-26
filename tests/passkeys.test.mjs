// What Bruma tells a site about passkeys. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { launch, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

process.env.CFFIXED_USER_HOME = temporary('home');
let web;
before(async () => { web = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end(q.url === '/frame' ? '<p>frame</p>' : '<title>page</title><iframe src=/frame></iframe>')); });
after(() => web.close());

/** Everything that a site can ask, in the page or in its frame. */
const ask = async (app, where) => {
  await app.js(`(async () => { const { PublicKeyCredential: it } = ${where}; window.said = ""; window.said = JSON.stringify({ verifies: await it.isUserVerifyingPlatformAuthenticatorAvailable(), fills: await it.isConditionalMediationAvailable(), can: await it.getClientCapabilities() }); })(); 0`);
  return JSON.parse(await until('an answer', () => app.js('window.said')));
};
/** What an extension with passkeys does, and what macOS would do with a browser that it lets use them. */
const answer = (app, name) => app.js(`PublicKeyCredential.${name} = async () => true; 0`);

test('Passkeys', { concurrency: 3 }, async t => {
  const check = (name, body) => t.test(name, async () => {
    const url = `http://localhost:${web.port}/`, app = await launch({}, url);
    try { await app.loaded(url); await body(app, url); } finally { await app.kill(); }
  });
  await Promise.all([
    check('the new question gets the answer of the old ones, in a page, a frame and a private tab', async (app, url) => {
      const agree = async () => {
        for (const where of ['window', 'window[0]']) {
          const { verifies, fills, can } = await ask(app, where);
          assert.deepEqual([can.userVerifyingPlatformAuthenticator, can.conditionalGet, can.passkeyPlatformAuthenticator], [verifies, fills, verifies || fills], where);
        }
      };
      await agree(); await app.send('do new-private-tab'); await app.send(`do go ${url}`); await app.loaded(url); await agree();
    }),
    check('an extension that has passkeys is believed, only in what it says', async app => {
      await answer(app, 'isUserVerifyingPlatformAuthenticatorAvailable'); const { can } = await ask(app, 'window');
      assert.deepEqual([can.userVerifyingPlatformAuthenticator, can.passkeyPlatformAuthenticator, can.conditionalGet, can.hybridTransport], [true, true, false, false]);
    }),
    check('with the access of macOS, what WebKit says goes through', async app => {
      await answer(app, 'isUserVerifyingPlatformAuthenticatorAvailable'); await answer(app, 'isConditionalMediationAvailable'); const { can } = await ask(app, 'window');
      assert.deepEqual([can.userVerifyingPlatformAuthenticator, can.passkeyPlatformAuthenticator, can.conditionalGet, can.hybridTransport, can['extension:largeBlob']], [true, true, true, true, false]);
    }),
  ]);
});
