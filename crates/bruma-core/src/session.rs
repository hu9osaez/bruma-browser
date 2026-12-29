//! The file with the tabs of the last time that Bruma was open.

use std::cell::Cell;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io;
use std::path::{Path, PathBuf};

use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::{Value, json};

use crate::disk;
use crate::lasting::Lasting;
use crate::tabs::{Color, Look};

const FILE: &str = "session.json";
/// It is there from the start of a run until its first write.
const STARTING: &str = "session.starting";
pub const TAB_ICON_SIDE: usize = 32;
/// Straight-alpha BGRA pixels, never an encoded image from a site.
pub type TabIconPixels = [u8; TAB_ICON_SIDE * TAB_ICON_SIDE * 4];

/// Locks `folder`, because two runs would write over the tabs of each other. The lock lasts as long as the file is
/// open, and ends with the process. `None` when another run has it.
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
    pub tabs: Vec<Lasting<SavedTab>>,
    pub groups: Vec<Look>,
    /// Position of the tab in front. Means nothing without tabs.
    pub active: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub zoom: f64,
    /// History and scroll, as WebKit keeps them. `None` when they are not for the disk.
    pub state: Option<Vec<u8>>,
    pub icon: Option<Box<TabIconPixels>>,
    /// Position of its group in `Saved::groups`.
    pub group: Option<usize>,
    pub pinned: bool,
}

pub struct Session {
    folder: PathBuf,
    /// A hash of what the file holds, once this run wrote it. The text can be long, and nobody reads it here.
    written: Cell<Option<u64>>,
}

impl Session {
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.into(),
            written: Cell::default(),
        }
    }

    /// Returns whether the last run ended before it wrote anything. A page that takes Bruma down with it does that every time.
    pub fn start(&self) -> bool {
        let mark = self.folder.join(STARTING);
        let failed = mark.exists();
        let _ = fs::create_dir_all(&self.folder).and_then(|()| fs::write(mark, ""));
        failed
    }

    /// No tabs when there is no file, or one that makes no sense. After an error nobody may write.
    pub fn read(&self) -> io::Result<Saved> {
        let saved = disk::read(&self.folder.join(FILE), from_json)?;
        Ok(saved.unwrap_or_default())
    }

    /// Changes the file in one step, and only when it would say something else.
    pub fn write(&self, saved: &Saved) -> io::Result<()> {
        let text = to_json(saved).to_string();
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(&text);
        if self.written.get() == Some(hash) {
            return Ok(());
        }
        disk::replace(&self.folder.join(FILE), &text)?;
        self.written.set(Some(hash));
        let _ = fs::remove_file(self.folder.join(STARTING));
        Ok(())
    }
}

