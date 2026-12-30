//! The folder with the installed extensions, and the index that says which they are.
//!
//! Each package has a folder of its own that never changes. The index names the ones in use, and it changes in one step,
//! so a failure at any point leaves what was installed before.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::package::{Id, Offer, Package};

const INDEX: &str = "extensions.json";
/// The index that nobody could read, when an extension was installed after that.
const BROKEN: &str = "extensions.broken.json";
/// What the names of the package folders start with. Nothing else in the library is Bruma's to remove.
const PACKAGE: &str = "package-";

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Its `permissions` and `sites` are the ones that the person granted until now.
    pub package: Package,
    /// Name of its folder.
    pub folder: String,
    pub on: bool,
}

pub struct Library {
    folder: PathBuf,
}

impl Library {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The installed extensions in the order in which they were installed. Removes the packages that nobody uses.
    pub fn open(&self) -> Vec<Record> {
        let entries = self.entries();
        let records: Vec<_> = entries.iter().flatten().filter_map(from_json).collect();
        // An index that cannot be read whole says nothing about what is unused, and neither does the one that came after it.
        let is_whole = entries.is_some_and(|entries| entries.len() == records.len());
        if !is_whole || self.folder.join(BROKEN).exists() {
            return records;
        }
        let folders = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for folder in folders {
            let name = folder.file_name().to_string_lossy().into_owned();
            if name.starts_with(PACKAGE) && !records.iter().any(|record| record.folder == name) {
                self.discard(&name);
            }
        }
        records
    }

    fn entries(&self) -> Option<Vec<Value>> {
        let index: Value = serde_json::from_slice(&fs::read(self.folder.join(INDEX)).ok()?).ok()?;
        index["extensions"].as_array().cloned()
    }

    /// Keeps the entries that this version does not understand, unless the same extension is in `records`.
    pub fn write<'a>(&self, records: impl Iterator<Item = &'a Record>) -> io::Result<()> {
        let mut records: Vec<_> = records.map(to_json).collect();
        let index = self.folder.join(INDEX);
        let entries = self.entries();
        if entries.is_none() && index.exists() {
            fs::rename(&index, self.folder.join(BROKEN))?;
        }
        for entry in entries.into_iter().flatten() {
            let is_there = records.iter().any(|record| record["id"] == entry["id"]);
            if from_json(&entry).is_none() && !is_there {
                records.push(entry);
            }
        }
        let new = self.folder.join("extensions.new");
        fs::create_dir_all(&self.folder)?;
        fs::write(&new, json!({ "extensions": records }).to_string())?;
        fs::rename(new, index)
    }

    /// A name that no package has had.
    pub fn new_folder(&self) -> String {
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        format!("{PACKAGE}{}", time.unwrap_or_default().as_nanos())
    }

    pub fn path(&self, folder: &str) -> PathBuf {
        self.folder.join(folder)
    }

    pub fn discard(&self, folder: &str) {
        // What stays goes away the next time that the library opens.
        let path = self.path(folder);
        let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
    }
}

fn to_json(record: &Record) -> Value {
    let package = &record.package;
    let offered = package.offered.iter().map(|offer| match &offer.sites {
        None => json!(offer.file),
        Some(sites) => json!({ "file": offer.file, "sites": sites }),
    });
    let offered: Vec<_> = offered.collect();
    json!({
        "id": package.id.as_str(),
        "signed": package.is_signed,
        "name": package.name,
        "version": package.version,
        "permissions": package.permissions,
        "sites": package.sites,
        "icon": package.icon,
        "offered": offered,
        "folder": record.folder,
        "on": record.on,
    })
}

fn from_json(value: &Value) -> Option<Record> {
    let text = |key: &str| value[key].as_str().map(String::from);
    let texts = |list: &Value| {
        let list = list.as_array()?.iter();
        list.map(|text| text.as_str().map(String::from))
            .collect::<Option<Vec<_>>>()
    };
    // Bruma wrote only the file until 26-12-2026, and with it any site can open it.
    let offer = |offer: &Value| match offer.as_str() {
        Some(file) => Some(Offer {
            file: file.into(),
            sites: None,
        }),
        None => Some(Offer {
            file: offer["file"].as_str()?.into(),
            sites: Some(texts(&offer["sites"])?),
        }),
    };
    let offered = value["offered"].as_array()?.iter().map(offer);
    Some(Record {
        package: Package {
            id: Id::parse(value["id"].as_str()?)?,
            is_signed: value["signed"] == true,
            name: text("name")?,
            version: text("version")?,
            permissions: texts(&value["permissions"])?,
            sites: texts(&value["sites"])?,
            icon: text("icon"),
            offered: offered.collect::<Option<_>>()?,
        },
        folder: text("folder").filter(|name| is_package(name))?,
        on: value["on"].as_bool()?,
    })
}

/// The index is a file that anybody can edit, and `discard` removes what it names.
fn is_package(name: &str) -> bool {
    name.starts_with(PACKAGE) && Path::new(name).components().count() == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_is_installed_and_removes_the_rest() {
        let folder = std::env::temp_dir().join(format!("bruma-library-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let library = Library::new(folder.clone());
        assert_eq!(library.open(), []);

        let record = |id: &str, on| Record {
            package: Package {
                id: Id::parse(&id.repeat(32)).unwrap(),
                name: "«Ñ»".into(),
                version: "1".into(),
                permissions: vec!["tabs".into()],
                sites: vec!["<all_urls>".into()],
                icon: Some("a.png".into()),
                is_signed: on,
                offered: vec![
                    Offer {
                        file: "a/*".into(),
                        sites: None,
                    },
                    Offer {
                        file: "b".into(),
                        sites: Some(vec!["*://a.com/*".into()]),
                    },
                ],
            },
            folder: format!("package-{id}"),
            on,
        };
        let records = [record("b", true), record("a", false)];
        library.write(records.iter()).unwrap();
        for name in ["package-a", "package-b", "package-old", "home"] {
            fs::create_dir(folder.join(name)).unwrap();
        }
        assert_eq!(library.open(), records);
        assert!(folder.join("package-a").exists() && folder.join("home").exists());
        assert!(!folder.join("package-old").exists());
        fs::write(folder.join(INDEX), "{").unwrap();
        assert_eq!(library.open(), []);
        assert!(folder.join("package-a").exists());
        library.write(records[..1].iter()).unwrap();
        assert_eq!(library.open(), records[..1]);
        assert!(folder.join("package-a").exists());
        assert_eq!(fs::read(folder.join(BROKEN)).unwrap(), b"{");
        fs::remove_file(folder.join(BROKEN)).unwrap();

        let mut bad = to_json(&records[0]);
        bad.as_object_mut().unwrap().remove("on");
        let index = json!({ "extensions": [bad, to_json(&records[1])] });
        fs::write(folder.join(INDEX), index.to_string()).unwrap();
        for _ in 0..2 {
            assert_eq!(library.open(), records[1..]);
            assert!(folder.join("package-a").exists() && folder.join("package-b").exists());
            library.write(records[1..].iter()).unwrap();
        }
        // Installed again, it takes the place of the entry that nobody understood.
        library.write(records.iter()).unwrap();
        assert_eq!(library.open(), records);

        let mut old = to_json(&records[0]);
        old["offered"] = json!(["a/*"]);
        old.as_object_mut().unwrap().remove("signed");
        let read = from_json(&old).unwrap().package;
        assert!(!read.is_signed);
        assert_eq!(read.offered, records[0].package.offered[..1]);

        let mut outside = to_json(&records[0]);
        outside["folder"] = "package-/../../home".into();
        assert_eq!(from_json(&outside), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
