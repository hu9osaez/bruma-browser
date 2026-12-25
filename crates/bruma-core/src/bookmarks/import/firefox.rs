//! Firefox, which has its bookmarks in the same database as its history.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, Row};

use rust_i18n::t;

use super::{Found, Gathering, MOST, PHONE, Profile, TEXT, Table, add_folder};
use crate::bookmarks::file::Imported;

pub(super) const PROFILES: &str = "profiles.ini";
pub(super) const FILE: &str = "places.sqlite";
/// What is not in the file yet. Without it the last bookmarks are missing while Firefox is open.
pub(super) const LOG: &str = "places.sqlite-wal";

const PAGE: i64 = 1;
const FOLDER: i64 = 2;

/// The ones that `profiles.ini` names.
pub(super) fn profiles(file: &str) -> Vec<Profile> {
    let mut all = Vec::new();
    let sections = file.split("\n[").filter_map(|text| text.split_once(']'));
    for (section, text) in sections {
        let value = |name: &str| {
            let lines = text.lines().filter_map(|line| line.split_once('='));
            let mut own = lines.filter(|(key, _)| key.trim() == name);
            own.next().map(|(_, value)| value.trim())
        };
        let is_profile = section.trim_start_matches('[').starts_with("Profile");
        let Some(folder) = value("Path").filter(|_| is_profile) else {
            continue;
        };
        let is_relative = value("IsRelative") != Some("0");
        let goes_out = folder.split('/').any(|part| part == "..");
        if folder.is_empty() || goes_out || folder.starts_with('/') == is_relative {
            continue;
        }
        let name = value("Name").filter(|name| !name.is_empty());
        let is_own = |name: &str| name != "default" && !name.starts_with("default-");
        all.push(Profile {
            folder: folder.into(),
            name: name.map(String::from),
            is_usual: !name.is_some_and(is_own),
        });
    }
    all
}

/// `None` when it is not a database of Firefox. `file` has to be a copy, because SQLite writes next to it.
pub(super) fn read(file: &Path) -> Option<Imported> {
    read_file(file).ok().flatten()
}

fn read_file(file: &Path) -> rusqlite::Result<Option<Imported>> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(file, flags)?;
    db.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA temp_store = MEMORY;")?;
    // A view with the same name could take forever.
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN ('moz_bookmarks', 'moz_places')",
        [],
        |row| row.get(0),
    )?;
    if tables != 2 {
        return Ok(None);
    }
    let mut table = Table::new();
    let mut roots = HashMap::new();
    let (mut rows, mut text) = (0, 0);
    let mut query = db.prepare(
        "SELECT own.id, own.type, own.parent, own.guid, substr(own.title, 1, 500), place.url
         FROM moz_bookmarks AS own LEFT JOIN moz_places AS place
             ON place.id = own.fk AND length(place.url) <= 32768
         WHERE own.type IN (1, 2) ORDER BY own.parent, own.position LIMIT ?",
    )?;
    let mut found = query.query([MOST as i64])?;
    while let Some(row) = found.next()? {
        let (id, kind, parent): (i64, i64, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let (guid, name, url) = (word(row, 3)?, word(row, 4)?, word(row, 5)?);
        rows += 1;
        text += name.len() + url.len();
        if text > TEXT {
            rows = MOST;
            break;
        }
        match kind {
            // What Firefox makes on its own, like the pages that are visited the most.
            PAGE if url.starts_with("place:") => (),
            PAGE => table.add(parent, Found::Page { name, url }),
            FOLDER => {
                roots.entry(guid).or_insert(id);
                table.add(parent, Found::Folder { name, inside: id });
            }
            _ => (),
        }
    }
    let mut gathering = Gathering::new();
    // The labels are folders too, in a root that is not here.
    let [bar, mut other, rest, phone] = [
        "toolbar_____",
        "menu________",
        "unfiled_____",
        "mobile______",
    ]
    .map(|root| match roots.get(root) {
        Some(id) => gathering.gather(table.open(*id), |id| table.open(id)),
        None => Vec::new(),
    });
    other.extend(rest);
    add_folder(&mut other, &t!(PHONE), phone);
    let is_cut = gathering.all.is_cut || rows == MOST;
    Ok(Some(Imported {
        bar,
        other,
        is_cut,
        ..gathering.all
    }))
}

