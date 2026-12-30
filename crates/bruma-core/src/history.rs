//! The pages that were visited, in a database: one row per address.
//!
//! Nobody has to know when it fails: a visit that cannot be written is lost, and a search that cannot be made finds nothing.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs::{self, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use memchr::memmem::Finder;
use objc2_foundation::{NSString, NSStringCompareOptions};
use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::{
    Connection, ErrorCode, InterruptHandle, OpenFlags, OptionalExtension, Row, ToSql, params,
    params_from_iter,
};

use crate::address::without_password;
use crate::disk::OWNER_ONLY;
use crate::lasting::Lasting;
use crate::search::Engine;

const LONGEST_WAIT: Duration = Duration::from_millis(100);
const FILE: &str = "history.db";
/// Where a file that cannot be read goes, in case somebody can save something of it.
const BROKEN: &str = "history.broken";
/// Next to the file, and SQLite gives them its permissions.
const COMPANIONS: [&str; 2] = ["history.db-wal", "history.db-shm"];

/// Longer addresses hold data and not a place, and a page can make as many as it wants.
const LONGEST_ADDRESS: usize = 4096;
const LONGEST_TITLE: usize = 500;
/// How many pages stay, the newest ones. A page can make a new address as often as it wants.
const MOST_PAGES: i64 = 200_000;
const MOST_PAGES_OF_A_SITE: i64 = 20_000;
/// How many visits there are between two looks at how many pages there are.
const VISITS_BETWEEN_LOOKS: u32 = 100;

const HOUR: i64 = 3_600_000;
const YEAR: i64 = 365 * 24 * HOUR;

/// What is deleted is written over with zeros, and what SQLite needs to sort never goes to a file.
const SETUP: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    PRAGMA secure_delete = ON;
    PRAGMA temp_store = MEMORY;
    PRAGMA cache_size = -1000;
    CREATE TABLE IF NOT EXISTS page (
        id INTEGER PRIMARY KEY,
        folded TEXT NOT NULL,
        visits INTEGER NOT NULL,
        last INTEGER NOT NULL,
        address TEXT NOT NULL UNIQUE,
        title TEXT NOT NULL,
        site TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS page_last ON page (last);
    CREATE INDEX IF NOT EXISTS page_site ON page (site, visits, last);
    CREATE TABLE IF NOT EXISTS icon (site TEXT PRIMARY KEY, picture BLOB NOT NULL) WITHOUT ROWID;
";

/// The icon of a site tells that somebody was there, so it goes with the last page of the site. When the pages go because
/// they are old, `forget_icons` does it, which knows the sites that the person keeps.
const FORGET_ICONS: &str = "DELETE FROM icon WHERE site NOT IN (SELECT site FROM page)";

/// How much somebody uses a page: its visits, or half of them after a week and a third after two.
const WORTH: &str = "visits / (1.0 + max(0, ?1 - last) / 604800000.0)";

/// The index of the sites finds these pages, and it also has what `WORTH` needs.
const SITE_STARTS: &str = "site >= ?2 AND site < ?2 || char(0x10ffff)";

pub struct History {
    /// `None` for one that lives in memory.
    folder: Option<PathBuf>,
    db: RefCell<Connection>,
    /// The last one, which may have ended.
    reader: RefCell<Option<Reader>>,
    /// Since the last look at the limits, and the sites that they were to.
    visits: Cell<u32>,
    visited: RefCell<HashSet<String>>,
}

/// A thread that reads the file with a connection of its own. While it reads, the log keeps the pages that it may need, so
/// nobody deletes anything or moves the file before it ends.
struct Reader {
    interrupt: InterruptHandle,
    thread: JoinHandle<()>,
}

impl Reader {
    fn stop(self) {
        // One interruption only reaches what runs at that moment.
        while !self.thread.is_finished() {
            self.interrupt.interrupt();
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    Person,
    /// It went there alone, again and again. It is in the history, but it says nothing about what the person likes.
    Itself,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Visited {
    id: i64,
    pub address: String,
    pub title: String,
    pub visits: i64,
    /// When the last visit was, in milliseconds since 1970.
    pub last: i64,
}

/// A site and the page to open there: its first one when somebody was there, or else the most used.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub site: String,
    pub address: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    pub rest: String,
    /// Where the whole text goes, with the scheme and the `www.` that worked.
    pub address: String,
}

impl Visited {
    fn from_row(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            address: row.get("address")?,
            title: row.get("title")?,
            visits: row.get("visits")?,
            last: row.get("last")?,
        })
    }

    /// The name to show, which is the address for a page without a title.
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.address
        } else {
            &self.title
        }
    }
}

impl History {
    pub fn open(folder: Option<&Path>, now: i64) -> Self {
        let this = Self {
            folder: folder.map(Path::to_path_buf),
            db: RefCell::new(connect(folder)),
            reader: RefCell::default(),
            visits: Cell::default(),
            visited: RefCell::default(),
        };
        this.with(|db| {
            let old = db.execute("DELETE FROM page WHERE last < ?", [now - YEAR])?;
            let old = old + forget_oldest(db, None, MOST_PAGES)?;
            if old == 0 {
                return Ok(());
            }
            empty_log(db)?;
            Ok(())
        });
        this
    }

    fn with<T: Default>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> T {
        let result = work(&self.db.borrow());
        if let Err(error) = &result
            && is_broken(error)
            && let Some(folder) = &self.folder
        {
            // The file is closed before it moves.
            self.stop_reader();
            drop(self.db.replace(connect(None)));
            move_aside(folder);
            self.db.replace(connect(Some(folder)));
        }
        result.unwrap_or_default()
    }

