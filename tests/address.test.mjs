// The address always belongs to the page on the screen. Needs bench/setup.sh and bundle.sh. Run: node --test 'tests/*.test.mjs'
import { test, before, after } from 'node:test'; import assert from 'node:assert/strict';
import { launch, sleep, until } from '../bench/app.mjs'; import { listen, proxy } from '../bench/server.mjs';

let server, silent, web; const asked = new Set;
before(async () => {
  server = await listen((q, s) => q.url === '/none' ? s.writeHead(204).end() : s.writeHead(200, { 'content-type': 'text/html' }).end(`<title>${q.url}</title>page`));
  silent = await listen(q => { asked.add(q.url); });
  web = await proxy((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end(`<title>${q.headers.host}</title>page`));
});
after(() => { server.close(); silent.close(); web.close(); });
const evil = p => `http://evil.localhost:${server.port}${p}`, bank = (name = '') => `http://bank.localhost:${silent.port}/${name}`;
const address = async app => (await app.state()).address;
const reaches = (app, wanted) => until(wanted, async () => await address(app) === wanted).catch(async () => assert.equal(await address(app), wanted));

test('Address', { concurrency: 4 }, async t => {
  const check = (name, first, body) => t.test(name, async () => { const app = await launch({}, evil(first)); try { await app.loaded(evil(first)); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('a page does not get the address of a site that it only asks for', '/a', async app => {
      await app.js(`location = ${JSON.stringify(bank('link'))}; 0`); await until('request', () => asked.has('/link')); await sleep(500);
      const { address, tabs: [tab] } = await app.state(); assert.deepEqual([address, tab.url, tab.title], [evil('/a'), evil('/a'), '/a']);
    }),
    check('a click in the address does not keep the one of the page before, and what somebody writes stays', '/a', async app => {
      await app.send('do edit-address'); assert.equal(await address(app), evil('/a')); await app.js("location = '/b'; 0"); await reaches(app, evil('/b'));
      assert.equal((await app.send('type z')).address, 'z', 'it is still all chosen'); await app.js("location = '/c'; 0"); await until('the page', async () => (await app.state()).tabs[0].url === evil('/c')); await sleep(300); assert.equal(await address(app), 'z');
    }),
    check('a page that changes its title all the time ends with the last one', '/a', async app => {
      await app.js("for (let i = 0; i <= 3000; i++) setTimeout(() => document.title = 't' + i, i / 5); 0"); await until('the last one', async () => (await app.state()).tabs[0].title === 't3000'); await until('in the history', async () => JSON.stringify(await app.send('history')).includes('t3000'));
    }),
    check('nor does one that writes in the window that it opened', '/a', async app => {
      await app.send('do toggle-rule opens-windows'); await app.loaded(evil('/a')); await app.js(`w = open(${JSON.stringify(bank('window'))}); 0`);
      await until('request', () => asked.has('/window')); await until('its tab', async () => (await app.state()).tabs.length === 2); assert.doesNotMatch(await address(app), /bank/);
      await app.send('do select-tab 0'); await app.js("setTimeout(() => w.document.write('Tu clave:'), 500); 0"); await app.send('do select-tab 1');
      await until('what it writes', async () => (await app.js('document.body?.innerText ?? ""')).includes('Tu clave:')); assert.doesNotMatch(await address(app), /bank/);
    }),
    t.test('an address that somebody asks for while the one before fails is not lost', async () => {
      // The page of the error is on its way for a few milliseconds, which are not always the same.
      await Promise.all([0, 0.5].map(async late => {
        const app = await launch({ proxy: web.port });
        try {
          for (let i = 0; i < 70; i++) {
            const wanted = `http://wanted${i}.test/`; await app.send(`do go https://fails${i}.test/`); await sleep(i + late); await app.send(`do go ${wanted}`);
            await until('page', async () => (await app.state()).tabs[0].title === `wanted${i}.test`); assert.equal(await address(app), wanted);
          }
        } finally { await app.kill(); }
      }));
    }),
    check('where the person goes shows at once, and what is on the screen comes back when it stops', '/a', async app => {
      await app.send(`do go ${bank()}`); assert.equal(await address(app), bank());
      await app.send('do stop'); await reaches(app, evil('/a'));
      await app.send(`do go ${bank('stop')}`); await until('request', () => asked.has('/stop')); await app.send('do stop'); await reaches(app, evil('/a'));
      await app.send(`do go ${evil('/none')}`); await reaches(app, evil('/a'));
    }),
    check('going back shows at once where it goes', '/a', async app => {
      await app.send(`do go ${evil('/b')}`); await app.loaded(evil('/b')); await app.send('do back'); await reaches(app, evil('/a')); await app.loaded(evil('/a'));
      await app.send('do forward'); await reaches(app, evil('/b')); await app.loaded(evil('/b')); await app.js('history.pushState(0, "", "/inside"); 0'); await reaches(app, evil('/inside'));
    }),
    check('a user name does not pass for the server', '/a', async app => {
      await app.send(`do go http://www.paypal.com-signin@evil.localhost:${server.port}/user`); await until('page', async () => (await app.state()).tabs[0].title === '/user'); assert.equal(await address(app), evil('/user'));
    }),
    check('a window that gets narrower still shows the end of a long server', '/a', async app => {
      const host = `bank.test.${'x'.repeat(50)}.evil.localhost`; await app.send('size 1200 700'); await app.send(`do go http://${host}:${server.port}/`); await until('all of it', async () => (await app.state()).address === `http://${host}:${server.port}/`);
      await app.send('size 480 700'); const shown = (await app.state()).address; assert.ok(shown.startsWith('http://…') && shown.endsWith(`.evil.localhost:${server.port}/`), shown);
      await app.send('size 1200 700'); assert.equal((await app.state()).address, `http://${host}:${server.port}/`);
    }),
    check('a click anywhere in the bar selects all of it, ready to write another', '/a', async app => {
      const press = async (...where) => (await app.send(`press-address ${where.join(' ')}`)).selected, leave = () => app.send('key escape');
      for (const [x, y] of [[40, 16], [330, 16], [40, 2], [40, 30], [4, 16]]) { assert.equal(await press(x, y), evil('/a'), `at ${x}, ${y}`); await leave(); }
      const some = await press(60, 16, 120); assert.ok(some && some !== evil('/a') && evil('/a').includes(some), some); await leave();
      await press(40, 16); assert.equal(await press(60, 16), ''); assert.equal(await press(60, 30), '', 'the cursor stays where it was'); await leave();
      await press(40, 16); assert.equal((await app.send('type z')).address, 'z');
    }),
    check('a long name shows its end, which is who the server is', '/a', async app => {
      const host = `${['www.paypal.com', ...Array(20).fill('signin-secure')].join('.').slice(0, 230).replace(/\.$/, '')}.evil.localhost:${server.port}`;
      await app.send(`do go http://${host}/long`); await until('page', async () => (await app.state()).tabs[0].title === '/long');
      const shown = await address(app); assert.doesNotMatch(shown, /paypal/); assert.match(shown, new RegExp(`evil\\.localhost:${server.port}`));
    }),
  ]);
});
