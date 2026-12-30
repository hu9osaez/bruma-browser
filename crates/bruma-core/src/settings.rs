use std::cell::{Ref, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::address::Address;
use crate::address::inner::Inner;
use crate::address::without_password;
use crate::article::{Look, Style};
use crate::disk;
use crate::language::Language;
use crate::lasting::Lasting;
use crate::search::Engine;
use crate::sites::zooms::Zooms;
use crate::sites::{Rule, Sites};
use crate::tabs::memory;

const FILE: &str = "settings.json";
const WIDTH: f64 = 220.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// `None` follows the system.
    pub language: Option<Language>,
    pub side: Side,
    pub column_width: f64,
    /// How long a tab stays awake after its last use. `None` when only the lack of memory puts it to sleep.
    pub sleep_after: Option<Duration>,
    pub sites: Lasting<Sites>,
    pub zooms: Lasting<Zooms>,
    pub shows_bookmarks: bool,
    pub reader: Style,
    pub search: Search,
    pub home: Home,
    /// Where the weather of the new tab is. Nothing is asked for without one.
    pub city: Option<City>,
    pub was_welcomed: bool,
    /// The extensions with a button of their own in the bar, in their order. `None` until the person chooses.
    pub pinned: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Search {
    pub engine: Engine,
    /// Whether the engine gets what the person types, to complete it.
    pub suggests: bool,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            engine: Engine::default(),
            suggests: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub has_button: bool,
    /// `None` for the new tab.
    pub address: Option<String>,
    pub start: Start,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            has_button: true,
            address: None,
            start: Start::default(),
        }
    }
}

impl Home {
    pub fn goal(&self) -> Address {
        let own = self.address.as_deref().and_then(Address::from_typed);
        own.unwrap_or(Address::Inner(Inner::NewTab))
    }

    /// Takes what a person wrote, where nothing is the new tab. Returns false when it is not an address.
    pub fn go_to(&mut self, typed: &str) -> bool {
        self.address = match Address::from_typed(typed) {
            None | Some(Address::Inner(Inner::NewTab)) => None,
            Some(Address::Inner(inner)) => Some(inner.address()),
            Some(Address::Web(url)) => Some(without_password(&url)),
            Some(Address::Search(_)) => return false,
        };
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Start {
    #[default]
    LastTabs,
    Home,
}

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: None,
            side: Side::default(),
            column_width: WIDTH,
            sleep_after: Some(memory::IDLE),
            sites: Lasting::default(),
            zooms: Lasting::default(),
            shows_bookmarks: false,
            reader: Style::default(),
            search: Search::default(),
            home: Home::default(),
            city: None,
            was_welcomed: false,
            pinned: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Side {
    #[default]
    Top,
    Left,
}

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
        let kept = Self {
            file,
            now: RefCell::new(now),
        };
        kept.clean_secrets();
        Some(kept)
    }

    fn clean_secrets(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let Ok(text) = std::fs::read(file) else {
            return;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&text) else {
            return;
        };
        let had = value["home"]["address"]
            .as_str()
            .is_some_and(|address| without_password(address) != address);
        if had {
            let _ = disk::replace(file, to_json(&self.now.borrow()).to_string());
        }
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
            let _ = disk::replace(file, to_json(&now).to_string());
        }
    }
}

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
    let (reader, search, home) = (settings.reader, settings.search, &settings.home);
    let start = match home.start {
        Start::LastTabs => "last-tabs",
        Start::Home => "home",
    };
    let city = settings.city.as_ref().map(
        |city| json!({ "name": city.name, "latitude": city.latitude, "longitude": city.longitude }),
    );
    json!({
        "language": settings.language.map(Language::code),
        "tabs": {
            "side": side,
            "width": settings.column_width,
            "sleep_after": settings.sleep_after.map(|idle| idle.as_secs()),
        },
        "sites": sites,
        "zoom": settings.zooms.pairs(),
        "bookmark_bar": settings.shows_bookmarks,
        "reader": { "look": reader.look.name(), "size": reader.size_px, "serif": reader.serif },
        "search": { "engine": search.engine.name(), "suggests": search.suggests },
        "home": { "button": home.has_button, "address": home.address, "start": start },
        "city": city,
        "welcomed": settings.was_welcomed,
        "pinned": settings.pinned,
    })
}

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
    let zooms = value["zoom"].as_object().into_iter().flatten();
    let zooms = zooms.filter_map(|(site, zoom)| Some((site.clone(), zoom.as_f64()?)));
    Some(Settings {
        language: value["language"].as_str().and_then(Language::named),
        side,
        column_width: tabs["width"].as_f64().unwrap_or(WIDTH),
        sleep_after: match tabs.get("sleep_after") {
            // An earlier version did not ask.
            None => Some(memory::IDLE),
            Some(idle) => idle.as_u64().map(Duration::from_secs),
        },
        sites: Lasting::was_kept(Sites::new(pairs)),
        zooms: Lasting::was_kept(Zooms::new(zooms)),
        shows_bookmarks: value["bookmark_bar"].as_bool().unwrap_or(false),
        reader: reader(&value["reader"]),
        search: search(&value["search"]),
        home: home(&value["home"]),
        city: city(&value["city"]),
        // Whoever has this file already used Bruma.
        was_welcomed: value["welcomed"].as_bool().unwrap_or(true),
        pinned: value["pinned"].as_array().map(|ids| {
            let ids = ids.iter().filter_map(Value::as_str);
            ids.map(Into::into).collect()
        }),
    })
}