fn to_json(saved: &Saved) -> Value {
    let tab = |tab: &Lasting<SavedTab>| {
        json!({
            "url": tab.url,
            "title": tab.title,
            "zoom": tab.zoom,
            "state": tab.state.as_ref().map(|state| BASE64_STANDARD.encode(state)),
            "icon": tab.icon.as_ref().map(|pixels| BASE64_STANDARD.encode(&pixels[..])),
            "group": tab.group,
            "pinned": tab.pinned,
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
        let state = tab["state"].as_str();
        Some(Lasting::was_kept(SavedTab {
            url: tab["url"].as_str()?.into(),
            title: tab["title"].as_str().unwrap_or_default().into(),
            zoom: tab["zoom"].as_f64().unwrap_or(1.0),
            state: state.and_then(|state| BASE64_STANDARD.decode(state).ok()),
            icon: tab["icon"].as_str().and_then(icon_from_json),
            group: tab["group"].as_u64().map(|group| group as usize),
            pinned: tab["pinned"].as_bool().unwrap_or_default(),
        }))
    };
    let group = |look: &Value| Look {
        name: look["name"].as_str().unwrap_or_default().into(),
        color: look["color"]
            .as_str()
            .and_then(Color::named)
            .unwrap_or_default(),
        collapsed: look["collapsed"].as_bool().unwrap_or_default(),
    };
    let all = value["tabs"].as_array()?;
    let active = value["active"].as_u64().unwrap_or_default() as usize;
    let mut before = 0;
    let tabs: Vec<_> = all
        .iter()
        .enumerate()
        .filter_map(|(index, value)| {
            let saved = tab(value)?;
            before += usize::from(index < active);
            Some(saved)
        })
        .collect();
    if tabs.is_empty() && !all.is_empty() {
        return None;
    }
    let groups = value["groups"].as_array().map(Vec::as_slice);
    let groups = groups.unwrap_or_default().iter().map(group).collect();
    // The last run may have closed every tab.
    let active = before.min(tabs.len().saturating_sub(1));
    Some(Saved {
        tabs,
        groups,
        active,
    })
}

fn icon_from_json(encoded: &str) -> Option<Box<TabIconPixels>> {
    let bytes = std::mem::size_of::<TabIconPixels>();
    if encoded.len() != bytes.div_ceil(3) * 4 {
        return None;
    }
    BASE64_STANDARD
        .decode(encoded)
        .ok()?
        .into_boxed_slice()
        .try_into()
        .ok()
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
        let tab = |url: &str, state, group: Option<usize>| {
            Lasting::was_kept(SavedTab {
                url: url.into(),
                title: "«Ñ» \"1\"".into(),
                zoom: 1.1,
                state,
                icon: group
                    .is_none()
                    .then(|| Box::new([0xab; TAB_ICON_SIDE * TAB_ICON_SIDE * 4])),
                group,
                pinned: false,
            })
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
        assert_eq!(session.read().unwrap(), Saved::default());
        session.write(&saved()).unwrap();
        assert_eq!(Session::new(&folder).read().unwrap(), saved());
        let file = folder.join(FILE);
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        fs::remove_file(&file).unwrap();
        session.write(&saved()).unwrap();
        assert!(!file.exists(), "nothing new to write");
        session.write(&Saved::default()).unwrap();
        assert_eq!(session.read().unwrap(), Saved::default());
        assert!(file.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn reads_the_files_from_before_there_were_groups() {
        let old = json!({ "tabs": [{ "url": "a:", "title": "", "zoom": 1.0, "state": null }], "active": 0 });
        let saved = from_json(&old).unwrap();
        assert_eq!((saved.tabs[0].group, saved.groups), (None, vec![]));
        assert_eq!(saved.tabs[0].icon, None);
    }

    #[test]
    fn an_invalid_icon_does_not_lose_the_tab() {
        let size = std::mem::size_of::<TabIconPixels>();
        for icon in [
            "not base64".into(),
            "-".repeat(size.div_ceil(3) * 4),
            BASE64_STANDARD.encode(vec![0; size + 1]),
            BASE64_STANDARD.encode(vec![0; size - 1]),
            BASE64_STANDARD.encode(vec![0; size * 2]),
        ] {
            let mut value = to_json(&saved());
            value["tabs"][0]["icon"] = icon.into();
            let mut expected = saved();
            expected.tabs[0] = expected.tabs[0]
                .clone()
                .map(|tab| SavedTab { icon: None, ..tab });
            assert_eq!(from_json(&value), Some(expected));
        }
    }

    #[test]
    fn round_trips_pinned_tabs_and_defaults_older_tabs_to_unpinned() {
        let file = json!({
            "tabs": [{"url": "a:", "pinned": true}, {"url": "b:"}],
            "active": 1,
        });
        let saved = from_json(&file).unwrap();
        let written = to_json(&saved);
        assert_eq!(written["tabs"][0]["pinned"], true);
        assert_eq!(written["tabs"][1]["pinned"], false);
        assert_eq!(from_json(&written).unwrap(), saved);
        assert_eq!(saved.active, 1);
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
            r#"{"tabs":[{}],"active":0}"#.into(),
        ];
        for text in strange {
            assert_ne!(text, whole);
            fs::write(&file, &text).unwrap();
            assert_eq!(session.read().unwrap(), Saved::default(), "{text}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_value_that_makes_no_sense_only_loses_itself() {
        let strange = |change: fn(&mut Value)| {
            let mut value = to_json(&saved());
            change(&mut value);
            from_json(&value).unwrap()
        };
        let whole = saved();
        let without_first = strange(|v| v["tabs"][0]["url"] = 7.into());
        assert_eq!(
            (without_first.tabs, without_first.active),
            (whole.tabs[1..].to_vec(), 0)
        );
        let without_last = strange(|v| v["tabs"][1] = Value::Null);
        assert_eq!(
            (without_last.tabs, without_last.active),
            (whole.tabs[..1].to_vec(), 0)
        );
        assert_eq!(strange(|v| v["active"] = 9.into()).active, 1);
        assert_eq!(strange(|v| v["active"] = (-1).into()).active, 0);
        assert_eq!(
            strange(|v| v["tabs"][0]["state"] = "AP8".into()).tabs[0].state,
            None
        );
        assert_eq!(
            strange(|v| v["tabs"][0]["zoom"] = "big".into()).tabs[0].zoom,
            1.0
        );
        let color = strange(|v| v["groups"][0]["color"] = "gold".into());
        assert_eq!(color.groups[0].color, Color::Grey);
        assert_eq!(
            (&color.groups[0].name, color.tabs),
            (&whole.groups[0].name, whole.tabs)
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_session() {
        let folder = folder("closed");
        let session = Session::new(&folder);
        session.write(&saved()).unwrap();
        let file = folder.join(FILE);
        let allow = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        assert!(session.read().is_err());
        allow(0o600);
        assert_eq!(session.read().unwrap(), saved());
        fs::remove_dir_all(folder).unwrap();
    }
}
