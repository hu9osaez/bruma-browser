//! What the person decided for all the runs.

use std::cell::{Ref, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::article::{Look, Style};
use crate::disk;
use crate::lasting::Lasting;
use crate::sites::zooms::Zooms;
use crate::sites::{Rule, Sites};
use crate::tabs::memory;

const FILE: &str = "settings.json";
const WIDTH: f64 = 220.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub side: Side,
    /// Of the column, that keeps it while the tabs are at the top.
    pub width: f64,
    /// How long a tab stays awake after its last use. `None` when only the lack of memory puts it to sleep.
    pub sleep_after: Option<Duration>,
    pub sites: Lasting<Sites>,
    pub zooms: Lasting<Zooms>,
    /// Whether the bar with the bookmarks is in the window.
    pub shows_bookmarks: bool,
    /// How the articles look in the reading mode.
    pub reader: Style,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            side: Side::default(),
            width: WIDTH,
            sleep_after: Some(memory::IDLE),
            sites: Lasting::default(),
            zooms: Lasting::default(),
            shows_bookmarks: false,
            reader: Style::default(),
        }
    }
}

/// Where the tabs are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Side {
    /// Over the address.
    #[default]
    Top,
    /// In a column.
    Left,
}

/// The settings and the file that has them.
pub struct Kept {
    /// `None` when they only last for this run.
    file: Option<PathBuf>,
    now: RefCell<Settings>,
}

impl Kept {
    /// `None` for a folder where there are none yet. With a file that cannot be read the ones of this run are not kept.
    pub fn read(folder: &Path) -> Option<Self> {
        let file = folder.join(FILE);
        let (file, now) = match disk::read(&file, from_json) {
            Ok(now) => (Some(file), now?),
            Err(_) => (None, Settings::default()),
        };
        Some(Self {
            file,
            now: RefCell::new(now),
        })
    }

    pub fn new(folder: Option<&Path>, settings: Settings) -> Self {
        let kept = Self {
            file: folder.map(|folder| folder.join(FILE)),
            now: RefCell::default(),
        };
        kept.change(|now| *now = settings);
        kept
    }

    pub fn now(&self) -> Ref<'_, Settings> {
        self.now.borrow()
    }

    pub fn change(&self, change: impl FnOnce(&mut Settings)) {
        let mut now = self.now.borrow_mut();
        let before = now.clone();
        change(&mut now);
        if let Some(file) = &self.file
            && *now != before
        {
            // When it fails the change lasts for this run.
            let _ = disk::replace(file, &to_json(&now).to_string());
        }
    }
}

/// `{"tabs": {"side": "top", "width": 220.0, "sleep_after": 300}, "sites": {"news.test": ["shows-ads"]}, "zoom": {"news.test": 1.21}, "bookmark_bar": false, "reader": {"look": "sepia", "size": 19, "serif": true}}`
fn to_json(settings: &Settings) -> Value {
    let mut sites = Map::new();
    for (site, rule) in settings.sites.pairs() {
        let rules = sites.entry(site).or_insert_with(|| json!([]));
        let rules = rules.as_array_mut().expect("every site has a list");
        rules.push(rule.name().into());
    }
    let side = match settings.side {
        Side::Top => "top",
        Side::Left => "left",
    };
    let reader = settings.reader;
    json!({
        "tabs": {
            "side": side,
            "width": settings.width,
            "sleep_after": settings.sleep_after.map(|idle| idle.as_secs()),
        },
        "sites": sites,
        "zoom": settings.zooms.pairs(),
        "bookmark_bar": settings.shows_bookmarks,
        "reader": { "look": reader.look.name(), "size": reader.size, "serif": reader.serif },
    })
}

/// A later version may have values that this one does not know. Each one loses only itself.
fn from_json(value: &Value) -> Option<Settings> {
    let (tabs, sites) = (&value["tabs"], value["sites"].as_object());
    if !tabs.is_object() && sites.is_none() {
        return None;
    }
    let side = match tabs["side"].as_str() {
        Some("left") => Side::Left,
        _ => Side::default(),
    };
    let mut pairs = Vec::new();
    for (site, rules) in sites.into_iter().flatten() {
        let rules = rules.as_array().into_iter().flatten();
        let rules = rules.filter_map(Value::as_str);
        pairs.extend(
            rules
                .filter_map(Rule::named)
                .map(|rule| (site.clone(), rule)),
        );
    }
    // The first versions had none.
    let zooms = value["zoom"].as_object().into_iter().flatten();
    let zooms = zooms.filter_map(|(site, zoom)| Some((site.clone(), zoom.as_f64()?)));
    Some(Settings {
        side,
        width: tabs["width"].as_f64().unwrap_or(WIDTH),
        sleep_after: match tabs.get("sleep_after") {
            // An earlier version did not ask.
            None => Some(memory::IDLE),
            Some(idle) => idle.as_u64().map(Duration::from_secs),
        },
        sites: Lasting::was_kept(Sites::new(pairs)),
        zooms: Lasting::was_kept(Zooms::new(zooms)),
        shows_bookmarks: value["bookmark_bar"].as_bool().unwrap_or(false),
        reader: reader(&value["reader"]),
    })
}

