// What a person can observe of the groups of tabs, in the real app.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { launch, sleep, temporary, until } from '../bench/app.mjs';
import { listen } from '../bench/server.mjs';

let web;
before(async () => { web = await listen((q, s) => s.writeHead(200, { 'content-type': 'text/html' }).end(`<!doctype html><title>${q.url.slice(1)}</title><body><a id=link target=_blank style="display:block;width:99px;height:50px" href="/linked">link</a>`)); });
after(() => web.close());
const at = p => `http://localhost:${web.port}/${p}`;
const open = async (app, ...pages) => { for (const p of pages) { await app.send(`do new-tab ${at(p)}`); await app.loaded(at(p)); } };

/** Titles in order: `name(…)` is a group and `name[…]` a collapsed one. A star for the tab in front, a tilde for the ones asleep. */
const strip = async app => {
  const { tabs, groups, active } = await app.state(), out = [];
  for (const [i, t] of tabs.entries()) {
    const group = groups.find(g => g.id === t.group), text = `${t.asleep ? '~' : ''}${t.title}${i === active ? '*' : ''}`, starts = group && tabs[i - 1]?.group !== t.group, ends = group && tabs[i + 1]?.group !== t.group;
    out.push(`${starts ? group.name + (group.collapsed ? '[' : '(') : ''}${text}${ends ? group.collapsed ? ']' : ')' : ''}`);
  }
  return out.join(' ');
};
const shows = (app, wanted) => until(wanted, async () => await strip(app) === wanted, 10_000).catch(async () => assert.equal(await strip(app), wanted));
const group = async (app, index) => (await app.state()).tabs[index].group;

test('Groups', { concurrency: 4 }, async t => {
  const check = (name, body, config = {}) => t.test(name, async () => {
    const apps = [], start = async () => { apps.push(await launch(config, at('a'))); return apps.at(-1); };
    try { const app = await start(); await app.loaded(at('a')); await body(app); } finally { await Promise.all(apps.map(app => app.kill())); }
  });
  await Promise.all([
    check('tabs join a group, move in it and leave it', async app => {
      await open(app, 'b', 'c', 'd'); await app.send('do group-tab 1'); const id = await group(app, 1); await app.send(`do name-group ${id} Mi viaje`);
      await app.send(`do join-group 3 ${id}`); await shows(app, 'a Mi viaje(b d*) c');
      await app.send(`do move-tab 0 3 ${id}`); await shows(app, 'Mi viaje(b d* a) c');
      await assert.rejects(app.send('do move-tab 3 1'), /does not go there/); await app.send('do leave-group 0'); await shows(app, 'Mi viaje(d* a) b c');
      await app.send(`do paint-group ${id} pink`); assert.equal((await app.state()).groups[0].color, 'pink');
      await app.send(`do move-group ${id} 4`); await shows(app, 'b c Mi viaje(d* a)'); await app.send(`do ungroup ${id}`); await shows(app, 'b c d* a');
    }),
    check('a link opens in the group of its page, and a new tab does not', async app => {
      await open(app, 'b'); await app.send('do group-tab 0'); await app.send('do select-tab 0'); await app.click('#link'); await app.loaded(at('linked')); await shows(app, '(a linked*) b');
      await open(app, 'c'); await shows(app, '(a linked) b c*'); await app.send(`do new-tab-in-group ${await group(app, 0)}`); assert.equal((await app.state()).tabs[2].group, await group(app, 0)); assert.equal((await app.state()).active, 2);
    }),
    check('a collapsed group gives its place to another tab, and opens when somebody goes to one of its tabs', async app => {
      await open(app, 'b', 'c'); await app.send('do group-tab 2'); const id = await group(app, 2); await app.send(`do toggle-group ${id}`); await shows(app, 'a b* [c]');
      await app.send('do next-tab'); await shows(app, 'a* b [c]'); await app.send('do previous-tab'); await shows(app, 'a b* [c]'); await app.send('do select-tab 2'); await shows(app, 'a b (c*)');
      await app.send(`do join-group 0 ${id}`); await app.send(`do join-group 0 ${id}`); await app.send(`do toggle-group ${id}`); await until('new tab', async () => (await app.state()).tabs.length === 4); assert.equal((await app.state()).active, 3);
    }),
    check('a closed group comes back whole', async app => {
      await open(app, 'b', 'c'); await app.send('do group-tab 1'); const id = await group(app, 1); await app.send(`do name-group ${id} x`); await app.send(`do join-group 2 ${id}`); await shows(app, 'a x(b c*)');
      await app.send(`do close-group ${id}`); await shows(app, 'a*'); await app.send('do reopen-tab'); await app.send('do reopen-tab'); await until('both', async () => /^a x\(\S+ \S+\)$/.test(await strip(app))); assert.match(await strip(app), /b/); assert.match(await strip(app), /c/);
    }),
    check('closing the group that has every tab leaves an empty one', async app => {
      await open(app, 'b'); await app.send('do group-tab 0'); const id = await group(app, 0); await app.send(`do join-group 1 ${id}`); await shows(app, '(a b*)'); await app.send(`do close-group ${id}`);
      await until('an empty tab', async () => { const { tabs, groups } = await app.state(); return tabs.length === 1 && !tabs[0].url && !groups.length; }); await app.send('do reopen-tab'); await until('one back', async () => (await app.state()).tabs.length === 2);
    }),
    check('the tabs of a collapsed group sleep even when there is room for them', async app => {
      await open(app, 'b', 'c'); await app.send('do group-tab 0'); await app.send(`do toggle-group ${await group(app, 0)}`); await shows(app, '[~a] b c*'); await sleep(900); await shows(app, '[~a] b c*');
    }, { memory: { awake: 10, idle_ms: 400 } }),
    t.test('groups come back the next time', async () => {
      const profile = temporary('profile'); let app = await launch({ profile }, at('a'));
      try {
        await app.loaded(at('a')); await open(app, 'b', 'c'); await app.send('do group-tab 0'); const id = await group(app, 0); await app.send(`do name-group ${id} «Ñ» 1`); await app.send(`do paint-group ${id} cyan`); await app.send(`do toggle-group ${id}`); await shows(app, '«Ñ» 1[a] b c*');
        await app.quit(); app = await launch({ profile }); await shows(app, '«Ñ» 1[~a] ~b c*'); assert.equal((await app.state()).groups[0].color, 'cyan');
      } finally { await app.kill(); }
    }),
    t.test('a hidden group stays hidden the next time, with an empty tab in front', async () => {
      const profile = temporary('profile'); let app = await launch({ profile }, at('a'));
      try {
        await app.loaded(at('a')); await open(app, 'b'); await app.send('do group-tab 0'); const id = await group(app, 0); await app.send(`do join-group 1 ${id}`); await app.send(`do name-group ${id} x`); await app.send(`do toggle-group ${id}`);
        const hidden = async () => { const { tabs, groups, active } = await app.state(); return tabs.length === 3 && active === 2 && !tabs[2].url && groups[0].collapsed; };
        await until('an empty tab', hidden); await app.quit(); app = await launch({ profile }); await until('the same', hidden, 10_000);
      } finally { await app.kill(); }
    }),
  ]);
});
