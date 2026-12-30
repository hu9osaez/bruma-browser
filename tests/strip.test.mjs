import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until, usage } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';
import { order } from './shared.mjs';

let web;
before(async () => {
  web = await listen((q, s) => {
    if (q.url === '/pin.svg') return s.writeHead(200, { 'content-type': 'image/svg+xml' }).end('<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="lime"/></svg>');
    const name = q.url.slice(1), icon = name === 'pin' ? '<link rel="icon" href="/pin.svg">' : '';
    s.writeHead(200, { 'content-type': 'text/html' }).end(`<!doctype html><title>${name}</title>${icon}${name}`);
  });
});
after(() => web.close());
const at = p => `http://localhost:${web.port}/${p}`;
const open = async (app, ...pages) => { for (const p of pages) { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); } };

const shows = (app, wanted) => until(wanted, async () => await order(app) === wanted, 10_000).catch(async () => assert.equal(await order(app), wanted));
const find = async (app, name) => {
  const { tabs, strip } = await app.state(), one = strip.items.find(i => i.text === name || tabs[i.tab]?.title === name);
  return one && { ...one, middle: one.x + one.width / 2, end: one.x + one.width };
};
const mouse = (app, what, x, y = 18) => app.send(`mouse ${what} ${x} ${y}`);
const click = async (app, x, y) => { await mouse(app, 'down', x, y); await mouse(app, 'up', x, y); };
const take = async (app, name, x) => {
  const { middle } = await find(app, name); await mouse(app, 'down', middle);
  for (let i = 1; i <= 5; i++) await mouse(app, 'drag', middle + (x - middle) * i / 5);
  await until('a drag', async () => (await app.state()).strip.dragging);
};
const drag = async (app, name, x) => { await take(app, name, x); await mouse(app, 'up', x); };
const group = async (app, name, ...indexes) => {
  await app.send(`do group-tab ${indexes[0]}`); const id = (await app.state()).tabs[indexes[0]].group; await app.send(`do name-group ${id} ${name}`);
  for (const i of indexes.slice(1)) await app.send(`do join-group ${i} ${id}`);
};

test('pinning from the tab menu keeps the front tab and survives a restart', async () => {
  const profile = temporary('profile'); let app = await launch({ profile }, at('a'));
  const menu = async (name, title) => {
    const item = await find(app, name);
    return app.send(`menu ${item.middle} ${item.y + item.height / 2}${title ? ` ${title}` : ''}`);
  };
  try {
    await app.loaded(at('a')); await open(app, 'b', 'c'); await group(app, 'x', 1);
    await menu('b', 'Fijar pestaña'); await shows(app, 'b a c*');
    assert.deepEqual((await app.state()).groups, []);
    const top = await find(app, 'b'), normal = await find(app, 'a');
    assert.ok(top.x < normal.x && top.width < normal.width);
    assert.ok((await menu('b')).menu.includes('Desfijar pestaña'));
    assert.ok(!(await menu('b')).menu.includes('Agregar a un grupo nuevo'));
    await drag(app, 'c', top.middle); await shows(app, 'b c* a');
    assert.ok((await menu('c')).menu.includes('Fijar pestaña'));

    await app.send('do toggle-column');
    const left = await find(app, 'b'), below = await find(app, 'a');
    assert.ok(left.y < below.y && left.height < below.height);
    await menu('c', 'Fijar pestaña'); await shows(app, 'b c* a');
    assert.equal((await find(app, 'c')).close, null);
    await app.send(`do new-private-tab ${at('private')}`); await app.loaded(at('private'));
    await menu('private', 'Fijar pestaña'); await shows(app, 'b c private* a');
    await app.send('do select-tab 1');
    await app.quit(); app = await launch({ profile }); await app.loaded(at('c'));
    await shows(app, 'b c* a');
    assert.ok((await menu('b')).menu.includes('Desfijar pestaña'));
    await menu('c', 'Desfijar pestaña'); await shows(app, 'b c* a');
    assert.equal((await find(app, 'c')).height, (await find(app, 'a')).height);
    assert.ok((await menu('c')).menu.includes('Fijar pestaña'));
    await menu('b', 'Cerrar pestaña'); await shows(app, 'c* a');
    await app.send('do reopen-tab'); await app.loaded(at('b')); await shows(app, 'b* c a');
    assert.ok((await menu('b')).menu.includes('Desfijar pestaña'));
  } finally { await app.kill(); }
});