/// The files of the first versions have none.
fn reader(value: &Value) -> Style {
    let usual = Style::default();
    let look = value["look"].as_str().and_then(Look::named);
    let style = Style {
        look: look.unwrap_or(usual.look),
        serif: value["serif"].as_bool().unwrap_or(usual.serif),
        ..usual
    };
    style.sized(value["size"].as_u64().unwrap_or(usual.size.into()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn come_back_the_next_time() {
        let folder = std::env::temp_dir().join(format!("bruma-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert!(Kept::read(&folder).is_none());
        let kept = Kept::new(Some(&folder), Settings::default());
        kept.change(|now| {
            (now.side, now.width, now.sleep_after) = (Side::Left, 230.0, None);
            now.shows_bookmarks = true;
            let mut sites = Sites::default();
            sites.toggle("a.test", Rule::ShowsAds);
            sites.toggle("b.test", Rule::StaysAwake);
            sites.toggle("a.test", Rule::StaysAwake);
            now.sites = Lasting::was_kept(sites);
            now.zooms = Lasting::was_kept(Zooms::new([("c.test".into(), 1.21)]));
            now.reader = Style {
                look: Look::Sepia,
                serif: false,
                size: 23,
            };
        });
        let again = Kept::read(&folder).unwrap();
        assert_eq!((again.now().side, again.now().width), (Side::Left, 230.0));
        assert_eq!(again.now().sleep_after, None);
        assert!(again.now().shows_bookmarks);
        for (host, rule, has) in [
            ("a.test", Rule::ShowsAds, true),
            ("a.test", Rule::StaysAwake, true),
            ("b.test", Rule::ShowsAds, false),
            ("b.test", Rule::StaysAwake, true),
        ] {
            assert_eq!(again.now().sites.has(host, rule), has, "{host}");
        }
        assert_eq!(again.now().reader, kept.now().reader);
        assert_eq!(again.now().zooms, kept.now().zooms);
        let before = r#"{"tabs": {"side": "left"}, "sites": {}}"#;
        fs::write(folder.join(FILE), before).unwrap();
        let old = Kept::read(&folder).unwrap();
        assert_eq!(old.now().sleep_after, Some(memory::IDLE));
        assert_eq!(
            (old.now().side, old.now().zooms.of("c.test")),
            (Side::Left, 1.0)
        );
        assert_eq!(old.now().reader, Style::default());
        fs::write(folder.join(FILE), "{}").unwrap();
        assert!(Kept::read(&folder).is_none());
        assert!(folder.join("settings.broken").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_value_that_makes_no_sense_only_loses_itself() {
        let read = |tabs, sites| from_json(&json!({ "tabs": tabs, "sites": sites }));
        let rules = json!({ "a.test": ["new", 7, "stays-awake"], "b.test": 1 });
        let strange = read(json!({ "side": "bottom", "width": 230.0 }), rules).unwrap();
        assert_eq!((strange.side, strange.width), (Side::Top, 230.0));
        assert_eq!(strange.sites.pairs(), [("a.test".into(), Rule::StaysAwake)]);
        let left = read(json!({ "side": "left" }), json!([])).unwrap();
        assert_eq!((left.side, left.width), (Side::Left, WIDTH));
    }

    #[test]
    fn a_file_that_cannot_be_read_stays_as_it_was() {
        let name = format!("bruma-settings-closed-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        let toggle = |kept: Kept, host| {
            kept.change(|now| {
                let mut sites = now.sites.clone().into_inner();
                sites.toggle(host, Rule::ShowsAds);
                now.sites = Lasting::was_kept(sites);
            });
            assert!(kept.now().sites.has(host, Rule::ShowsAds));
        };
        toggle(Kept::new(Some(&folder), Settings::default()), "a.test");
        let file = folder.join(FILE);
        let whole = fs::read(&file).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        toggle(Kept::read(&folder).unwrap(), "b.test");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), whole);
        fs::remove_dir_all(folder).unwrap();
    }
}
