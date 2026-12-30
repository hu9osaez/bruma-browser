// What more than one suite needs.
import fs from 'node:fs'; import path from 'node:path'; import { launch, temporary } from '../bench/app.mjs';

export const files = folder => fs.readdirSync(folder, { recursive: true, withFileTypes: true }).filter(f => f.isFile()).map(f => path.join(f.parentPath, f.name));
/** The files that have `text`, also as UTF-16 or inside of base64. */
export const holding = (folder, text) => files(folder).filter(f => {
  const raw = fs.readFileSync(f), inside = (raw.toString('latin1').match(/[A-Za-z0-9+/]{16,}=*/g) ?? []).map(s => Buffer.from(s, 'base64'));
  return [raw, ...inside].some(b => b.includes(text) || b.includes(Buffer.from(text, 'utf16le')));
});

/** Each check gets a profile of its own, and `start`, which opens Bruma with it as many times as it needs. */
export const checks = t => (name, body, config = {}) => t.test(name, async () => {
  const profile = temporary('profile'), apps = []; const start = async (...urls) => { apps.push(await launch({ profile, ...config }, ...urls)); return apps.at(-1); };
  try { await body(start, profile); } finally { await Promise.all(apps.map(app => app.kill())); }
});

/** Titles in order: `name(…)` is a group and `name[…]` a collapsed one. A star for the tab in front, and `asleep` before the ones that sleep. */
export const order = async (app, asleep = '') => {
  const { tabs, groups, active } = await app.state();
  return tabs.map((t, i) => {
    const group = groups.find(g => g.id === t.group), starts = group && tabs[i - 1]?.group !== t.group, ends = group && tabs[i + 1]?.group !== t.group;
    return `${starts ? group.name + (group.collapsed ? '[' : '(') : ''}${t.asleep ? asleep : ''}${t.title}${i === active ? '*' : ''}${ends ? group.collapsed ? ']' : ')' : ''}`;
  }).join(' ');
};