    /// Runs `work` in another thread, in the place of what the last one did. `done` gets what it finds, still in that thread, or
    /// `None` when there is no file, it cannot be read or somebody stopped it.
    fn read<T>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
        done: impl FnOnce(Option<T>) + Send + 'static,
    ) {
        self.stop_reader();
        let file = self.db.borrow().path().map(PathBuf::from);
        let file = file.filter(|file| !file.as_os_str().is_empty());
        let Some(db) = file.and_then(|file| open_to_read(&file).ok()) else {
            return done(None);
        };
        let interrupt = db.get_interrupt_handle();
        let thread = thread::spawn(move || {
            let found = work(&db).ok();
            drop(db);
            done(found);
        });
        self.reader.replace(Some(Reader { interrupt, thread }));
    }

    fn stop_reader(&self) {
        if let Some(reader) = self.reader.take() {
            reader.stop();
        }
    }

    /// `address` comes from `address_to_keep`. An empty title leaves the one that the page had the last time.
    pub fn visit(&self, address: &Lasting<String>, title: &str, by: By, now: i64) {
        let own = address.as_str();
        self.with(|db| {
            db.execute(
                "INSERT INTO page (address, title, folded, site, visits, last) VALUES (?1, '', ?2, ?3, ?5, ?4)
                 ON CONFLICT (address) DO UPDATE SET visits = visits + excluded.visits, last = excluded.last",
                params![own, searchable(own, ""), site(own), now, by == By::Person],
            )
        });
        self.set_title(address, title);
        self.visited.borrow_mut().insert(site(own).to_owned());
        self.visits.set(self.visits.get() + 1);
        if self.visits.get() == VISITS_BETWEEN_LOOKS {
            self.visits.set(0);
            self.keep_newest(&self.visited.take(), MOST_PAGES_OF_A_SITE, MOST_PAGES);
        }
    }

    fn keep_newest(&self, sites: &HashSet<String>, of_a_site: i64, of_all: i64) {
        self.with(|db| {
            for site in sites {
                forget_oldest(db, Some(site), of_a_site)?;
            }
            forget_oldest(db, None, of_all)?;
            Ok(())
        });
    }

    pub fn set_title(&self, address: &Lasting<String>, title: &str) {
        if title.is_empty() {
            return;
        }
        let title: String = title.chars().take(LONGEST_TITLE).collect();
        self.with(|db| {
            db.execute(
                "UPDATE page SET title = ?2, folded = ?3 WHERE address = ?1 AND title <> ?2",
                params![address.as_str(), title, searchable(address, &title)],
            )
        });
    }

    /// The last pages with every word of `text` in the title or the address, whatever their accents, newest first.
    /// `after` is the last page of the previous batch.
    pub fn find(&self, text: &str, after: Option<&Visited>, limit: usize) -> Vec<Visited> {
        let words = words(text);
        // Without words the index has the order. With them it is faster to read everything than to jump from row to row.
        let last = if words.is_empty() { "last" } else { "+last" };
        let sql = format!(
            "SELECT * FROM page WHERE ({last}, id) < (?, ?) {} ORDER BY {last} DESC, id DESC LIMIT ?",
            "AND place(folded, ?)".repeat(words.len())
        );
        let (last, id) = after.map_or((i64::MAX, i64::MAX), |after| (after.last, after.id));
        let limit = limit as i64;
        let mut values: Vec<&dyn ToSql> = vec![&last, &id];
        values.extend(words.iter().map(|word| word as &dyn ToSql));
        values.push(&limit);
        self.with(|db| {
            db.prepare(&sql)?
                .query_map(params_from_iter(values), Visited::from_row)?
                .collect()
        })
    }

    /// The pages that somebody who typed `text` may want: first the ones with an address that starts like it.
    pub fn suggest(&self, text: &str, limit: usize, now: i64) -> Vec<Visited> {
        let text = without_scheme_and_www(text.trim_start());
        let (start, words) = (fold(text), words(text));
        if words.is_empty() {
            return Vec::new();
        }
        // The pages that go first are those of these sites. WebKit writes a site in lower case and without accents, spaces or `%`,
        // so it starts like the folded address, and a text that it starts with is one word.
        let of_the_sites =
            format!("SELECT id FROM page WHERE {SITE_STARTS} ORDER BY {WORTH} DESC, id LIMIT ?3");
        let has_words: String = (0..words.len())
            .map(|index| format!("AND place(folded, ?{}) ", index + 4))
            .collect();
        let of_all = format!(
            "SELECT id FROM page WHERE true {has_words}
             ORDER BY place(folded, ?2) = 1 DESC, {WORTH} DESC, id LIMIT ?3"
        );
        let most = limit as i64;
        let mut values: Vec<&dyn ToSql> = vec![&now, &start, &most];
        values.extend(words.iter().map(|word| word as &dyn ToSql));
        self.with(|db| {
            let best = |sql: &str, values: &[&dyn ToSql]| {
                let mut best = db.prepare(sql)?;
                let ids = best.query_map(values, |row| row.get(0))?;
                ids.collect::<rusqlite::Result<Vec<i64>>>()
            };
            let mut ids = best(&of_the_sites, &values[..3])?;
            if ids.len() < limit {
                ids = best(&of_all, &values)?;
            }
            // Only the pages to show are read whole.
            let mut page = db.prepare("SELECT * FROM page WHERE id = ?")?;
            let pages = ids.iter().map(|id| page.query_row([id], Visited::from_row));
            pages.collect()
        })
    }

    /// The site that somebody who typed `text` wants the most, if any starts like it.
    pub fn complete(&self, text: &str, now: i64) -> Option<Completion> {
        let start = text.to_ascii_lowercase();
        let start = start.strip_prefix("www.").unwrap_or(&start);
        if start.is_empty() {
            return None;
        }
        let best_site = format!(
            "SELECT site FROM page WHERE {SITE_STARTS}
             GROUP BY site ORDER BY sum({WORTH}) DESC LIMIT 1"
        );
        // Only the best page of the site is read whole.
        let sql = format!(
            "SELECT address FROM page WHERE id =
             (SELECT id FROM page WHERE site = ({best_site}) ORDER BY {WORTH} DESC LIMIT 1)"
        );
        let address: String = self.with(|db| {
            db.prepare(&sql)?
                .query_map(params![now, start], |row| row.get(0))?
                .next()
                .transpose()
        })?;
        let (mut scheme, rest) = address.split_once("://")?;
        let host = rest.split(['/', '?', '#']).next()?;
        let whole = if start.len() < text.len() {
            host
        } else {
            site(&address)
        };
        // Somebody in the network can answer without the S as often as they want.
        let safe = format!("https://{host}/");
        let is_safe = "SELECT EXISTS (SELECT 1 FROM page WHERE address >= ?1 AND address < ?1 || char(0x10ffff))";
        if self.with(|db| db.query_row(is_safe, [&safe], |row| row.get(0))) {
            scheme = "https";
        }
        let typed = whole.get(..text.len())?;
        let rest = &whole[text.len()..];
        (typed.eq_ignore_ascii_case(text) && !rest.is_empty()).then(|| Completion {
            rest: rest.into(),
            address: format!("{scheme}://{host}/"),
        })
    }

    /// The sites that somebody uses the most. A search does not count as a visit to the engine.
    pub fn most_used(&self, limit: usize, now: i64) -> Vec<Used> {
        self.with(|db| most_used(db, limit, now))
    }

    /// `most_used` without a wait. `done` gets it in another thread, or `None` when only `most_used` can tell.
    pub fn look_for_most_used(
        &self,
        limit: usize,
        now: i64,
        done: impl FnOnce(Option<Vec<Used>>) + Send + 'static,
    ) {
        self.read(move |db| most_used(db, limit, now), done);
    }

    pub fn keep_icon_if_visited(&self, site: &Lasting<String>, picture: &[u8]) -> bool {
        self.with(|db| {
            db.execute(
                // A site that is fixed or in a bookmark keeps its icon without a page, and it can change too.
                "INSERT INTO icon (site, picture) SELECT ?1, ?2
                     WHERE EXISTS (SELECT 1 FROM page WHERE site = ?1) OR EXISTS (SELECT 1 FROM icon WHERE site = ?1)
                 ON CONFLICT (site) DO UPDATE SET picture = excluded.picture WHERE picture <> excluded.picture",
                params![site.as_str(), picture],
            )?;
            let has_icon = "SELECT EXISTS (SELECT 1 FROM icon WHERE site = ?1 AND picture = ?2)";
            db.query_row(has_icon, params![site.as_str(), picture], |row| row.get(0))
        })
    }

    /// Keeps the icon of a site that the person fixed, visited or not. `picture` comes from `icon`.
    pub fn put_icon(&self, site: &str, picture: &[u8]) {
        self.with(|db| {
            db.execute(
                "INSERT OR REPLACE INTO icon (site, picture) VALUES (?, ?)",
                params![site, picture],
            )
        });
    }

    pub fn icon(&self, site: &str) -> Option<Vec<u8>> {
        self.with(|db| {
            db.prepare("SELECT picture FROM icon WHERE site = ?")?
                .query_map([site], |row| row.get(0))?
                .next()
                .transpose()
        })
    }

    /// Deletes the icons of the sites without pages, except the ones that `is_kept` wants.
    pub fn forget_icons(&self, is_kept: impl Fn(&str) -> bool) {
        self.stop_reader();
        self.with(|db| {
            let alone: Vec<String> = db
                .prepare("SELECT site FROM icon WHERE site NOT IN (SELECT site FROM page)")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let old: Vec<_> = alone.iter().filter(|site| !is_kept(site)).collect();
            for site in &old {
                db.execute("DELETE FROM icon WHERE site = ?", [site])?;
            }
            if !old.is_empty() {
                empty_log(db)?;
            }
            Ok(())
        });
    }

    /// Deletes the pages whose last visit is not before `start`, so that nothing on the disk has them.
    pub fn forget_since(&self, start: i64) -> bool {
        self.forget(|db| db.execute("DELETE FROM page WHERE last >= ?", [start]))
    }

    pub fn forget_pages(&self, addresses: &[String]) -> bool {
        self.forget(|db| {
            let all = db.unchecked_transaction()?;
            for address in addresses {
                all.execute("DELETE FROM page WHERE address = ?", [address])?;
            }
            all.commit()
        })
    }

    /// Returns whether nothing of it is on the disk any more.
    fn forget<T>(&self, delete: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> bool {
        self.stop_reader();
        let is_deleted = self.with(|db| {
            delete(db)?;
            db.execute(FORGET_ICONS, [])?;
            if !empty_log(db)? {
                return Ok(false);
            }
            // Without its file, the history of the other times is still there.
            Ok(self.folder.is_none() || db.path().is_some_and(|path| !path.is_empty()))
        });
        // This goes even when the rest fails.
        let is_gone = self.delete_broken_file();
        is_deleted && is_gone
    }

    fn delete_broken_file(&self) -> bool {
        let Some(folder) = &self.folder else {
            return true;
        };
        match fs::remove_file(folder.join(BROKEN)) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => true,
            Err(_) => false,
        }
    }
}

