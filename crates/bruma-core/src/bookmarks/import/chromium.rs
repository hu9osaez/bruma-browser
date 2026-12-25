//! Chrome and the browsers that are made from it.

use std::collections::HashSet;

use serde_json::Value;

use rust_i18n::t;

use super::{Found, Gathering, PHONE, Profile, add_folder, json};
use crate::bookmarks::New;
use crate::bookmarks::file::Imported;

/// The names of the profiles, next to their folders.
pub(super) const PROFILES: &str = "Local State";
/// A person who signed in has the second one, next to the first or in its place.
pub(super) const FILES: [&str; 2] = ["Bookmarks", "AccountBookmarks"];

/// The ones that `Local State` names. A folder that is not right next to it is not one.
pub(super) fn profiles(state: &[u8]) -> Vec<Profile> {
    let Ok(state) = serde_json::from_slice::<Value>(state) else {
        return Vec::new();
    };
    let all = state["profile"]["info_cache"].as_object();
    let all = all.into_iter().flatten();
    let all = all.filter(|(folder, _)| is_name(folder));
    all.map(|(folder, about)| {
        let name = about["name"].as_str().filter(|name| !name.is_empty());
        Profile {
            folder: folder.clone(),
            name: name.map(String::from),
            is_usual: name.is_none() || about["is_using_default_name"] == true,
        }
    })
    .collect()
}

/// Of something that is in a folder, and not a way out of it.
pub(super) fn is_name(folder: &str) -> bool {
    !folder.is_empty() && !folder.starts_with('.') && !folder.contains(['/', '\0'])
}

/// `None` when it is not a file with bookmarks.
pub(super) fn read(files: &[Vec<u8>]) -> Option<Imported> {
    let mut gathering = Gathering::new();
    let (mut bar, mut other, mut phone) = (Vec::new(), Vec::new(), Vec::new());
    let (mut is_one, mut is_partial) = (false, false);
    for file in files {
        let value = json(file).unwrap_or_default();
        let roots = &value["roots"];
        if !roots.is_object() {
            is_partial = true;
            continue;
        }
        is_one = true;
        for (root, all) in [
            ("bookmark_bar", &mut bar),
            ("other", &mut other),
            ("synced", &mut phone),
        ] {
            // The two files can have the same.
            let before: HashSet<New> = all.iter().cloned().collect();
            let new = gathering.gather(inside(&roots[root]), inside).into_iter();
            all.extend(new.filter(|new| !before.contains(new)));
        }
        // Opera has its own folders in this one.
        let own = roots["custom_root"].as_object().into_iter().flatten();
        for (_, folder) in own.filter(|(name, _)| *name != "trash") {
            other.extend(gathering.gather(inside(folder), inside));
        }
    }
    add_folder(&mut other, &t!(PHONE), phone);
    is_one.then_some(Imported {
        bar,
        other,
        is_partial,
        ..gathering.all
    })
}

fn inside(folder: &Value) -> impl Iterator<Item = Found<&Value>> {
    let all = folder["children"].as_array().into_iter().flatten();
    all.map(|node| {
        let name = node["name"].as_str().unwrap_or_default().into();
        match (node["type"].as_str(), node["url"].as_str()) {
            (Some("url"), Some(url)) => Found::Page {
                name,
                url: url.into(),
            },
            (Some("folder"), _) => Found::Folder { name, inside: node },
            _ => Found::Nothing,
        }
    })
}

#[cfg(test)]
mod tests {
    use std::thread;

    use serde_json::json;

    use super::super::tests::drawn;
    use super::*;

    fn page(name: &str) -> Value {
        json!({ "type": "url", "name": name, "url": format!("https://{name}.test/"), "guid": "x" })
    }

