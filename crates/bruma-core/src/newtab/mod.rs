//! What the new tab offers, and what the person decided for it.

pub mod background;
pub mod moment;
pub mod tiles;
pub mod weather;

use std::cell::{Cell, Ref, RefCell};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::disk;
use crate::lasting::Lasting;

use self::background::Background;
use self::tiles::Fixed;

const FILE: &str = "newtab.json";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewTab {
    pub fixed: Vec<Fixed>,
    /// The sites that the person took away.
    pub hidden: Vec<String>,
    pub background: Background,
}

/// All of it and the file that has it.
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
        Self {
            file,
            now: RefCell::new(now),
            blocked: Cell::new(blocked),
            written: Cell::new(blocked),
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

/// `{"fixed": [{"address": "https://a.test/", "name": "A"}], "hidden": ["b.test"], "background": "mist", "blocked": 7}`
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

/// A value that this version does not know only loses itself.
fn from_json(value: &Value) -> Option<(NewTab, u64)> {
    value.as_object()?;
    let list = |name: &str| value[name].as_array().into_iter().flatten();
    let fixed = list("fixed").filter_map(|fixed| {
        Some(Fixed::new(
            fixed["address"].as_str()?,
            fixed["name"].as_str()?,
        ))
    });
    let hidden = list("hidden").filter_map(|site| Some(site.as_str()?.into()));
    let background = value["background"].as_str().and_then(Background::named);
    let now = NewTab {
        fixed: fixed.collect(),
        hidden: hidden.collect(),
        background: background.unwrap_or_default(),
    };
    Some((now, value["blocked"].as_u64().unwrap_or_default()))
}

/// How many ads and trackers were stopped, for a person. `None` when there is nothing to say yet.
pub fn blocked_text(count: u64) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 anuncio o rastreador bloqueado".into()),
        _ => Some(format!(
            "{} anuncios y rastreadores bloqueados",
            with_points(count)
        )),
    }
}

/// `12.345`
fn with_points(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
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