fn most_used(db: &Connection, limit: usize, now: i64) -> rusqlite::Result<Vec<Used>> {
    let quoted = |text: &str| format!("'{text}'");
    let sites = Engine::ALL.map(|engine| quoted(site(engine.results_url_start())));
    let searches = Engine::ALL
        .map(|engine| format!("instr(address, {}) = 1", quoted(engine.results_url_start())));
    // The site goes first because it is in the index: almost no row has to be read.
    let is_place = format!(
        "NOT (site IN ({}) AND ({}))",
        sites.join(", "),
        searches.join(" OR ")
    );
    let best = format!(
        "SELECT site FROM page WHERE {is_place}
         GROUP BY site ORDER BY sum({WORTH}) DESC, max(last) DESC LIMIT ?2"
    );
    let page = |which: &str| {
        format!(
            "SELECT site, address, title FROM page WHERE {which} AND {is_place}
             ORDER BY instr(address, 'https://') = 1 DESC, {WORTH} DESC LIMIT 1"
        )
    };
    // The plus leaves the index of the sites out: the one of the addresses finds these four without reading the whole site.
    let first = page(
        "+site = ?2 AND address IN ('https://' || ?2 || '/', 'https://www.' || ?2 || '/',
                                    'http://' || ?2 || '/', 'http://www.' || ?2 || '/')",
    );
    let sites: Vec<String> = db
        .prepare(&best)?
        .query_map(params![now, limit as i64], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let (mut first, mut any) = (db.prepare(&first)?, db.prepare(&page("site = ?2"))?);
    let used = |row: &Row| {
        Ok(Used {
            site: row.get(0)?,
            address: row.get(1)?,
            title: row.get(2)?,
        })
    };
    let pages = sites.iter().map(|site| {
        let first = first.query_row(params![now, site], used).optional()?;
        first.map_or_else(|| any.query_row(params![now, site], used), Ok)
    });
    pages.collect()
}

