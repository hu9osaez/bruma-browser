pub mod background;
pub mod moment;
pub mod tiles;
pub mod weather;

use std::cell::{Cell, Ref, RefCell};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::address::without_password;
use crate::disk;
use crate::history::site;
use crate::language::Language;
use crate::lasting::Lasting;

use self::background::Background;
use self::tiles::Fixed;

const FILE: &str = "newtab.json";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewTab {
    pub fixed: Vec<Fixed>,
    pub hidden: Vec<String>,
    pub background: Background,
}

pub struct Kept {
    /// `None` when it only lasts for this run.
    file: Option<PathBuf>,
    now: RefCell<NewTab>,
    /// How many requests the blocking stopped, in all the runs.
    blocked: Cell<u64>,
    /// How many of them are in the file.
    written: Cell<u64>,
}

impl Kept {
    /// With a file that cannot be read, what changes in this run is not kept.
    pub fn read(folder: Option<&Path>) -> Self {
        let file = folder.map(|folder| folder.join(FILE));
        let (file, (now, blocked)) = match file.map(|file| (disk::read(&file, from_json), file)) {
            Some((Ok(read), file)) => (Some(file), read.unwrap_or_default()),
            Some((Err(_), _)) | None => (None, Default::default()),
        };
        let kept = Self {
            file,
            now: RefCell::new(now),
            blocked: Cell::new(blocked),
            written: Cell::new(blocked),
        };
        kept.clean_secrets();
        kept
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
        let list = |name: &str| value[name].as_array().into_iter().flatten();
        let had_one = |fixed: &Value| {
            let address = fixed["address"].as_str().unwrap_or_default();
            let name = fixed["name"].as_str().unwrap_or_default();
            without_password(address) != address || has_login(name, site(address))
        };
        let is_login = |hidden: &Value| hidden.as_str().is_some_and(|site| site.contains('@'));
        if list("fixed").any(had_one) || list("hidden").any(is_login) {
            let _ = disk::replace(
                file,
                to_json(&self.now.borrow(), self.blocked.get()).to_string(),
            );
        }
    }

    pub fn now(&self) -> Ref<'_, NewTab> {
        self.now.borrow()
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut NewTab) -> T) -> T {
        let before = self.now.borrow().clone();
        let result = change(&mut self.now.borrow_mut());
        if *self.now.borrow() != before {
            self.write();
        }
        result
    }

    pub fn blocked(&self) -> u64 {
        self.blocked.get()
    }

    /// Only in memory until `save_blocked`: a page can have hundreds.
    pub fn count_blocked(&self, more: Lasting<u64>) {
        self.blocked.set(self.blocked.get() + more.into_inner());
    }

    pub fn save_blocked(&self) {
        if self.blocked != self.written {
            self.write();
        }
    }

    fn write(&self) {
        if let Some(file) = &self.file {
            let text = to_json(&self.now.borrow(), self.blocked.get()).to_string();
            // When it fails the change lasts for this run.
            if disk::replace(file, &text).is_ok() {
                self.written.set(self.blocked.get());
            }
        }
    }
}

fn to_json(now: &NewTab, blocked: u64) -> Value {
    let fixed = now.fixed.iter();
    let fixed: Vec<_> = fixed
        .map(|fixed| json!({ "address": fixed.address, "name": fixed.name }))
        .collect();
    json!({
        "fixed": fixed,
        "hidden": now.hidden,
        "background": now.background.name(),
        "blocked": blocked,
    })
}

fn from_json(value: &Value) -> Option<(NewTab, u64)> {
    value.as_object()?;
    let list = |name: &str| value[name].as_array().into_iter().flatten();
    let fixed = list("fixed").filter_map(|fixed| {
        let address = fixed["address"].as_str()?;
        let raw = fixed["name"].as_str()?;
        // It is made again: with a user in the address, the automatic name had the user in it.
        let site = site(address);
        let is_automatic = raw == tiles::name_of(site, "") || has_login(raw, site);
        let name = if is_automatic { "" } else { raw };
        Some(Fixed::new(address, name))
    });
    let hidden =
        list("hidden").filter_map(|hidden| Some(site(hidden.as_str()?.rsplit('@').next()?).into()));
    let background = value["background"].as_str().and_then(Background::named);
    let now = NewTab {
        fixed: fixed.collect(),
        hidden: hidden.collect(),
        background: background.unwrap_or_default(),
    };
    Some((now, value["blocked"].as_u64().unwrap_or_default()))
}