fn search(value: &Value) -> Search {
    let usual = Search::default();
    let engine = value["engine"].as_str().and_then(Engine::named);
    Search {
        engine: engine.unwrap_or(usual.engine),
        suggests: value["suggests"].as_bool().unwrap_or(usual.suggests),
    }
}

fn home(value: &Value) -> Home {
    Home {
        has_button: value["button"].as_bool().unwrap_or(true),
        address: value["address"].as_str().map(without_password),
        start: match value["start"].as_str() {
            Some("home") => Start::Home,
            _ => Start::default(),
        },
    }
}

fn city(value: &Value) -> Option<City> {
    Some(City {
        name: value["name"].as_str()?.into(),
        latitude: value["latitude"].as_f64()?,
        longitude: value["longitude"].as_f64()?,
    })
}

fn reader(value: &Value) -> Style {
    let usual = Style::default();
    let look = value["look"].as_str().and_then(Look::named);
    let style = Style {
        look: look.unwrap_or(usual.look),
        serif: value["serif"].as_bool().unwrap_or(usual.serif),
        ..usual
    };
    style.sized(value["size"].as_u64().unwrap_or(usual.size_px.into()))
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
            (now.side, now.column_width, now.sleep_after) = (Side::Left, 230.0, None);
            now.shows_bookmarks = true;
            now.language = Some(Language::English);
            let mut sites = Sites::default();
            sites.toggle("a.test", Rule::ShowsAds);
            sites.toggle("b.test", Rule::StaysAwake);
            sites.toggle("a.test", Rule::StaysAwake);
            now.sites = Lasting::was_kept(sites);
            now.zooms = Lasting::was_kept(Zooms::new([("c.test".into(), 1.21)]));
            now.reader = Style {
                look: Look::Sepia,
                serif: false,
                size_px: 23,
            };
            now.search = Search {
                engine: Engine::Ecosia,
                suggests: false,
            };
            now.home = Home {
                has_button: false,
                address: Some("a.test".into()),
                start: Start::Home,
            };
            now.city = Some(City {
                name: "Santiago".into(),
                latitude: -33.4,
                longitude: -70.7,
            });
            now.pinned = Some(vec!["abc".into()]);
        });
        let again = Kept::read(&folder).unwrap();
        assert_eq!(
            (again.now().side, again.now().column_width),
            (Side::Left, 230.0)
        );
        assert_eq!(again.now().sleep_after, None);
        assert!(again.now().shows_bookmarks);
        assert_eq!(again.now().language, Some(Language::English));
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
        assert_eq!(again.now().search, kept.now().search);
        assert_eq!(again.now().home, kept.now().home);
        assert_eq!(again.now().city, kept.now().city);
        assert_eq!(again.now().pinned, kept.now().pinned);
        assert!(!again.now().was_welcomed);
        let before = r#"{"tabs": {"side": "left"}, "sites": {}}"#;
        fs::write(folder.join(FILE), before).unwrap();
        let old = Kept::read(&folder).unwrap();
        assert_eq!(old.now().sleep_after, Some(memory::IDLE));
        assert_eq!(old.now().language, None);
        assert_eq!(
            (old.now().side, old.now().zooms.of("c.test")),
            (Side::Left, 1.0)
        );
        assert_eq!(old.now().reader, Style::default());
        assert_eq!(old.now().search, Search::default());
        assert_eq!(old.now().home, Home::default());
        assert!(old.now().was_welcomed);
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
        assert_eq!((strange.side, strange.column_width), (Side::Top, 230.0));
        assert_eq!(strange.sites.pairs(), [("a.test".into(), Rule::StaysAwake)]);
        let left = read(json!({ "side": "left" }), json!([])).unwrap();
        assert_eq!((left.side, left.column_width), (Side::Left, WIDTH));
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

    #[test]
    fn a_password_in_the_home_is_never_kept() {
        let mut home = Home::default();
        assert!(home.go_to("https://ana:pw123@a.test/path"));
        assert_eq!(home.address.as_deref(), Some("https://a.test/path"));
        let folder = std::env::temp_dir().join(format!("bruma-settings-pw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let old = r#"{"tabs":{"side":"left"},"sites":{},"home":{"button":true,"address":"https://ana:pw123@a.test/","start":"home"}}"#;
        fs::write(folder.join(FILE), old).unwrap();
        let kept = Kept::read(&folder).unwrap();
        assert_eq!(kept.now().home.address.as_deref(), Some("https://a.test/"));
        assert_eq!(kept.now().side, Side::Left);
        let text = fs::read_to_string(folder.join(FILE)).unwrap();
        assert!(!text.contains("pw123"), "{text}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_home_is_an_address_or_the_new_tab() {
        let mut home = Home::default();
        assert_eq!(home.goal(), Address::Inner(Inner::NewTab));
        for (typed, wanted) in [
            ("news.test", Some("https://news.test")),
            ("bruma://history", Some("bruma://history")),
            (" ", None),
        ] {
            assert!(home.go_to(typed));
            assert_eq!(home.address.as_deref(), wanted, "{typed}");
        }
        home.go_to("news.test");
        assert!(!home.go_to("the news"));
        assert_eq!(home.goal(), Address::Web("https://news.test".into()));
    }
}
