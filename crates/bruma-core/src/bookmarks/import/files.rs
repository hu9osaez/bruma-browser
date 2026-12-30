//! Which browsers there are, where their files are, and how to read one without touching it.
//!
//! macOS can keep other apps out of these folders. Only trying to open a file says it.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::iter;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::{Profile, arc, chromium, firefox, safari};
use crate::bookmarks::file::{Imported, LARGEST_FILE};
use crate::bookmarks::one_short_line;
use crate::disk::OWNER_ONLY;

/// `O_NONBLOCK` and `O_NOFOLLOW`. A pipe does not make this wait, and a link does not make it read a file of somewhere else.
const OPEN_FLAGS: i32 = 0x4 | 0x100;
/// The database of Firefox also has years of history.
const LARGEST_DATABASE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct Browser {
    pub name: &'static str,
    pub bundle_id: &'static str,
    /// Relative to the home folder.
    pub folder: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Chromium,
    Arc,
    Firefox,
    Safari,
}

const fn browser(
    name: &'static str,
    app: &'static str,
    folder: &'static str,
    kind: Kind,
) -> Browser {
    Browser {
        name,
        bundle_id: app,
        folder,
        kind,
    }
}

pub static BROWSERS: [Browser; 13] = [
    browser("Safari", "com.apple.Safari", "Library/Safari", Kind::Safari),
    browser(
        "Chrome",
        "com.google.Chrome",
        "Library/Application Support/Google/Chrome",
        Kind::Chromium,
    ),
    browser(
        "Chrome Beta",
        "com.google.Chrome.beta",
        "Library/Application Support/Google/Chrome Beta",
        Kind::Chromium,
    ),
    browser(
        "Chrome Dev",
        "com.google.Chrome.dev",
        "Library/Application Support/Google/Chrome Dev",
        Kind::Chromium,
    ),
    browser(
        "Chrome Canary",
        "com.google.Chrome.canary",
        "Library/Application Support/Google/Chrome Canary",
        Kind::Chromium,
    ),
    browser(
        "Firefox",
        "org.mozilla.firefox",
        "Library/Application Support/Firefox",
        Kind::Firefox,
    ),
    browser(
        "Brave",
        "com.brave.Browser",
        "Library/Application Support/BraveSoftware/Brave-Browser",
        Kind::Chromium,
    ),
    browser(
        "Edge",
        "com.microsoft.edgemac",
        "Library/Application Support/Microsoft Edge",
        Kind::Chromium,
    ),
    browser(
        "Arc",
        "company.thebrowser.Browser",
        "Library/Application Support/Arc",
        Kind::Arc,
    ),
    browser(
        "Vivaldi",
        "com.vivaldi.Vivaldi",
        "Library/Application Support/Vivaldi",
        Kind::Chromium,
    ),
    browser(
        "Opera",
        "com.operasoftware.Opera",
        "Library/Application Support/com.operasoftware.Opera",
        Kind::Chromium,
    ),
    browser(
        "Opera GX",
        "com.operasoftware.OperaGX",
        "Library/Application Support/com.operasoftware.OperaGX",
        Kind::Chromium,
    ),
    browser(
        "Chromium",
        "org.chromium.Chromium",
        "Library/Application Support/Chromium",
        Kind::Chromium,
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub browser: &'static Browser,
    pub label: String,
    /// `None` when macOS does not let Bruma see them.
    files: Option<Vec<PathBuf>>,
    /// One of its files could not be read.
    is_partial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unread {
    /// macOS does not let Bruma see the file.
    Closed,
    Malformed,
}

pub fn look_in_home(home: &Path) -> Vec<Source> {
    let all = BROWSERS.iter();
    all.flat_map(|browser| look_in(browser, &home.join(browser.folder)))
        .collect()
}

/// The profiles of a browser with something to bring, when its folder is `folder`.
pub fn look_in(browser: &'static Browser, folder: &Path) -> Vec<Source> {
    let mut all = Vec::new();
    let mut is_closed = false;
    for profile in profiles(browser.kind, folder) {
        let own = folder.join(&profile.folder);
        let names = browser.kind.files_by_importance().iter();
        let files: Vec<_> = names
            .map(|name| own.join(name))
            .map(|file| (see(&file), file))
            .collect();
        let profile_closed = files.iter().any(|(seen, _)| *seen == Seen::Closed);
        is_closed |= profile_closed;
        // The log of Firefox alone says nothing, but Chrome can have only its second file.
        let is_enough = files[0].0 == Seen::Open || browser.kind == Kind::Chromium;
        let files = files.into_iter().filter(|(seen, _)| *seen == Seen::Open);
        let files: Vec<_> = files.map(|(_, file)| file).collect();
        if is_enough && !files.is_empty() {
            all.push((profile, files, profile_closed));
        }
    }
    let is_alone = all.len() == 1;
    let mut sources: Vec<Source> = Vec::new();
    for (profile, files, is_partial) in all {
        let name = profile.name.unwrap_or(profile.folder);
        let name = one_short_line(&name);
        let label = if name.is_empty() || is_alone && profile.is_usual {
            browser.name.into()
        } else {
            format!("{} ({name})", browser.name)
        };
        let is_taken = |label: &str| sources.iter().any(|source| source.label == label);
        let mut numbered = (2..).map(|number| format!("{label} {number}"));
        let label = if is_taken(&label) {
            numbered.find(|label| !is_taken(label)).expect("no end")
        } else {
            label
        };
        sources.push(Source {
            browser,
            label,
            files: Some(files),
            is_partial,
        });
    }
    if sources.is_empty() && is_closed {
        sources.push(Source {
            browser,
            label: browser.name.into(),
            files: None,
            is_partial: false,
        });
    }
    sources
}

impl Kind {
    fn files_by_importance(self) -> &'static [&'static str] {
        match self {
            Self::Chromium => &chromium::FILES,
            Self::Arc => &[arc::FILE],
            Self::Firefox => &[firefox::FILE, firefox::LOG],
            Self::Safari => &[safari::FILE],
        }
    }
}

/// Where the bookmarks can be. The folder itself is one of them: Opera has no profiles, and a person who chooses the folder
/// can choose the one of a profile.
fn profiles(kind: Kind, folder: &Path) -> Vec<Profile> {
    let list = |name| read_all(&folder.join(name)).unwrap_or_default();
    let mut all = match kind {
        Kind::Chromium => chromium::profiles(&list(chromium::PROFILES)),
        Kind::Firefox => firefox::profiles(&String::from_utf8_lossy(&list(firefox::PROFILES))),
        Kind::Arc | Kind::Safari => Vec::new(),
    };
    let usual = |folder: String| Profile {
        folder,
        name: None,
        is_usual: true,
    };
    if all.is_empty() && kind == Kind::Chromium {
        all.extend(guessed_chromium_folders().map(usual));
    }
    all.push(usual(String::new()));
    all
}

fn guessed_chromium_folders() -> impl Iterator<Item = String> {
    iter::once("Default".into()).chain((1..=20).map(|number| format!("Profile {number}")))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    Open,
    Closed,
    Missing,
}

fn see(file: &Path) -> Seen {
    match open(file, u64::MAX) {
        Ok(_) => Seen::Open,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => Seen::Closed,
        Err(_) => Seen::Missing,
    }
}

/// Opens a file that has up to `largest` bytes, and nothing that is not a file.
fn open(file: &Path, largest: u64) -> io::Result<File> {
    let mut how = OpenOptions::new();
    let file = how.read(true).custom_flags(OPEN_FLAGS).open(file)?;
    let about = file.metadata()?;
    let is_good = about.is_file() && about.len() <= largest;
    is_good
        .then_some(file)
        .ok_or_else(|| ErrorKind::InvalidData.into())
}

fn read_all(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let most = LARGEST_FILE as u64;
    // It can grow while it is read.
    open(file, most)?.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

struct Copies(PathBuf);

impl Drop for Copies {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Copies {
    fn new(temporary: &Path) -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("bruma-import-{}-{number}", std::process::id());
        let folder = temporary.join(name);
        // It fails when there is something with the name, which could be of somebody else.
        DirBuilder::new().mode(0o700).create(&folder)?;
        Ok(Self(folder))
    }

    fn add(&self, file: &Path, largest: u64) -> io::Result<PathBuf> {
        let mut from = open(file, largest)?.take(largest);
        let copy = self
            .0
            .join(file.file_name().ok_or(ErrorKind::InvalidInput)?);
        // Copies only the content. With its flags, the copy of a locked file could not be deleted.
        let mut new = OpenOptions::new();
        let mut new = new
            .write(true)
            .create_new(true)
            .mode(OWNER_ONLY)
            .open(&copy)?;
        io::copy(&mut from, &mut new)?;
        Ok(copy)
    }
}

impl Source {
    pub fn is_closed(&self) -> bool {
        self.files.is_none()
    }

    /// The database of Firefox is read from a copy in a folder of its own inside of `temporary`. The others stay in memory:
    /// macOS protects their folder, and not that one.
    pub fn read(&self, temporary: &Path) -> Result<Imported, Unread> {
        let files = self.files.as_ref().ok_or(Unread::Closed)?;
        let read = || {
            let all = || -> io::Result<Vec<Vec<u8>>> {
                files.iter().map(|file| read_all(file)).collect()
            };
            Ok(match self.browser.kind {
                Kind::Chromium => chromium::read(&all()?),
                Kind::Arc => arc::read(&all()?[0]),
                Kind::Safari => safari::read(&all()?[0]),
                Kind::Firefox => {
                    let copies = Copies::new(temporary)?;
                    let own = files.iter().map(|file| copies.add(file, LARGEST_DATABASE));
                    let own = own.collect::<io::Result<Vec<_>>>()?;
                    firefox::read(&own[0])
                }
            })
        };
        match read() {
            Ok(imported) => imported
                .map(|mut imported| {
                    imported.is_partial |= self.is_partial;
                    imported
                })
                .ok_or(Unread::Malformed),
            Err(error) if io::Error::kind(&error) == ErrorKind::PermissionDenied => {
                Err(Unread::Closed)
            }
            Err(_) => Err(Unread::Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;

    use rusqlite::Connection;
    use serde_json::{Value, json};

    use super::super::tests::drawn;
    use super::*;

    struct Home(PathBuf);

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Home {
        fn new(name: &str) -> Self {
            let name = format!("bruma-home-{name}-{}", std::process::id());
            let home = Self(std::env::temp_dir().join(name));
            let _ = fs::remove_dir_all(&home.0);
            fs::create_dir_all(home.0.join("tmp")).unwrap();
            home
        }

        fn write(&self, file: &str, text: impl AsRef<[u8]>) -> PathBuf {
            let file = self.0.join("Library").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            file
        }

        fn labels(&self) -> Vec<String> {
            let all = look_in_home(&self.0).into_iter();
            all.map(|source| source.label).collect()
        }

        fn read(&self, label: &str) -> Result<Imported, Unread> {
            let all = look_in_home(&self.0);
            let own = all.iter().find(|source| source.label == label).unwrap();
            let read = own.read(&self.0.join("tmp"));
            assert_eq!(fs::read_dir(self.0.join("tmp")).unwrap().count(), 0);
            read
        }
    }

    const CHROME: &str = "Application Support/Google/Chrome";

    fn bookmarks(name: &str) -> String {
        let page = json!({ "type": "url", "name": name, "url": "https://a.test/" });
        json!({ "roots": { "bookmark_bar": { "children": [page] } } }).to_string()
    }

    fn state(profiles: Value) -> String {
        json!({ "profile": { "info_cache": profiles } }).to_string()
    }

    #[test]
    fn a_file_that_macos_refuses_is_said_to_be_missing() {
        let home = Home::new("refused");
        home.write(&format!("{CHROME}/Default/Bookmarks"), bookmarks("own"));
        let refused = home.write(
            &format!("{CHROME}/Default/AccountBookmarks"),
            bookmarks("account"),
        );
        for (mode, pages, is_partial) in [(0o000, 1, true), (0o600, 2, false)] {
            fs::set_permissions(&refused, Permissions::from_mode(mode)).unwrap();
            let read = home.read("Chrome").unwrap();
            assert_eq!((read.pages, read.is_partial), (pages, is_partial));
        }
    }

    #[test]
    fn lists_each_profile_with_something_by_its_name() {
        let home = Home::new("profiles");
        assert_eq!(home.labels(), [""; 0]);
        home.write(&format!("{CHROME}/Default/Bookmarks"), bookmarks("a"));
        assert_eq!(home.labels(), ["Chrome"]);
        let one = json!({ "Default": { "name": "Tu Chrome", "is_using_default_name": true }, "Profile 1": { "name": "Trabajo" }, "Profile 2": { "name": "Trabajo" }, "Profile 3": { "name": "Nada" } });
        home.write(&format!("{CHROME}/Local State"), state(one));
        assert_eq!(home.labels(), ["Chrome"]);
        home.write(
            &format!("{CHROME}/Profile 1/AccountBookmarks"),
            bookmarks("b"),
        );
        home.write(&format!("{CHROME}/Profile 2/Bookmarks"), bookmarks("c"));
        let opera = "Application Support/com.operasoftware.Opera/Bookmarks";
        home.write(opera, bookmarks("d"));
        let all = [
            "Chrome (Tu Chrome)",
            "Chrome (Trabajo)",
            "Chrome (Trabajo) 2",
            "Opera",
        ];
        assert_eq!(home.labels(), all);
        for (label, name) in all.iter().zip(["a", "b", "c", "d"]) {
            let read = home.read(label).unwrap();
            assert_eq!(drawn(&read.bar), format!("{name} <https://a.test/>"));
        }
    }

    #[test]
    fn the_last_bookmarks_of_an_open_firefox_are_there_and_its_files_stay_as_they_were() {
        let home = Home::new("firefox");
        let folder = "Application Support/Firefox";
        let list =
            "[Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/x.default-release\n";
        home.write(&format!("{folder}/profiles.ini"), list);
        let file = home.write(
            &format!("{folder}/Profiles/x.default-release/places.sqlite"),
            "",
        );
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
            CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT);
            CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INT, fk INT, parent INT, position INT, title TEXT, guid TEXT);
            INSERT INTO moz_places VALUES (1, 'https://a.test/');
            INSERT INTO moz_bookmarks VALUES (3, 2, NULL, 1, 1, '', 'toolbar_____'), (4, 1, 1, 3, 0, 'a', 'x');",
        )
        .unwrap();
        let everything = || {
            let all = fs::read_dir(file.parent().unwrap()).unwrap();
            let mut all: Vec<_> = all
                .map(|entry| entry.unwrap().path())
                .map(|file| (file.clone(), fs::read(file).unwrap()))
                .collect();
            all.sort();
            all
        };
        let before = everything();
        assert_eq!(home.labels(), ["Firefox"]);
        assert_eq!(home.read("Firefox").unwrap().pages, 1);
        assert_eq!(everything(), before);
        drop(db);
    }

    #[test]
    fn a_locked_file_is_read() {
        let home = Home::new("locked");
        let file = home.write(&format!("{CHROME}/Default/Bookmarks"), bookmarks("a"));
        let lock = |flag| {
            let done = Command::new("chflags").arg(flag).arg(&file).status();
            assert!(done.unwrap().success());
        };
        lock("uchg");
        let read = home.read("Chrome");
        lock("nouchg");
        assert_eq!(drawn(&read.unwrap().bar), "a <https://a.test/>");
    }

    #[test]
    fn a_folder_that_macos_closes_is_there_but_closed() {
        let home = Home::new("closed");
        let chrome = home.write(&format!("{CHROME}/Default/Bookmarks"), bookmarks("a"));
        let chrome = chrome.parent().unwrap().parent().unwrap().to_path_buf();
        let safari = home.write("Safari/Bookmarks.plist", "bplist00");
        let close = |file: &Path, mode| {
            fs::set_permissions(file, Permissions::from_mode(mode)).unwrap();
        };
        close(&chrome, 0o000);
        close(&safari, 0o000);
        let all = look_in_home(&home.0);
        assert_eq!(home.labels(), ["Safari", "Chrome"]);
        assert!(all.iter().all(Source::is_closed));
        assert_eq!(home.read("Chrome"), Err(Unread::Closed));
        close(&chrome, 0o700);
        close(&safari, 0o600);
        assert!(!look_in_home(&home.0).iter().any(Source::is_closed));
        assert_eq!(home.read("Safari"), Err(Unread::Malformed));

        // It can close between the list and the reading.
        let own = look_in_home(&home.0).remove(1);
        close(&chrome.join("Default/Bookmarks"), 0o000);
        assert_eq!(own.read(&home.0.join("tmp")), Err(Unread::Closed));
    }

    #[test]
    fn what_is_not_a_file_is_never_opened() {
        let home = Home::new("pipe");
        let file = home.write(&format!("{CHROME}/Default/Bookmarks"), "");
        fs::remove_file(&file).unwrap();
        let made = Command::new("/usr/bin/mkfifo").arg(&file).status();
        assert!(made.unwrap().success());
        home.write("Application Support/Arc/StorableSidebar.json/x", "");
        assert_eq!(home.labels(), [""; 0]);
    }

    #[test]
    fn a_link_does_not_bring_a_file_of_somewhere_else() {
        let home = Home::new("link");
        let secret = home.write("secret", bookmarks("a"));
        let file = home.write(&format!("{CHROME}/Default/Bookmarks"), "");
        fs::remove_file(&file).unwrap();
        symlink(&secret, &file).unwrap();
        assert_eq!(home.labels(), [""; 0]);
    }

    #[test]
    fn a_file_that_is_too_large_is_not_copied() {
        let home = Home::new("large");
        let file = home.write(&format!("{CHROME}/Default/Bookmarks"), "");
        // It has no bytes on the disk.
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_len(LARGEST_FILE as u64 + 1)
            .unwrap();
        assert_eq!(home.read("Chrome"), Err(Unread::Malformed));
    }
}
