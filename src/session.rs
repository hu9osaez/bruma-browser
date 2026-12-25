//! The file with the tabs of the last time that Bruma was open.

use std::cell::RefCell;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::{Value, json};

use crate::tabs::{Color, Look};

const FILE: &str = "session.json";
const BROKEN: &str = "session.broken";
/// It is there from the start of a run until its first write.
const STARTING: &str = "session.starting";

/// Two runs would write over the tabs of each other. It lasts as long as the file is open, and ends with the process.
/// `None` when another run has `folder`.
pub fn claim(folder: &Path) -> Option<Claim> {
    let open = || {
        fs::create_dir_all(folder)?;
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("running"))
    };
    // Where nothing can be written there is nothing to lose.
    let Ok(file) = open() else {
        return Some(Claim(None));
    };
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => None,
        _ => Some(Claim(Some(file))),
    }
}

pub struct Claim(#[expect(dead_code, reason = "open, it holds the lock")] Option<File>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub tabs: Vec<SavedTab>,
    pub groups: Vec<Look>,
    /// Position of the one in front. Nothing without tabs.
    pub active: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub zoom: f64,
    /// History and scroll, as WebKit keeps them. `None` when they are not for the disk.
    pub state: Option<Vec<u8>>,
    /// Position of its group in the ones of `Saved`.
    pub group: Option<usize>,
}

pub struct Session {
    folder: PathBuf,
    /// What the file holds, once this run wrote it.
    written: RefCell<String>,
}

impl Session {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.into(),
            written: RefCell::default(),
        }
    }

    /// Returns whether the last run ended before it wrote anything. A page that takes Bruma down with it does that every time.
    pub fn start(&self) -> bool {
        let mark = self.folder.join(STARTING);
        let failed = mark.exists();
        let _ = fs::create_dir_all(&self.folder).and_then(|()| fs::write(mark, ""));
        failed
    }

    /// No tabs when there is no file. One that makes no sense gets another name, in case somebody can save something of it.
    pub fn read(&self) -> Saved {
        let file = self.folder.join(FILE);
        let Ok(text) = fs::read(&file) else {
            return Saved::default();
        };
        let saved = serde_json::from_slice(&text).ok();
        saved
            .and_then(|saved| from_json(&saved))
            .unwrap_or_else(|| {
                let _ = fs::rename(file, self.folder.join(BROKEN));
                Saved::default()
            })
    }

    /// Changes the file in one step, and only when it would say something else.
    pub fn write(&self, saved: &Saved) -> io::Result<()> {
        let text = to_json(saved).to_string();
        if *self.written.borrow() == text {
            return Ok(());
        }
        let new = self.folder.join("session.new");
        fs::create_dir_all(&self.folder)?;
        // Where somebody has been is nobody else's business.
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut file = options.open(&new)?;
        file.write_all(text.as_bytes())?;
        // Without it a power cut can leave the new name with nothing inside.
        file.sync_all()?;
        fs::rename(new, self.folder.join(FILE))?;
        self.written.replace(text);
        let _ = fs::remove_file(self.folder.join(STARTING));
        Ok(())
    }
}

fn to_json(saved: &Saved) -> Value {
    let tab = |tab: &SavedTab| {
        json!({
            "url": tab.url,
            "title": tab.title,
            "zoom": tab.zoom,
            "state": tab.state.as_ref().map(|state| BASE64_STANDARD.encode(state)),
            "group": tab.group,
        })
    };
    let group = |look: &Look| {
        json!({
            "name": look.name,
            "color": look.color.name(),
            "collapsed": look.collapsed,
        })
    };
    let tabs: Vec<_> = saved.tabs.iter().map(tab).collect();
    let groups: Vec<_> = saved.groups.iter().map(group).collect();
    json!({ "tabs": tabs, "groups": groups, "active": saved.active })
}

