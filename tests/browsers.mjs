// Made-up folders of other browsers, in a home folder that is only of the tests. The ones of the person are never read.
import fs from 'node:fs'; import path from 'node:path'; import { execFileSync } from 'node:child_process'; import { DatabaseSync } from 'node:sqlite';

const SUPPORT = 'Library/Application Support';
export const CHROME = `${SUPPORT}/Google/Chrome`, FIREFOX = `${SUPPORT}/Firefox`, SAFARI = 'Library/Safari';
const write = (file, text) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, text); return file; };

/** A page is `[name, url]`, and a folder is `[name, [...]]`. */
const chromium = nodes => nodes.map(([name, what]) => typeof what === 'string' ? { type: 'url', name, url: what } : { type: 'folder', name, children: chromium(what) });
/** `profiles` are `{ folder: { name, bar, other } }`. */
export function chrome(home, profiles, where = CHROME) {
  const root = path.join(home, where);
  for (const [folder, { bar = [], other = [] }] of Object.entries(profiles)) {
    const own = (name, nodes) => ({ type: 'folder', name, children: chromium(nodes) });
    write(path.join(root, folder, 'Bookmarks'), JSON.stringify({ version: 1, roots: { bookmark_bar: own('Bookmarks bar', bar), other: own('Other bookmarks', other), synced: own('Mobile', []) } }));
  }
  const names = Object.entries(profiles).map(([folder, { name }]) => [folder, { name, is_using_default_name: !name }]);
  write(path.join(root, 'Local State'), JSON.stringify({ profile: { info_cache: Object.fromEntries(names) } }));
  return root;
}

/** Returns the database, still open: what is new is only in its journal, as while Firefox runs. */
export function firefox(home, pages) {
  const root = path.join(home, FIREFOX), folder = path.join(root, 'Profiles/abc.default-release');
  write(path.join(root, 'profiles.ini'), '[Install0]\nDefault=Profiles/abc.default-release\n\n[Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/abc.default-release\n');
  fs.mkdirSync(folder, { recursive: true });
  const db = new DatabaseSync(path.join(folder, 'places.sqlite'));
  db.exec(`PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
    CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url LONGVARCHAR);
    CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title LONGVARCHAR, guid TEXT);
    INSERT INTO moz_bookmarks VALUES (1, 2, NULL, 0, 0, '', 'root________'), (2, 2, NULL, 1, 0, 'menu', 'menu________'), (3, 2, NULL, 1, 1, 'toolbar', 'toolbar_____'), (5, 2, NULL, 1, 3, 'unfiled', 'unfiled_____');`);
  pages.forEach(([name, url], i) => {
    db.prepare('INSERT INTO moz_places VALUES (?, ?)').run(i + 1, url);
    db.prepare('INSERT INTO moz_bookmarks VALUES (?, 1, ?, 3, ?, ?, ?)').run(i + 10, i + 1, i, name, `made-up-${i}`);
  });
  return db;
}

export function safari(home, pages) {
  const root = path.join(home, SAFARI);
  const leaf = ([name, url]) => ({ WebBookmarkType: 'WebBookmarkTypeLeaf', URLString: url, URIDictionary: { title: name } });
  const list = (Title, Children) => ({ WebBookmarkType: 'WebBookmarkTypeList', Title, Children });
  const file = write(path.join(root, 'Bookmarks.plist'), JSON.stringify(list('', [list('BookmarksBar', pages.map(leaf)), list('BookmarksMenu', [])])));
  execFileSync('/usr/bin/plutil', ['-convert', 'binary1', file]);
  return root;
}