test('the line of a group goes with it, as long as it was', async () => {
  const app = await launch({}, at('a'));
  try {
    await app.loaded(at('a')); await open(app, 'b', 'c', 'd'); await app.send('look light'); await group(app, 'x', 0, 1); await app.send(`do paint-group ${(await app.state()).groups[0].id} blue`); await sleep(300);
    const isBlue = async (x, y) => { const [r, , b, alpha] = (await app.send(`paint ${x} ${y}`)).paint; return alpha > 100 && b > r + 60; };
    const { middle, end } = await find(app, 'b'); let y; for (let at = 0; at < 36 && y === undefined; at += 0.5) if (await isBlue(middle, at)) y = at; assert.notEqual(y, undefined, 'the line');
    const edges = async () => { let first, last; for (let x = 0; x < end + 100; x += 2) if (await isBlue(x, y)) { first ??= x; last = x; } return { first, last }; };
    const was = await edges(), { middle: chip } = await find(app, 'x'); await take(app, 'x', chip + 40); await sleep(200); const is = await edges(); await app.send('key escape'); await mouse(app, 'up', chip);
    assert.ok(is.first > was.first + 20, `${was.first} to ${is.first}`); assert.ok(Math.abs(is.last - is.first - (was.last - was.first)) <= 4, JSON.stringify({ was, is }));
  } finally { await app.kill(); }
});

test('pinned tabs have a rounded outline and centered icon, and only inactive neighbors have dividers', async () => {
  const app = await launch({}, at('pin'));
  const pixel = async (x, y) => (await app.send(`paint ${x} ${y}`)).paint;
  try {
    await app.loaded(at('pin'));
    const pin = await find(app, 'pin');
    await app.send(`menu ${pin.middle} ${pin.y + pin.height / 2} Fijar pestaña`);
    await open(app, 'a', 'b', 'c');
    await until('green pinned favicon', async () => (await find(app, 'pin')).icon === '#00ff00');
    await mouse(app, 'leave', 0);
    for (const side of ['top', 'left']) {
      if (side === 'left') await app.send('do toggle-column');
      for (const appearance of ['light', 'dark']) {
        await app.send(`look ${appearance}`);
        await sleep(200);
        const [pin, a, b, last] = await Promise.all(['pin', 'a', 'b', 'c'].map(name => find(app, name)));
        const middle = one => one.y + one.height / 2;
        const name = `${side} ${appearance}`;
        assert.ok((await pixel(pin.middle, pin.y + 0.25))[3] > 20, `${name}: pinned top edge`);
        assert.equal((await pixel(pin.x + 0.25, pin.y + 0.25))[3], 0, `${name}: rounded outer corner`);
        const green = [];
        for (let dy = -9; dy <= 9; dy += 0.5) {
          const [r, g, b, alpha] = await pixel(pin.middle, middle(pin) + dy);
          if (g > r + 40 && g > b + 40 && alpha > 100) green.push(dy);
        }
        assert.ok(green.length > 20 && Math.abs((green[0] + green.at(-1) + 0.5) / 2) <= 0.25, `${name}: pinned icon range ${green[0]} to ${green.at(-1)}`);
        const hasDivider = async (before, after) => {
          const [x, y] = side === 'top' ? [(before.end + after.x) / 2, middle(before)] : [before.middle, (before.y + before.height + after.y) / 2];
          const gap = await Promise.all([-0.75, 0, 0.75].map(offset =>
            pixel(x + (side === 'top' ? offset : 0), y + (side === 'left' ? offset : 0))));
          return gap.some(color => color[3] > 20);
        };
        for (const [active, expected] of [[3, [true, false]], [2, [false, false]], [1, [false, true]], [0, [true, true]]]) {
          await app.send(`do select-tab ${active}`);
          await sleep(200);
          assert.deepEqual([await hasDivider(a, b), await hasDivider(b, last)], expected, `${name}: dividers with tab ${active} active`);
        }
        const after = side === 'top' ? [last.end + 1.5, middle(last)] : [last.middle, last.y + last.height + 1];
        assert.equal((await pixel(...after))[3], 0, `${name}: no divider after the last tab`);
      }
    }
    const pinnedPixel = async () => {
      const pin = await find(app, 'pin');
      return pixel(pin.middle, pin.y + pin.height / 2);
    };
    await app.send('do select-tab 0');
    const awake = await until('the awake icon is green', async () => {
      const color = await pinnedPixel();
      return color[1] > 240 && color;
    });
    await app.send('do select-tab 3');
    await app.send('do sleep-tab 0');
    await until('the pinned tab is asleep', async () => (await app.state()).tabs[0].asleep);
    await app.send('do select-tab 0');
    assert.equal((await app.state()).tabs[0].asleep, true);
    await until('the selected dormant icon is still green, but dimmer', async () => {
      const [r, g, b] = await pinnedPixel();
      return g < awake[1] - 20 && g > Math.max(r, b) + 40;
    }, 3000);
  } finally { await app.kill(); }
});