fn forget_oldest(db: &Connection, site: Option<&str>, most: i64) -> rusqlite::Result<usize> {
    if site.is_none() {
        // There are never more pages than the highest number that one got, and to count them takes a read of the whole index.
        let highest = "SELECT coalesce(max(id), 0) FROM page";
        if db.query_row(highest, [], |row| row.get::<_, i64>(0))? <= most {
            return Ok(0);
        }
    }
    let of_the_site = site.map_or("", |_| "WHERE site = ?2");
    let sql = format!(
        "DELETE FROM page WHERE id IN
         (SELECT id FROM page {of_the_site} ORDER BY last DESC, id DESC LIMIT -1 OFFSET ?1)"
    );
    match site {
        Some(site) => db.execute(&sql, params![most, site]),
        None => db.execute(&sql, [most]),
    }
}

/// In memory when there is no `folder` or nothing can be written there.
fn connect(folder: Option<&Path>) -> Connection {
    let open = |folder: &Path| match open_file(folder) {
        Err(error) if is_broken(&error) => {
            move_aside(folder);
            open_file(folder)
        }
        result => result,
    };
    folder
        .and_then(|folder| open(folder).ok())
        .unwrap_or_else(|| {
            let db = Connection::open_in_memory().expect("memory for an empty database");
            db.execute_batch(SETUP).expect("a table in memory");
            add_place(&db).expect("a function in memory");
            db
        })
}

fn open_file(folder: &Path) -> rusqlite::Result<Connection> {
    let file = folder.join(FILE);
    let _ = make_private(&file);
    let db = Connection::open(file)?;
    db.busy_timeout(LONGEST_WAIT)?;
    db.execute_batch(SETUP)?;
    add_place(&db)?;
    Ok(db)
}

fn open_to_read(file: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(LONGEST_WAIT)?;
    db.execute_batch("PRAGMA temp_store = MEMORY; PRAGMA cache_size = -1000;")?;
    Ok(db)
}

/// `place(text, part)` is a faster `instr` that counts bytes and not letters.
fn add_place(db: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    db.create_scalar_function("place", 2, flags, |values: &mut Context| {
        // It stays from row to row.
        let part = values.get_or_create_aux(1, |part| {
            part.as_bytes().map(|part| Finder::new(part).into_owned())
        })?;
        // Only a damaged file has a page without text, and it must not hide the others.
        let text = values.get_raw(0).as_bytes_or_null()?.unwrap_or_default();
        Ok(part.find(text).map_or(0, |place| place as i64 + 1))
    })
}

fn make_private(file: &Path) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create(true)
        .truncate(false)
        .mode(OWNER_ONLY);
    options
        .open(file)?
        .set_permissions(Permissions::from_mode(OWNER_ONLY))
}

fn move_aside(folder: &Path) {
    let _ = fs::rename(folder.join(FILE), folder.join(BROKEN));
    for name in COMPANIONS {
        let _ = fs::remove_file(folder.join(name));
    }
}

/// The log has the pages of the file as they were before.
fn empty_log(db: &Connection) -> rusqlite::Result<bool> {
    let busy: i64 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    Ok(busy == 0)
}