/// Whatever the column has, as text.
fn word(row: &Row, index: usize) -> rusqlite::Result<String> {
    let bytes = row.get_ref(index)?.as_bytes_or_null();
    let bytes = bytes.ok().flatten().unwrap_or_default();
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::super::tests::drawn;
    use super::*;

    /// The part of the tables of Firefox that matters here.
    const TABLES: &str = "
        CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url LONGVARCHAR);
        CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title LONGVARCHAR, guid TEXT);
        INSERT INTO moz_bookmarks VALUES
            (1, 2, NULL, 0, 0, '', 'root________'), (2, 2, NULL, 1, 0, 'menu', 'menu________'),
            (3, 2, NULL, 1, 1, 'toolbar', 'toolbar_____'), (4, 2, NULL, 1, 2, 'tags', 'tags________'),
            (5, 2, NULL, 1, 3, 'unfiled', 'unfiled_____'), (6, 2, NULL, 1, 4, 'mobile', 'mobile______');";

    fn with_db<T>(name: &str, sql: &str, then: impl FnOnce(&Path) -> T) -> T {
        let folder: PathBuf =
            std::env::temp_dir().join(format!("bruma-firefox-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(FILE);
        let db = Connection::open(&file).unwrap();
        db.execute_batch(sql).unwrap();
        drop(db);
        let done = then(&file);
        fs::remove_dir_all(&folder).unwrap();
        done
    }

    #[test]
    fn reads_the_folders_in_their_order_and_no_labels() {
        let sql = format!(
            "{TABLES}
            INSERT INTO moz_places VALUES (1, 'https://a.test/'), (2, 'https://b.test/'), (3, 'place:sort=8'), (4, 'about:config');
            INSERT INTO moz_bookmarks VALUES
                (10, 1, 2, 3, 1, 'second', 'x1'), (11, 1, 1, 3, 0, 'first', 'x2'), (12, 1, 3, 3, 2, 'most visited', 'x3'),
                (13, 3, NULL, 3, 3, NULL, 'x4'), (14, 2, NULL, 2, 0, 'f', 'x5'), (15, 1, 1, 14, 0, NULL, 'x6'),
                (16, 2, NULL, 4, 0, 'label', 'x7'), (17, 1, 1, 16, 0, NULL, 'x8'), (18, 1, 4, 5, 0, 'about', 'x9'),
                (19, 1, 2, 5, 1, 'rest', 'x10'), (20, 1, 2, 6, 0, 'phone', 'x11');"
        );
        let read = with_db("order", &sql, |file| read(file).unwrap());
        assert_eq!(
            drawn(&read.bar),
            "first <https://a.test/>, second <https://b.test/>"
        );
        assert_eq!(
            drawn(&read.other),
            "f [ <https://a.test/>], rest <https://b.test/>, Marcadores del teléfono [phone <https://b.test/>]"
        );
        assert_eq!((read.pages, read.skipped, read.is_cut), (5, 1, false));
    }

    #[test]
    fn strange_tables_have_an_end() {
        let circle = format!(
            "{TABLES}
            INSERT INTO moz_places VALUES (1, x'ff00');
            INSERT INTO moz_bookmarks VALUES (10, 2, NULL, 3, 0, 'f', 'x1'), (11, 2, NULL, 10, 0, 'g', 'x2'),
                (3, 1, 1, 3, 0, x'fe', 'x3') ON CONFLICT DO NOTHING;
            UPDATE moz_bookmarks SET parent = 11 WHERE id = 3;"
        );
        let read_one = |name, sql: &str| with_db(name, sql, read);
        assert_eq!(read_one("circle", &circle).unwrap().pages, 0);
        let views = "CREATE VIEW moz_places AS SELECT 1 AS id, 'https://a.test/' AS url;
            CREATE VIEW moz_bookmarks AS WITH RECURSIVE n(id) AS (SELECT 1 UNION ALL SELECT id + 1 FROM n) SELECT id FROM n;";
        assert_eq!(read_one("views", views), None);
        assert_eq!(read_one("empty", ""), None);
        let many = format!(
            "{TABLES}
            INSERT INTO moz_places VALUES (1, 'https://a.test/' || hex(zeroblob(16000)));
            WITH RECURSIVE n(id) AS (SELECT 10 UNION ALL SELECT id + 1 FROM n WHERE id < 150000)
                INSERT INTO moz_bookmarks SELECT id, 1, 1, 3, id, 'a', 'x' FROM n;"
        );
        let many = read_one("many", &many).unwrap();
        assert!(many.is_cut);
        assert!(many.pages > 100 && many.pages * 32_000 <= TEXT);
    }

    #[test]
    fn a_file_that_is_no_database_is_not_read() {
        let file = std::env::temp_dir().join(format!("bruma-no-db-{}", std::process::id()));
        fs::write(&file, "SQLite format 3\0 but no more").unwrap();
        assert_eq!(read(&file), None);
        fs::remove_file(&file).unwrap();
        assert_eq!(read(&file), None);
        assert!(!file.exists());
    }

    #[test]
    fn finds_the_profiles_of_the_list() {
        let list = "[Install4F96D1932A9F858E]\r\nDefault=Profiles/a.default-release\r\nLocked=1\r\n\r\n[Profile1]\r\nName=Trabajo\r\nIsRelative=1\r\nPath=Profiles/b.Trabajo\r\n\r\n[Profile0]\r\nName=default-release\r\nIsRelative=1\r\nPath=Profiles/a.default-release\r\n\r\n[Profile2]\r\nName=Lejos\r\nIsRelative=0\r\nPath=/Volumes/b/c\r\n\r\n[Profile3]\r\nName=x\r\nIsRelative=1\r\nPath=../../x\r\n\r\n[Profile4]\r\nName=y\r\nIsRelative=1\r\nPath=/etc\r\n\r\n[General]\r\nStartWithLastProfile=1\r\nVersion=2\r\n";
        let profile = |folder: &str, name: &str, is_usual| Profile {
            folder: folder.into(),
            name: Some(name.into()),
            is_usual,
        };
        assert_eq!(
            profiles(list),
            [
                profile("Profiles/b.Trabajo", "Trabajo", false),
                profile("Profiles/a.default-release", "default-release", true),
                profile("/Volumes/b/c", "Lejos", false),
            ]
        );
        assert_eq!(profiles("[Profile0]\nName=a\n[Profile1"), []);
    }
}
