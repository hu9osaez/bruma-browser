import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { launch, temporary, until } from '../bench/app.mjs';
import { proxy } from '../bench/server.mjs';

const news = 'http://news.test/', chat = 'http://chat.test/';
const article = '<title>Front Page</title><article><h1>Front Page</h1>' +
  '<p>The report gives readers the details about the events in town, including the meeting and its many speakers.</p>'.repeat(16) + '</article>';

async function withApp(body) {
  const profile = temporary('zoom');
  const web = await proxy((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end(article));
  let app;
  try {
    app = await launch({ language: 'en', profile, proxy: web.port }, news);
    await app.loaded(news);
    await body(app, profile);
  } finally {
    await app?.kill();
    web.close();
  }
}

const press = (app, name) => app.send(`texts press ${name}`);
const show = async app => {
  const { windows } = await app.send('texts');
  const address = windows.find(texts => texts.includes('Page Zoom'));
  const panel = windows.find(texts => texts.includes('Zoom In') && texts.includes('Zoom Out'));
  return {
    sign: address?.find(text => text === '+' || text === '−') ?? null,
    level: panel?.find(text => /^\d+(\.\d+)?%$/.test(text)) ?? null,
    zoom: (await app.state()).zoom,
  };
};

test('address zoom follows existing commands, keeps its panel through 100%, and closes on a page change', () => withApp(async app => {
  assert.deepEqual(await show(app), { sign: null, level: null, zoom: 1 });
  await app.send('do zoom-in');
  assert.deepEqual(await show(app), { sign: '+', level: null, zoom: 1.1 });

  await press(app, 'Page Zoom');
  assert.deepEqual(await show(app), { sign: '+', level: '110%', zoom: 1.1 });
  await press(app, 'Actual Size');
  assert.deepEqual(await show(app), { sign: null, level: '100%', zoom: 1 });
  await press(app, 'Zoom Out');
  assert.deepEqual(await show(app), { sign: '−', level: '91%', zoom: 0.909 });
  await press(app, 'Zoom In');
  assert.deepEqual(await show(app), { sign: null, level: '100%', zoom: 1 });
  await app.send('key + command');
  assert.deepEqual(await show(app), { sign: '+', level: '110%', zoom: 1.1 });

  await app.send(`do new-tab ${chat}`);
  await app.loaded(chat);
  assert.deepEqual(await show(app), { sign: null, level: null, zoom: 1 });
  await assert.rejects(press(app, 'Zoom In'), /no such button/);
  await app.send('key - command');
  assert.deepEqual(await show(app), { sign: '−', level: null, zoom: 0.909 });
  await app.send('do select-tab 0');
  assert.deepEqual(await show(app), { sign: '+', level: null, zoom: 1.1 });
  await press(app, 'Page Zoom');
  await app.send(`do go ${chat}`);
  await app.loaded(chat);
  assert.deepEqual(await show(app), { sign: '−', level: null, zoom: 0.909 });
  await press(app, 'Page Zoom');
  await app.send('key 0 command');
  assert.deepEqual(await show(app), { sign: null, level: '100%', zoom: 1 });
}));

test('page zoom stays separate from Reader, internal pages and files without a site', () => withApp(async (app, profile) => {
  await app.send('do zoom-in');
  await press(app, 'Page Zoom');
  await until('an article', async () => (await app.state()).article);
  await app.send('do toggle-reader');
  await until('Reader', async () => (await app.state()).reading);
  assert.deepEqual(await show(app), { sign: null, level: null, zoom: 1.1 });
  await assert.rejects(press(app, 'Page Zoom'), /no such button/);
  await app.send('do zoom-in');
  await app.send('do toggle-reader');
  assert.deepEqual(await show(app), { sign: '+', level: null, zoom: 1.1 });

  await app.send('do new-tab');
  assert.equal((await show(app)).sign, null);
  await assert.rejects(press(app, 'Page Zoom'), /no such button/);
  const file = path.join(profile, 'page.html');
  fs.writeFileSync(file, '<title>Local page</title><p>Local page</p>');
  const url = pathToFileURL(file).href;
  await app.send(`do go ${url}`);
  await app.loaded(url);
  await app.send('do zoom-out');
  assert.deepEqual(await show(app), { sign: '−', level: null, zoom: 0.909 });
  await press(app, 'Page Zoom');
  await press(app, 'Actual Size');
  assert.deepEqual(await show(app), { sign: null, level: '100%', zoom: 1 });
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))).zoom, { 'news.test': 1.1 });
}));