/// Whether `name` is `site` with a user and a password before it, as in an address. A user alone can be an e-mail address
/// that somebody wrote, and an address has no spaces.
fn has_login(name: &str, site: &str) -> bool {
    let login = name
        .rsplit_once('@')
        .filter(|(_, rest)| self::site(rest) == site);
    login.is_some_and(|(login, _)| login.contains(':') && !login.contains(char::is_whitespace))
}

/// How many ads and trackers were stopped, for a person. `None` when there is nothing to say yet.
pub fn blocked_text(count: u64) -> Option<String> {
    let number = Language::current().grouped(count);
    (count > 0).then(|| many!("newtab.blocked", count, number = number))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn comes_back_the_next_time() {
        let folder = std::env::temp_dir().join(format!("bruma-newtab-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let kept = Kept::read(Some(&folder));
        kept.count_blocked(Lasting::was_kept(2));
        assert!(!folder.join(FILE).exists());
        kept.change(|now| {
            now.fixed.push(Fixed::new("https://a.test/", "A"));
            now.hidden.push("b.test".into());
            now.background = Background::Dusk;
        });
        kept.count_blocked(Lasting::was_kept(3));
        assert_eq!(Kept::read(Some(&folder)).blocked(), 2);
        kept.save_blocked();
        let again = Kept::read(Some(&folder));
        assert_eq!((&*again.now(), again.blocked()), (&*kept.now(), 5));

        let strange =
            r#"{"fixed": [7, {"address": "https://c.test/", "name": ""}], "background": "new"}"#;
        fs::write(folder.join(FILE), strange).unwrap();
        let strange = Kept::read(Some(&folder));
        assert_eq!(strange.now().fixed, [Fixed::new("https://c.test/", "C")]);
        assert_eq!(strange.now().background, Background::None);

        let secret = r#"{"fixed": [{"address": "https://ana:pw123@a.test/", "name": "ana:pw123@a.test"}], "hidden": ["b.test"], "background": "dusk", "blocked": 4}"#;
        fs::write(folder.join(FILE), secret).unwrap();
        let cleaned = Kept::read(Some(&folder));
        assert_eq!(cleaned.now().fixed, [Fixed::new("https://a.test/", "")]);
        assert_eq!(cleaned.now().hidden, ["b.test"]);
        assert_eq!(cleaned.blocked(), 4);
        let text = fs::read_to_string(folder.join(FILE)).unwrap();
        assert!(!text.contains("pw123"), "{text}");

        for (address, name, clean) in [
            ("https://ghp_token@a.test/", "Ghp_token@a", "A"),
            ("https://ana:pw@a.test/", "Mine", "Mine"),
            ("https://a.test/", "a.test", "a.test"),
            ("https://a.test/", "ana:pw123@a.test", "A"),
            ("https://a.test/", "ana@a.test", "ana@a.test"),
            ("https://a.test/", "Work: ana@a.test", "Work: ana@a.test"),
        ] {
            let old = json!({ "fixed": [{ "address": address, "name": name }] });
            fs::write(folder.join(FILE), old.to_string()).unwrap();
            let kept = Kept::read(Some(&folder));
            assert_eq!(kept.now().fixed, [Fixed::new("https://a.test/", clean)]);
            let text = fs::read_to_string(folder.join(FILE)).unwrap();
            assert!(!text.contains(":pw") && !text.contains("ghp"), "{text}");
        }
        let hidden = r#"{"hidden": ["ana:pw123@a.test", "b.test"]}"#;
        fs::write(folder.join(FILE), hidden).unwrap();
        assert_eq!(Kept::read(Some(&folder)).now().hidden, ["a.test", "b.test"]);
        let text = fs::read_to_string(folder.join(FILE)).unwrap();
        assert!(!text.contains("pw123"), "{text}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_number_is_easy_to_read() {
        assert_eq!(blocked_text(0), None);
        for (count, text) in [(999, "999"), (1000, "1.000"), (12_345_678, "12.345.678")] {
            assert!(
                blocked_text(count)
                    .unwrap()
                    .starts_with(&format!("{text} "))
            );
        }
    }
}