    fn file(bar: Value, other: Value, synced: Value) -> Vec<u8> {
        let root = |inside| json!({ "type": "folder", "name": "x", "children": inside });
        let roots =
            json!({ "bookmark_bar": root(bar), "other": root(other), "synced": root(synced) });
        json!({ "checksum": "x", "roots": roots, "version": 1 })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn reads_the_folders_that_only_opera_has() {
        let root = |inside| json!({ "type": "folder", "name": "x", "children": inside });
        let own = json!({ "speedDial": root(json!([page("a")])), "trash": root(json!([page("b")])), "unsorted": root(json!([page("c")])) });
        let file = json!({ "roots": { "bookmark_bar": root(json!([])), "custom_root": own } });
        let read = read(&[file.to_string().into_bytes()]).unwrap();
        assert_eq!(
            drawn(&read.other),
            "a <https://a.test/>, c <https://c.test/>"
        );
    }

    #[test]
    fn reads_the_three_folders_of_the_file() {
        let folder = json!({ "type": "folder", "name": "f", "children": [page("b")] });
        let empty = json!({ "type": "folder", "name": "empty", "children": [] });
        let script = json!({ "type": "url", "name": "s", "url": "javascript:alert(1)" });
        let own = file(
            json!([page("a"), folder, script]),
            json!([page("c"), empty]),
            json!([page("d")]),
        );
        let read = read(&[own]).unwrap();
        assert_eq!(
            drawn(&read.bar),
            "a <https://a.test/>, f [b <https://b.test/>]"
        );
        let other = "c <https://c.test/>, Marcadores del teléfono [d <https://d.test/>]";
        assert_eq!(drawn(&read.other), other);
        assert_eq!((read.pages, read.skipped, read.is_cut), (4, 1, false));
    }

    #[test]
    fn the_file_of_the_account_adds_what_the_other_one_has_not() {
        let own = file(json!([page("a")]), json!([]), json!([]));
        let account = file(json!([page("a"), page("b")]), json!([page("c")]), json!([]));
        let read = read(&[own, account]).unwrap();
        assert!(!read.is_partial);
        assert_eq!(drawn(&read.bar), "a <https://a.test/>, b <https://b.test/>");
        assert_eq!(drawn(&read.other), "c <https://c.test/>");
    }

    #[test]
    fn says_when_only_one_of_its_two_files_is_good() {
        let good = || file(json!([page("a")]), json!([]), json!([]));
        let broken = || b"{ half".to_vec();
        for files in [
            [broken(), good()],
            [good(), broken()],
            [b"{}".to_vec(), good()],
        ] {
            let read = read(&files).unwrap();
            assert_eq!((read.pages, read.is_partial), (1, true));
        }
        assert_eq!(read(&[broken(), broken()]), None);
    }

    #[test]
    fn a_folder_can_be_hundreds_of_folders_deep() {
        let deep = || {
            let mut all = page("a");
            for _ in 0..480 {
                all = json!({ "type": "folder", "name": "f", "children": [all] });
            }
            let read = read(&[file(json!([all]), json!([]), json!([]))]).unwrap();
            assert_eq!((read.pages, read.is_cut), (1, false));
        };
        // Bruma reads in its first thread, which has this much for the calls. The one of a test has a quarter.
        let first = thread::Builder::new().stack_size(8 << 20);
        first.spawn(deep).unwrap().join().unwrap();
    }

    #[test]
    fn something_else_is_not_a_file_with_bookmarks() {
        let deep = "[".repeat(200_000);
        for bytes in ["", "{}", "[]", "{\"roots\": 7}", "\u{0}\u{1}", &deep] {
            assert_eq!(read(&[bytes.as_bytes().to_vec()]), None);
        }
        let strange = json!({ "roots": { "bookmark_bar": { "children": [7, null, {}, { "type": "url" }, { "type": 3 }] } } });
        let read = read(&[strange.to_string().into_bytes()]).unwrap();
        assert_eq!((read.pages, read.skipped), (0, 0));
    }

    #[test]
    fn a_profile_has_its_name_and_its_folder_is_never_somewhere_else() {
        let state = json!({ "profile": { "info_cache": {
            "Default": { "name": "Tu Chrome", "is_using_default_name": true },
            "Profile 1": { "name": "Trabajo", "is_using_default_name": false },
            "Profile 2": {},
            "../../Secrets": { "name": "a" },
            "..": { "name": "b" },
            "/etc": { "name": "c" },
        } } });
        let profile = |folder: &str, name: Option<&str>, is_usual| Profile {
            folder: folder.into(),
            name: name.map(String::from),
            is_usual,
        };
        assert_eq!(
            profiles(state.to_string().as_bytes()),
            [
                profile("Default", Some("Tu Chrome"), true),
                profile("Profile 1", Some("Trabajo"), false),
                profile("Profile 2", None, true),
            ]
        );
        for text in ["", "{}", "[1]", "{\"profile\": {\"info_cache\": []}}"] {
            assert_eq!(profiles(text.as_bytes()), []);
        }
    }
}
