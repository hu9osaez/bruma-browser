//! What the person decided for all the runs.

use std::cell::{Ref, RefCell};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::article::{Look, Style};
use crate::disk;
use crate::sites::{Rule, Sites};

const FILE: &str = "settings.json";
const WIDTH: f64 = 220.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub side: Side,
    /// Of the column, that keeps it while the tabs are at the top.
    pub width: f64,
    pub sites: Sites,
    /// How the articles look in the reading mode.
    pub reader: Style,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            side: Side::default(),
            width: WIDTH,
            sites: Sites::default(),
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
    /// `None` for a folder where there are none yet.
    pub fn read(folder: &Path) -> Option<Self> {
        let file = folder.join(FILE);
        let now = disk::read(&file, from_json)?;
        Some(Self {
            file: Some(file),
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

/// `{"tabs": {"side": "top", "width": 220.0}, "sites": {"news.test": ["shows-ads"]}, "reader": {"look": "sepia", "size": 19, "serif": true}}`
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
        "tabs": { "side": side, "width": settings.width },
        "sites": sites,
        "reader": { "look": reader.look.name(), "size": reader.size, "serif": reader.serif },
    })
}

fn from_json(value: &Value) -> Option<Settings> {
    let tabs = &value["tabs"];
    let side = match tabs["side"].as_str()? {
        "top" => Side::Top,
        "left" => Side::Left,
        _ => return None,
    };
    let mut pairs = Vec::new();
    for (site, rules) in value["sites"].as_object()? {
        // A later version may have rules that this one does not know.
        let rules = rules.as_array()?.iter().filter_map(Value::as_str);
        pairs.extend(
            rules
                .filter_map(Rule::named)
                .map(|rule| (site.clone(), rule)),
        );
    }
    Some(Settings {
        side,
        width: tabs["width"].as_f64().unwrap_or(WIDTH),
        sites: Sites::new(pairs),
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

    use super::*;

    #[test]
    fn come_back_the_next_time() {
        let folder = std::env::temp_dir().join(format!("bruma-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert!(Kept::read(&folder).is_none());
        let kept = Kept::new(Some(&folder), Settings::default());
        kept.change(|now| {
            (now.side, now.width) = (Side::Left, 230.0);
            now.sites.toggle("a.test", Rule::ShowsAds);
            now.reader = Style {
                look: Look::Sepia,
                serif: false,
                size: 23,
            };
            now.sites.toggle("b.test", Rule::StaysAwake);
            now.sites.toggle("a.test", Rule::StaysAwake);
        });
        let again = Kept::read(&folder).unwrap();
        assert_eq!((again.now().side, again.now().width), (Side::Left, 230.0));
        for (host, rule, has) in [
            ("a.test", Rule::ShowsAds, true),
            ("a.test", Rule::StaysAwake, true),
            ("b.test", Rule::ShowsAds, false),
            ("b.test", Rule::StaysAwake, true),
        ] {
            assert_eq!(again.now().sites.has(host, rule), has, "{host}");
        }
        assert_eq!(again.now().reader, kept.now().reader);
        fs::write(folder.join(FILE), r#"{"tabs":{"side":"top"},"sites":{}}"#).unwrap();
        let old = Kept::read(&folder).unwrap();
        assert_eq!(old.now().reader, Style::default());
        fs::write(folder.join(FILE), "{}").unwrap();
        assert!(Kept::read(&folder).is_none());
        assert!(folder.join("settings.broken").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