fn from_json(value: &Value) -> Option<Saved> {
    let tab = |tab: &Value| {
        Some(SavedTab {
            url: tab["url"].as_str()?.into(),
            title: tab["title"].as_str()?.into(),
            zoom: tab["zoom"].as_f64()?,
            state: match &tab["state"] {
                Value::Null => None,
                state => Some(BASE64_STANDARD.decode(state.as_str()?).ok()?),
            },
            group: tab["group"].as_u64().map(|group| group as usize),
        })
    };
    let group = |look: &Value| {
        Some(Look {
            name: look["name"].as_str()?.into(),
            color: Color::named(look["color"].as_str()?)?,
            collapsed: look["collapsed"].as_bool()?,
        })
    };
    let tabs = value["tabs"].as_array()?.iter();
    let tabs: Vec<_> = tabs.map(tab).collect::<Option<_>>()?;
    // The files of the first versions have none.
    let groups = value["groups"].as_array().map(Vec::as_slice);
    let groups = groups.unwrap_or_default().iter().map(group);
    let groups = groups.collect::<Option<_>>()?;
    let active = value["active"].as_u64()?.try_into().ok()?;
    // The last run may have closed every tab.
    (active < tabs.len() || tabs.is_empty()).then_some(Saved {
        tabs,
        groups,
        active,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let name = format!("bruma-session-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn saved() -> Saved {
        let tab = |url: &str, state, group| SavedTab {
            url: url.into(),
            title: "«Ñ» \"1\"".into(),
            zoom: 1.1,
            state,
            group,
        };
        Saved {
            tabs: vec![
                tab("https://a.test/?q=1#x", Some(vec![0, 255, 7]), None),
                tab("https://b.test/", None, Some(0)),
            ],
            groups: vec![Look {
                name: "«Ñ»".into(),
                color: Color::Cyan,
                collapsed: true,
            }],
            active: 1,
        }
    }

    #[test]
    fn gives_back_what_was_written_and_only_to_its_owner() {
        let folder = folder("round");
        let session = Session::new(&folder);
        assert_eq!(session.read(), Saved::default());
        session.write(&saved()).unwrap();
        assert_eq!(Session::new(&folder).read(), saved());
        let file = folder.join(FILE);
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        fs::remove_file(&file).unwrap();
        session.write(&saved()).unwrap();
        assert!(!file.exists(), "nothing new to write");
        session.write(&Saved::default()).unwrap();
        assert_eq!(session.read(), Saved::default());
        assert!(file.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn reads_the_files_from_before_there_were_groups() {
        let old = json!({ "tabs": [{ "url": "a:", "title": "", "zoom": 1.0, "state": null }], "active": 0 });
        let saved = from_json(&old).unwrap();
        assert_eq!((saved.tabs[0].group, saved.groups), (None, vec![]));
    }

    #[test]
    fn knows_when_the_last_run_ended_before_it_wrote() {
        let folder = folder("start");
        assert!(!Session::new(&folder).start());
        assert!(Session::new(&folder).start());
        Session::new(&folder).write(&saved()).unwrap();
        assert!(!Session::new(&folder).start());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_makes_no_sense_is_no_session() {
        let folder = folder("strange");
        let session = Session::new(&folder);
        session.write(&saved()).unwrap();
        let file = folder.join(FILE);
        let whole = fs::read_to_string(&file).unwrap();
        let strange = [
            whole[..whole.len() / 2].into(),
            String::new(),
            "[]".into(),
            r#"{"tabs":1,"active":0}"#.into(),
            whole.replace("\"active\":1", "\"active\":2"),
            whole.replace("\"active\":1", "\"active\":-1"),
            whole.replace("AP8H", "AP8"),
            whole.replace("\"zoom\":1.1", "\"zoom\":\"big\""),
        ];
        for text in strange {
            assert_ne!(text, whole);
            fs::write(&file, &text).unwrap();
            assert_eq!(session.read(), Saved::default(), "{text}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