test('The strip', { concurrency: 4 }, async t => {
  const check = (name, body, config = {}) => t.test(name, async () => { const app = await launch(config, at('a')); try { await app.loaded(at('a')); await body(app); } finally { await app.kill(); } });
  await Promise.all([
    check('closing some tabs one after the other needs no movement of the pointer', async app => {
      const arrive = () => sleep(300); // They move for 0.15 s.
      await open(app, 'b', 'c', 'd', 'e', 'f', 'g', 'h'); await arrive(); const { width, middle } = await find(app, 'b'); await mouse(app, 'move', middle); const { close } = await find(app, 'b'), x = close.x + close.width / 2;
      for (const left of ['a c d e f g h*', 'a d e f g h*', 'a e f g h*']) { await click(app, x, close.y + close.height / 2); await shows(app, left); await arrive(); assert.equal((await find(app, 'a')).width, width); }
      await mouse(app, 'leave', 0); await arrive(); assert.ok((await find(app, 'a')).width > width);
      const last = await find(app, 'h'); await mouse(app, 'move', last.middle); const end = (await find(app, 'h')).close; await click(app, end.x + end.width / 2, end.y + end.height / 2); await shows(app, 'a e f g*'); assert.equal((await find(app, 'a')).width, 220);
    }),
    check('a tab closed in the column leaves nothing behind for the row', async app => {
      await open(app, 'b', 'c'); await app.send('do toggle-column'); const { x, width, y, height } = await find(app, 'b'); await mouse(app, 'move', x + width / 2, y + height / 2);
      const { close } = await find(app, 'b'); await click(app, close.x + close.width / 2, close.y + close.height / 2); await shows(app, 'a c*'); await app.send('do toggle-column'); assert.equal((await find(app, 'a')).width, 220);
    }),
    check('a click selects a tab, and the buttons close one and open one', async app => {
      await open(app, 'b', 'c'); await click(app, (await find(app, 'a')).middle); await shows(app, 'a* b c');
      assert.equal((await find(app, 'c')).close, null); const { close } = await find(app, 'a'); await click(app, close.x + close.width / 2, close.y + close.height / 2); await shows(app, 'b* c');
      await mouse(app, 'middle', (await find(app, 'c')).middle); await shows(app, 'b*');
      const { plus } = (await app.state()).strip; await click(app, plus.x + 5); await until('a new tab', async () => (await app.state()).tabs.length === 2); assert.equal((await app.state()).active, 1);
    }),
    check('the tab under the pointer shows its close button', async app => {
      await open(app, 'b', 'c'); await mouse(app, 'move', (await find(app, 'a')).middle); assert.ok((await find(app, 'a')).close); assert.equal((await find(app, 'b')).close, null);
    }),
    check('a tab goes where a person takes it, and Escape leaves it where it was', async app => {
      await open(app, 'b', 'c'); await drag(app, 'a', (await find(app, 'c')).middle + 20); await shows(app, 'b c a*');
      await drag(app, 'a', 0); await shows(app, 'a* b c');
      await take(app, 'a', (await find(app, 'c')).middle + 20); await app.send('key escape'); assert.equal((await app.state()).strip.dragging, false); await mouse(app, 'up', 600); await sleep(200); await shows(app, 'a* b c');
    }),
    check('a tab enters a group and leaves it, and a group moves whole', async app => {
      await open(app, 'b', 'c', 'd'); await group(app, 'x', 1, 2); await shows(app, 'a x(b c) d*');
      await drag(app, 'd', (await find(app, 'c')).middle); await shows(app, 'a x(b d* c)');
      await drag(app, 'd', (await find(app, 'c')).end + 40); await shows(app, 'a x(b c) d*');
      await drag(app, 'a', (await find(app, 'b')).x - 30); await shows(app, 'x(a* b c) d');
      await drag(app, 'x', (await find(app, 'd')).end); await shows(app, 'd x(a* b c)');
    }),
    check('a group never lands inside another', async app => {
      await open(app, 'b', 'c', 'd', 'e'); await group(app, 'x', 0, 1); await group(app, 'y', 2, 3, 4); await shows(app, 'x(a b) y(c d e*)');
      // Over the first tab of the other one, and then past the half of it.
      await drag(app, 'x', 300); await shows(app, 'x(a b) y(c d e*)'); await drag(app, 'x', 500); await shows(app, 'y(c d e*) x(a b)');
    }),
    check('a click on a chip hides the tabs of the group and says how many there are', async app => {
      await open(app, 'b', 'c'); await group(app, 'x', 0, 1); const chip = await find(app, 'x'); await click(app, chip.middle); await shows(app, 'x[a b] c*');
      assert.equal(await find(app, 'a'), undefined); await click(app, (await find(app, 'x · 2')).middle); await shows(app, 'x(a b) c*');
    }),
    check('the menus do what they say, and a new group asks for its name', async app => {
      await open(app, 'b', 'c'); const menu = async (name, title = '') => app.send(`menu ${(await find(app, name)).middle} 18 ${title}`.trim());
      assert.deepEqual((await menu('b')).menu, ['Nueva pestaña privada', 'Fijar pestaña', 'Agregar a un grupo nuevo', 'Duplicar pestaña', 'Silenciar pestaña', 'Silenciar localhost', 'Detener sonido y video', 'Cerrar pestaña']); await menu('b', 'Agregar a un grupo nuevo'); await until('the name', async () => (await app.state()).strip.editing === '');
      const { id } = (await app.state()).groups[0]; await app.send(`do name-group ${id} x`); await menu('a', 'x'); await shows(app, 'x(b a) c*');
      await menu('a', 'Quitar del grupo'); await shows(app, 'x(b) a c*'); await menu('x', 'Ocultar pestañas'); await shows(app, 'x[b] a c*'); await menu('x · 1', 'Desagrupar'); await shows(app, 'b a c*');
      await group(app, 'y', 0, 1); await menu('y', 'Cerrar grupo'); await shows(app, 'c*'); await assert.rejects(menu('c', 'Desagrupar'), /no such item/);
    }),
    check('with many tabs the one in front is in sight, and so is the button for another', async app => {
      for (let i = 0; i < 29; i++) await app.send('do new-tab');
      const seen = async index => { await app.send(`do select-tab ${index}`); const { strip } = await app.state(), one = strip.items.find(i => i.tab === index); assert.ok(one.x >= 0 && one.x + one.width <= strip.seen, `tab ${index} at ${one.x}`); assert.ok(one.close); return strip; };
      for (const index of [29, 0, 15, 14, 28]) await seen(index);
      const { plus, seen: end } = await seen(0); assert.ok(plus.x >= end && plus.x + plus.width < 1280);
      // At the edge a drag scrolls, and goes on without more movement.
      await mouse(app, 'down', 40); await mouse(app, 'drag', 60); await mouse(app, 'drag', end - 5); const first = async () => (await app.state()).strip.items[0].x; await until('some scroll', async () => await first() < -300); await mouse(app, 'up', end - 5); await until('its place', async () => (await app.state()).active > 14);
    }, { memory: { idle_ms: 600_000 } }),
    check('a column at the side does the same as the row', async app => {
      await app.send('do toggle-column'); assert.equal((await app.state()).side, 'left'); await open(app, 'b', 'c'); await group(app, 'x', 0, 1);
      const place = async name => { const one = await find(app, name); return { x: one.x + one.width / 2, y: one.y + one.height / 2 }; };
      const go = async (name, to, by = 0) => { const a = await place(name), b = await place(to); await mouse(app, 'down', a.x, a.y); for (const part of [0.3, 0.7, 1]) await mouse(app, 'drag', a.x, a.y + (b.y + by - a.y) * part); await mouse(app, 'up', a.x, b.y + by); };
      const b = await place('b'); await click(app, b.x, b.y); await shows(app, 'x(a b*) c'); await go('c', 'b', 4); await shows(app, 'x(a c* b)'); await go('c', 'b', 3); await shows(app, 'x(a b c*)'); await go('c', 'c', 15); await shows(app, 'x(a b) c*');
      await go('x', 'c', 10); await shows(app, 'c* x(a b)'); const chip = await place('x'); await click(app, chip.x, chip.y); await shows(app, 'c* x[a b]');
      const { plus } = (await app.state()).strip; await click(app, plus.x + plus.width / 2, plus.y + 5); await until('a new tab', async () => (await app.state()).tabs.length === 4);
      assert.deepEqual((await app.send('menu 50 700')).menu, ['Nueva pestaña', 'Nueva pestaña privada', 'Pestañas al costado']); await app.send('menu 50 700 Pestañas al costado'); assert.equal((await app.state()).side, 'top');
    }),
    check('the page has the size that is left in both ways, and never loads again', async app => {
      const size = async () => (await app.js('innerWidth + " " + innerHeight')).split(' ').map(Number), is = (what, check) => until(what, async () => check(await size()), 10_000).catch(async () => assert.fail(`${what}: ${await size()}`));
      await app.js('window.mark = 1; 0'); const [width, height] = await size(); await app.send('do toggle-column'); await is('room for a column', ([w, h]) => w === width - 220 && h > height);
      for (const [what, x] of [['down', 217], ['drag', 250], ['drag', 300], ['up', 300]]) await mouse(app, what, x, 400); await is('a wider column', ([w]) => w === width - 300);
      for (const [x, wanted] of [[20, 140], [900, 400]]) { const edge = width - (await size())[0] - 3; await mouse(app, 'down', edge, 400); await mouse(app, 'drag', x, 400); await mouse(app, 'up', x, 400); await is(`a column of ${wanted}`, ([w]) => w === width - wanted); }
      await app.send('do find'); await is('the bar over the page', ([w, h]) => w === width - 400 && h < height + 36); await app.send('do toggle-column'); await is('all the width', ([w]) => w === width); assert.equal(await app.js('String(window.mark)'), '1');
    }),
    t.test('the column is there the next time, as wide as it was', async () => {
      const profile = temporary('profile'); let app = await launch({ profile }, at('a'));
      try {
        await app.loaded(at('a')); const width = +await app.js('innerWidth'); await app.send('do toggle-column'); for (const [what, x] of [['down', 217], ['drag', 260], ['up', 260]]) await mouse(app, what, x, 400);
        await until('260', async () => +await app.js('innerWidth') === width - 260);
        await until('the release', () => JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))).tabs.width === 260); await app.quit(); app = await launch({ profile }); await app.loaded(at('a')); assert.equal((await app.state()).side, 'left'); assert.equal(+await app.js('innerWidth'), width - 260);
      } finally { await app.kill(); }
    }),
    t.test('the column keeps its width while the tabs are at the top', async () => {
      const profile = temporary('profile'), saved = () => JSON.parse(fs.readFileSync(path.join(profile, 'settings.json'))).tabs; let app = await launch({ profile }, at('a'));
      try {
        await app.loaded(at('a')); const width = +await app.js('innerWidth'); await app.send('do toggle-column'); for (const [what, x] of [['down', 217], ['drag', 260], ['up', 260]]) await mouse(app, what, x, 400);
        await until('the release', () => saved().width === 260); await app.send('do toggle-column'); assert.deepEqual(saved(), { side: 'top', width: 260, sleep_after: 300 }); await app.quit();
        app = await launch({ profile }); await app.loaded(at('a')); await app.send('do toggle-column'); await until('260', async () => +await app.js('innerWidth') === width - 260);
      } finally { await app.kill(); }
    }),
    check('a person sees the front tab, the color of a group and the other tabs without a shape', async app => {
      await open(app, 'b', 'c'); await group(app, 'x', 0); const color = async (name, x, y) => (await app.send(`paint ${x + (await find(app, name)).x} ${y}`)).paint; await app.send('look light'); await sleep(300);
      const same = (one, other) => one.every((part, i) => Math.abs(part - other[i]) < 3), is = async (what, name, x, y, wanted) => { const got = await color(name, x, y); assert.ok(same(got, wanted), `${what}: ${got}`); };
      await is('a group is blue', 'x', 10, 12, [63, 95, 134, 255]); await is('the front tab is a light sheet', 'c', 20, 7, [247, 248, 248, 255]); await is('another tab has no shape', 'b', 20, 7, [0, 0, 0, 0]);
      const { middle } = await find(app, 'b'); await mouse(app, 'move', middle); await is('and it has one under the mouse', 'b', 20, 7, [0, 0, 0, 13]); await mouse(app, 'leave', middle); await is('until it leaves', 'b', 20, 7, [0, 0, 0, 0]);
      const letters = async name => { const one = await find(app, name); let all = 0; for (let x = 9; x < 20; x += 0.5) all += (await app.send(`paint ${one.x + x} 19`)).paint[3] > 60; return all; }; assert.ok(await letters('b') > 0, 'the title is there');
      const soft = [148, 177, 220, 255]; await app.send('look dark'); await until('a softer blue in the dark', async () => same(await color('x', 10, 12), soft), 10_000); await app.send('do toggle-column'); await sleep(300); const { strip } = await app.state(), chip = strip.items.find(i => i.text === 'x');
      assert.ok(same((await app.send(`paint ${chip.x + 10} ${chip.y + 2}`)).paint, soft), 'the same group in the column');
    }),
    check('the squares beside the tabs do not move while nobody sees the window', async app => {
      await app.send('hide-app'); await until('they stop', async () => (await app.state()).strip.gridMoves === false, 10_000);
    }),
    ...['top', 'left'].map(side => check(`nothing runs while nobody does anything, with the tabs at the ${side}`, async app => {
      await open(app, 'b', 'c'); await group(app, 'x', 0, 1); await drag(app, 'c', 0); await shows(app, 'c* x(a b)'); if (side === 'left') await app.send('do toggle-column'); assert.equal((await app.state()).side, side); await sleep(2500);
      const spent = async () => usage(app.pid).procs.find(p => p.pid === app.pid); await sleep(300); const painted = async () => (await app.state()).strip.painted, pictures = await painted(), one = await spent(); await sleep(3000); const other = await spent(); assert.ok(other, 'the app runs'); assert.equal(await painted(), pictures, 'nothing new to paint');
      assert.ok(other.cpu_s - one.cpu_s < 0.02, `${other.cpu_s - one.cpu_s} s in 3 s`);
    })),
  ]);
});