fn is_broken(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

pub fn an_hour_before(time: i64) -> i64 {
    time - HOUR
}

/// How the history writes an address, without the user and the password that it may have. `None` for what is not of the web.
pub fn address_to_keep(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once("://")?;
    let is_kept = ["http", "https"].contains(&scheme) && url.len() <= LONGEST_ADDRESS;
    is_kept.then(|| without_password(url))
}

/// The host of an address of the history, with its port and without `www.`.
pub fn site(address: &str) -> &str {
    let rest = without_scheme_and_www(address);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

pub fn without_scheme_and_www(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.strip_prefix("www.").unwrap_or(rest)
}

pub fn searchable(address: &str, title: &str) -> String {
    let address = without_scheme_and_www(address);
    let readable = address.contains('%').then(|| {
        let readable = NSString::from_str(address).stringByRemovingPercentEncoding();
        readable.map(|readable| readable.to_string())
    });
    let address = readable.flatten().unwrap_or_else(|| address.into());
    fold(&format!("{address}\n{title}"))
}

pub fn words(text: &str) -> Vec<String> {
    fold(text).split_whitespace().map(String::from).collect()
}

fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let options = NSStringCompareOptions::CaseInsensitiveSearch
        | NSStringCompareOptions::DiacriticInsensitiveSearch
        | NSStringCompareOptions::WidthInsensitiveSearch;
    NSString::from_str(text)
        .stringByFoldingWithOptions_locale(options, None)
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::clean_folder;

    fn kept(address: &str) -> Lasting<String> {
        Lasting::was_kept(address.into())
    }

    const NOW: i64 = 1_800_000_000_000;

    fn found(history: &History, text: &str) -> Vec<String> {
        let pages = history.find(text, None, 1000).into_iter();
        pages.map(|page| page.address).collect()
    }

    fn holding(folder: &Path, text: &str) -> Vec<String> {
        let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap());
        let has = |bytes: Vec<u8>| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        };
        files
            .filter(|file| has(fs::read(file.path()).unwrap()))
            .map(|file| file.file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_page_is_one_row_with_its_visits_its_last_title_and_its_last_time() {
        let history = History::open(None, NOW);
        history.visit(&kept("https://a.test/"), "One", By::Person, NOW);
        history.visit(&kept("https://b.test/"), "", By::Person, NOW + 1);
        history.visit(&kept("https://a.test/"), "", By::Person, NOW + 2);
        let pages = history.find("", None, 100);
        let [a, b] = &pages[..] else {
            panic!("{pages:?}")
        };
        assert_eq!((a.name(), a.visits, a.last), ("One", 2, NOW + 2));
        assert_eq!(
            (b.name(), b.visits, b.last),
            ("https://b.test/", 1, NOW + 1)
        );

        history.set_title(&kept("https://a.test/"), "Two");
        history.set_title(&kept("https://c.test/"), "Never visited");
        assert_eq!(found(&history, "two"), ["https://a.test/"]);
        assert!(found(&history, "one").is_empty());
        assert_eq!(found(&history, "").len(), 2);
    }

    #[test]
    fn finds_words_in_any_order_without_their_accents() {
        let history = History::open(None, NOW);
        history.visit(
            &kept("https://www.musica.test/x"),
            "La bruma — Canción",
            By::Person,
            NOW,
        );
        history.visit(
            &kept("https://es.test/wiki/Ping%C3%BCino"),
            "",
            By::Person,
            NOW,
        );
        for text in [
            "cancion bruma",
            "CANCIÓN",
            "musica.test/x",
            "  la   música ",
        ] {
            assert_eq!(found(&history, text), ["https://www.musica.test/x"]);
        }
        assert_eq!(
            found(&history, "pinguino wiki"),
            ["https://es.test/wiki/Ping%C3%BCino"]
        );
        for text in ["cancion lluvia", "www", "https", "%", "_"] {
            assert!(found(&history, text).is_empty(), "{text}");
        }
    }

    #[test]
    fn suggests_first_what_starts_like_the_text_and_then_what_is_used_the_most() {
        let history = History::open(None, NOW);
        let visit = |address: &str, title: &str, times: usize, days: i64| {
            for _ in 0..times {
                history.visit(&kept(address), title, By::Person, NOW - days * 24 * HOUR);
            }
        };
        visit("https://www.youtube.com/", "YouTube", 3, 0);
        visit("https://www.youtube.com/watch?v=1", "Canción", 1, 0);
        visit("https://news.test/you", "News", 50, 0);
        visit("https://old.test/you", "Old", 60, 300);
        let suggested = |text: &str| {
            let pages = history.suggest(text, 3, NOW).into_iter();
            pages.map(|page| page.address).collect::<Vec<_>>()
        };
        let wanted = [
            "https://www.youtube.com/",
            "https://www.youtube.com/watch?v=1",
            "https://news.test/you",
        ];
        for text in ["you", "You", "www.you", "https://www.you", " you"] {
            assert_eq!(suggested(text), wanted, "{text}");
        }
        assert_eq!(suggested("cancion youtube"), [wanted[1]]);
        assert_eq!(suggested("news.test/y"), [wanted[2]]);
        for text in ["", " ", "www.", "https://", "nothing", "%"] {
            assert!(suggested(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn suggests_the_same_as_a_search_in_every_page() {
        let history = History::open(None, NOW);
        let sites =
            "bruma.test www.bruma.test br.test a.test www.a.test:81 [::1]:3000 xn--cancin-0ta.test";
        let sites: Vec<_> = sites.split(' ').collect();
        let paths = ["", "bruma", "canci%C3%B3n", "a'b\"c", "%", "?q=br+a"];
        let titles = ["", "Bruma", "La canción de «Ana»", "a.test", "ＢＲ 100%"];
        for index in 0..1500 {
            let site = sites[index % sites.len()];
            let path = paths[index / 3 % paths.len()];
            let address = format!("https://{site}/{path}{}", index % 400);
            // Many are worth the same.
            let last = NOW - index as i64 % 5 * 100 * HOUR;
            let title = titles[index / 7 % titles.len()];
            history.visit(&kept(&address), title, By::Person, last);
        }
        let in_every_page = |text: &str, limit: usize| {
            let text = without_scheme_and_www(text.trim_start());
            let start = fold(text);
            let has_words = words(text).into_iter().map(|word| {
                let word = word.replace('\'', "''");
                format!("AND instr(folded, '{word}') ")
            });
            let sql = format!(
                "SELECT * FROM page WHERE true {}
                 ORDER BY instr(folded, ?2) = 1 DESC, {WORTH} DESC, id LIMIT ?3",
                has_words.collect::<String>()
            );
            let db = history.db.borrow();
            let mut all = db.prepare(&sql).unwrap();
            let pages = all.query_map(params![NOW, start, limit as i64], Visited::from_row);
            pages.unwrap().map(Result::unwrap).collect::<Vec<_>>()
        };
        let texts = "b|br|BRU|bruma.test|bruma.test/|https://www.b|a|a.test:81/b|cá|canción bruma|xn--c|[::1]:3|br | br\
                     |br a|a'b|a'b\"c|\"|%|100%|«ana|ｂｒ|bruma.test/1|nothing";
        for text in texts.split('|') {
            for limit in [1, 6, 200, 2000] {
                let suggested = history.suggest(text, limit, NOW);
                assert_eq!(suggested, in_every_page(text, limit), "{text} {limit}");
            }
        }
    }

    #[test]
    fn a_page_without_text_does_not_hide_the_others() {
        let db = Connection::open_in_memory().unwrap();
        add_place(&db).unwrap();
        let places = "SELECT group_concat(place(text, 'b'))
                      FROM (SELECT 'ab' AS text UNION ALL SELECT NULL UNION ALL SELECT 'c')";
        let places: String = db.query_row(places, [], |row| row.get(0)).unwrap();
        assert_eq!(places, "2,0,0");
    }

    #[test]
    fn completes_the_site_that_is_used_the_most_and_goes_where_it_was() {
        let history = History::open(None, NOW);
        for (address, times) in [
            ("https://www.youtube.com/watch?v=1", 2),
            ("https://www.youtube.com/watch?v=2", 2),
            ("https://young.test/", 3),
            ("http://router.test:8080/x", 1),
        ] {
            for _ in 0..times {
                history.visit(&kept(address), "", By::Person, NOW);
            }
        }
        for (text, rest, address) in [
            ("y", "outube.com", "https://www.youtube.com/"),
            ("You", "tube.com", "https://www.youtube.com/"),
            ("www.y", "outube.com", "https://www.youtube.com/"),
            ("youn", "g.test", "https://young.test/"),
            ("rout", "er.test:8080", "http://router.test:8080/"),
        ] {
            let completion = history.complete(text, NOW).unwrap();
            assert_eq!((&*completion.rest, &*completion.address), (rest, address));
        }
        for text in [
            "",
            "www.",
            "www.young",
            "young.test",
            "watch",
            "https://y",
            "ý",
            "youtube.com/w",
            "you tube",
        ] {
            assert_eq!(history.complete(text, NOW), None, "{text}");
        }
    }

    #[test]
    fn comes_in_parts_without_losing_or_repeating_any() {
        let history = History::open(None, NOW);
        // Several at the same time, to stop in the middle of them.
        for index in 0..25 {
            history.visit(
                &kept(&format!("https://a.test/{index}")),
                "page",
                By::Person,
                NOW + index / 4,
            );
        }
        for text in ["", "page"] {
            let mut all: Vec<Visited> = Vec::new();
            loop {
                let part = history.find(text, all.last(), 7);
                if part.is_empty() {
                    break;
                }
                all.extend(part);
            }
            let all: Vec<_> = all.into_iter().map(|page| page.address).collect();
            let wanted = (0..25).rev().map(|index| format!("https://a.test/{index}"));
            assert_eq!(all, wanted.collect::<Vec<_>>());
        }
    }

    #[test]
    fn comes_back_and_only_for_its_owner() {
        let folder = clean_folder("history-round");
        let history = History::open(Some(&folder), NOW);
        history.visit(&kept("https://a.test/"), "A", By::Person, NOW);
        for file in fs::read_dir(&folder).unwrap() {
            let file = file.unwrap();
            let mode = file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{:?}", file.file_name());
        }
        // The first one is still open, so this one reads its log.
        let second = History::open(Some(&folder), NOW);
        assert_eq!(found(&second, ""), ["https://a.test/"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_deleted_is_not_in_any_file() {
        let folder = clean_folder("history-forget");
        let history = History::open(Some(&folder), NOW);
        let fill = || {
            for index in 0..500 {
                let address = format!("https://old.test/{index}");
                history.visit(&kept(&address), "an-old-title", By::Person, NOW - 3 * HOUR);
            }
            history.visit(&kept("https://new.test/"), "a-new-title", By::Person, NOW);
        };
        fs::write(folder.join(BROKEN), "https://old.test/").unwrap();
        fill();
        assert!(!holding(&folder, "new.test").is_empty());
        assert!(history.forget_since(an_hour_before(NOW)));
        for text in ["new.test", "a-new-title"] {
            assert!(holding(&folder, text).is_empty(), "{text}");
        }
        assert!(!folder.join(BROKEN).exists());
        assert_eq!(found(&history, "").len(), 500);

        fill();
        assert!(history.forget_pages(&["https://old.test/7".into(), "https://new.test/".into()]));
        assert!(found(&history, "new").is_empty());
        assert_eq!(found(&history, "").len(), 499);

        assert!(history.forget_since(i64::MIN));
        for text in ["old.test", "an-old-title"] {
            assert!(holding(&folder, text).is_empty(), "{text}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn who_reads_in_another_thread_ends_before_anything_is_deleted() {
        let folder = clean_folder("history-reader");
        let history = History::open(Some(&folder), NOW);
        let old = "https://old.test/".to_owned();
        for start in [NOW, i64::MIN] {
            history.visit(&kept(&old), "an-old-title", By::Person, NOW);
            let (started, starts) = mpsc::channel();
            let (ended, ends) = mpsc::channel();
            let endless = "WITH RECURSIVE one (n) AS (SELECT 1 UNION ALL SELECT n FROM one)
                           SELECT count(*) FROM one";
            let reading = move |db: &Connection| {
                let all = db.unchecked_transaction()?;
                let address: String =
                    all.query_row("SELECT address FROM page", [], |row| row.get(0))?;
                started.send(address).unwrap();
                all.query_row(endless, [], |row| row.get::<_, i64>(0))
            };
            history.read(reading, move |found| ended.send(found).unwrap());
            assert_eq!(starts.recv().unwrap(), old);
            assert!(if start == NOW {
                history.forget_pages(std::slice::from_ref(&old))
            } else {
                history.forget_since(start)
            });
            for text in ["old.test", "an-old-title"] {
                assert!(holding(&folder, text).is_empty(), "{text}");
            }
            assert_eq!(ends.try_recv(), Ok(None));
        }
        drop(history);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_year_is_enough() {
        let folder = clean_folder("history-year");
        let history = History::open(Some(&folder), NOW);
        history.visit(&kept("https://old.test/"), "", By::Person, NOW - YEAR - 1);
        history.visit(&kept("https://new.test/"), "", By::Person, NOW - YEAR + 1);
        drop(history);
        let history = History::open(Some(&folder), NOW);
        assert_eq!(found(&history, ""), ["https://new.test/"]);
        assert!(holding(&folder, "old.test").is_empty());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_broken_file_starts_a_new_history() {
        let folder = clean_folder("history-broken");
        let file = folder.join(FILE);
        let history = History::open(Some(&folder), NOW);
        for index in 0..500 {
            history.visit(
                &kept(&format!("https://old.test/{index}")),
                "",
                By::Person,
                NOW,
            );
        }
        drop(history);
        let whole = fs::read(&file).unwrap();
        // A file of something else, and one that only shows its damage when somebody reads that part.
        let mut damaged = whole.clone();
        damaged[8192..].fill(0xa5);
        for broken in [b"not a database, whatever it is".repeat(200), damaged] {
            fs::write(&file, &broken).unwrap();
            let history = History::open(Some(&folder), NOW);
            history.find("old", None, 10);
            history.visit(&kept("https://new.test/"), "", By::Person, NOW);
            drop(history);
            assert_eq!(fs::read(folder.join(BROKEN)).unwrap(), broken);
            let history = History::open(Some(&folder), NOW);
            assert_eq!(found(&history, ""), ["https://new.test/"]);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn works_where_nothing_can_be_written() {
        let history = History::open(Some(Path::new("/dev/null/folder")), NOW);
        history.visit(&kept("https://a.test/"), "", By::Person, NOW);
        assert_eq!(found(&history, ""), ["https://a.test/"]);
        assert!(!history.forget_since(i64::MIN));
    }

    #[test]
    fn what_a_broken_file_had_goes_even_when_the_rest_fails() {
        let folder = clean_folder("history-broken-forget");
        let history = History::open(Some(&folder), NOW);
        fs::write(folder.join(BROKEN), "https://old.test/").unwrap();
        assert!(!history.forget(|db| db.execute("DELETE FROM nothing", [])));
        assert!(!folder.join(BROKEN).exists());
        drop(history);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn keeps_addresses_of_the_web_without_who_enters() {
        for (url, kept) in [
            ("https://a.test/x?q=1#y", "https://a.test/x?q=1#y"),
            ("http://localhost:3000", "http://localhost:3000"),
            ("https://ana:clave@a.test/x@y", "https://a.test/x@y"),
            ("https://ana:cl@ve@a.test?x=@", "https://a.test?x=@"),
        ] {
            assert_eq!(address_to_keep(url).as_deref(), Some(kept));
        }
        let long = format!("https://a.test/{}", "x".repeat(LONGEST_ADDRESS));
        for url in [
            "about:blank",
            "blob:https://a.test/1",
            "file:///tmp/a.html",
            "webkit-extension://a/b.html",
            "data:text/html,https://a.test/",
            "",
            &long,
        ] {
            assert_eq!(address_to_keep(url), None);
        }
    }

    #[test]
    fn a_site_is_what_people_call_it() {
        assert_eq!(site("https://www.a.test/x"), "a.test");
        assert_eq!(site("http://localhost:3000?x"), "localhost:3000");
    }

    #[test]
    fn offers_each_site_once_by_how_much_it_is_used() {
        let history = History::open(None, NOW);
        let visit = |address: &str, times: usize, days: i64| {
            for _ in 0..times {
                history.visit(&kept(address), address, By::Person, NOW - days * 24 * HOUR);
            }
        };
        visit("https://www.news.test/story", 5, 0);
        visit("https://www.news.test/", 1, 0);
        visit("http://news.test/", 3, 0);
        visit("https://app.test/board", 4, 0);
        visit("https://app.test/other", 1, 0);
        visit("https://old.test/", 9, 300);
        visit("https://www.google.com/search?q=a", 50, 0);
        visit("https://www.google.com/maps", 1, 0);
        let used = history.most_used(3, NOW);
        let pages: Vec<_> = used.iter().map(|used| &*used.address).collect();
        assert_eq!(
            pages,
            [
                "https://www.news.test/",
                "https://app.test/board",
                "https://www.google.com/maps"
            ]
        );
        assert_eq!(history.most_used(10, NOW)[3].site, "old.test");
    }

    #[test]
    fn another_thread_finds_the_same_sites_or_says_that_it_cannot() {
        let look = |history: &History| {
            let (done, answer) = mpsc::channel();
            history.look_for_most_used(3, NOW, move |used| done.send(used).unwrap());
            answer.recv().unwrap()
        };
        let folder = clean_folder("history-thread");
        let history = History::open(Some(&folder), NOW);
        assert_eq!(look(&history), Some(Vec::new()));
        history.visit(&kept("https://a.test/x"), "A", By::Person, NOW);
        assert_eq!(look(&history).unwrap(), history.most_used(3, NOW));
        assert_eq!(look(&History::open(None, NOW)), None);
        drop(history);

        // The damage is where only this search looks. The thread leaves the broken file to who may move it.
        let db = Connection::open(folder.join(FILE)).unwrap();
        let root = "SELECT rootpage, page_size FROM sqlite_schema, pragma_page_size WHERE name = 'page_site'";
        let place = |row: &Row| Ok((row.get::<_, u32>(0)?, row.get::<_, u32>(1)?));
        let (number, size) = db.query_row(root, [], place).unwrap();
        let (number, size) = (number as usize, size as usize);
        drop(db);
        let mut damaged = fs::read(folder.join(FILE)).unwrap();
        damaged[(number - 1) * size..number * size].fill(0xa5);
        fs::write(folder.join(FILE), &damaged).unwrap();
        let history = History::open(Some(&folder), NOW);
        assert_eq!(look(&history), None);
        assert!(!folder.join(BROKEN).exists());
        assert!(history.most_used(3, NOW).is_empty());
        assert_eq!(fs::read(folder.join(BROKEN)).unwrap(), damaged);
        assert_eq!(look(&history), Some(Vec::new()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_icon_of_a_site_goes_with_its_last_page() {
        let folder = clean_folder("history-icons");
        let history = History::open(Some(&folder), NOW);
        let keep = |site: &str, picture: &[u8]| history.keep_icon_if_visited(&kept(site), picture);
        assert!(!keep("never.test", b"nobody was there"));
        assert_eq!(history.icon("never.test"), None);
        history.put_icon("fixed.test", b"kept");
        assert!(keep("fixed.test", b"another"));
        assert_eq!(history.icon("fixed.test").unwrap(), b"another");
        for address in ["https://a.test/", "https://a.test/x", "https://b.test/"] {
            history.visit(&kept(address), "", By::Person, NOW);
        }
        for picture in ["first picture", "second picture", "second picture"] {
            assert!(keep("a.test", picture.as_bytes()));
        }
        assert!(history.forget_pages(&["https://a.test/".into(), "https://b.test/".into()]));
        assert_eq!(history.icon("a.test").unwrap(), b"second picture");
        assert!(history.forget_since(i64::MIN));
        assert_eq!(history.icon("a.test"), None);
        assert!(holding(&folder, "second picture").is_empty());
        drop(history);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_another_one_still_reads_is_not_said_to_be_deleted() {
        let folder = clean_folder("history-busy");
        let history = History::open(Some(&folder), NOW);
        history.visit(&kept("https://secret.test/"), "", By::Person, NOW);
        let other = Connection::open(folder.join(FILE)).unwrap();
        other.execute_batch("BEGIN").unwrap();
        let count = |db: &Connection| -> i64 {
            let sql = "SELECT count(*) FROM page";
            db.query_row(sql, [], |row| row.get(0)).unwrap()
        };
        assert_eq!(count(&other), 1);
        assert!(!history.forget_since(i64::MIN));
        assert!(!holding(&folder, "secret.test").is_empty());
        other.execute_batch("COMMIT").unwrap();
        assert!(history.forget_since(i64::MIN));
        assert!(holding(&folder, "secret.test").is_empty());
        drop((other, history));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_icon_kept_for_a_bookmark_survives_automatic_expiry() {
        let folder = clean_folder("history-icons-expire");
        let history = History::open(Some(&folder), NOW);
        history.put_icon("bookmark.test", b"kept");
        history.visit(&kept("https://old.test/"), "", By::Person, NOW - 2 * YEAR);
        drop(history);
        let history = History::open(Some(&folder), NOW);
        assert_eq!(history.icon("bookmark.test").unwrap(), b"kept");
        for site in ["a.test", "b.test"] {
            history.visit(&kept(&format!("https://{site}/")), "", By::Person, NOW);
            history.put_icon(site, format!("icon of {site}").as_bytes());
        }
        history.keep_newest(&HashSet::from(["a.test".into()]), 0, MOST_PAGES);
        history.forget_icons(|site| site == "bookmark.test");
        assert_eq!(history.icon("bookmark.test").unwrap(), b"kept");
        assert!(history.icon("b.test").is_some());
        assert_eq!(history.icon("a.test"), None);
        assert!(holding(&folder, "icon of a.test").is_empty());
        drop(history);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_site_keeps_its_own_limit_when_visits_alternate() {
        let history = History::open(None, NOW);
        for index in 0..40_200 {
            let host = if index % 2 == 0 { "a.test" } else { "b.test" };
            let place = kept(&format!("https://{host}/{index}"));
            history.visit(&place, "", By::Itself, NOW + index);
        }
        for host in ["a.test", "b.test"] {
            let pages = history.find(host, None, 30_000);
            assert!(pages.len() <= 20_000, "{host}: {}", pages.len());
        }
    }

    #[test]
    fn the_whole_history_keeps_its_limit_when_no_site_has_many_visits() {
        let history = History::open(None, NOW);
        let last = MOST_PAGES + i64::from(VISITS_BETWEEN_LOOKS);
        history.with(|db| {
            db.execute(
                "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO page (address, title, folded, site, visits, last)
                 SELECT 'https://old.test/' || i, '', '', i || '.test', 1, ?2 FROM n",
                [MOST_PAGES, NOW - 1],
            )
        });
        for index in MOST_PAGES..last {
            let place = kept(&format!("https://{index}.other.test/"));
            history.visit(&place, "", By::Itself, NOW);
        }
        let count: i64 =
            history.with(|db| db.query_row("SELECT count(*) FROM page", [], |row| row.get(0)));
        assert_eq!(MOST_PAGES, count);
        assert!(history.visited.borrow().is_empty());
    }

    #[test]
    fn a_page_that_goes_to_places_alone_does_not_win() {
        let history = History::open(None, NOW);
        history.visit(&kept("https://bank.test/"), "", By::Person, NOW);
        for index in 0..50 {
            let place = kept(&format!("https://bad.test/{}", index % 10));
            history.visit(&place, "", By::Itself, NOW);
        }
        assert_eq!(found(&history, "bad").len(), 10);
        assert_eq!(history.complete("b", NOW).unwrap().rest, "ank.test");
    }

    #[test]
    fn a_site_with_https_is_never_opened_without_it() {
        let history = History::open(None, NOW);
        let visit = |address| history.visit(&kept(address), "", By::Person, NOW);
        visit("https://bank.test/in");
        visit("http://plain.test/");
        visit("https://www.plain.test/");
        for _ in 0..9 {
            visit("http://bank.test/");
            visit("http://bank.test/more");
        }
        let opens = |text| history.complete(text, NOW).unwrap().address;
        assert_eq!(opens("ba"), "https://bank.test/");
        // Nobody knows whether this host has it, whatever one with a longer name does.
        visit("https://plain.testing/");
        for _ in 0..3 {
            visit("http://plain.test/");
        }
        assert_eq!(opens("pl"), "http://plain.test/");
    }

    #[test]
    fn only_the_newest_pages_of_a_site_stay_and_they_do_not_take_the_place_of_the_others() {
        let history = History::open(None, NOW);
        for index in 0..10 {
            let place = kept(&format!("https://bad.test/{index}"));
            history.visit(&place, "", By::Itself, NOW + index);
        }
        history.visit(&kept("https://old.test/"), "", By::Person, NOW - HOUR);
        history.keep_newest(&HashSet::from(["bad.test".into()]), 2, 100);
        let left = [
            "https://bad.test/9",
            "https://bad.test/8",
            "https://old.test/",
        ];
        assert_eq!(found(&history, ""), left);
        // The numbers of the pages that are gone do not count.
        let bad = HashSet::from(["bad.test".into()]);
        history.keep_newest(&bad, 2, 3);
        assert_eq!(found(&history, ""), left);
        history.keep_newest(&bad, 2, 1);
        assert_eq!(found(&history, ""), left[..1]);
    }
}
