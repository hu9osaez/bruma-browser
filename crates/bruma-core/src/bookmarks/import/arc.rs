//! The sidebar of Arc, where the tabs that stay are its bookmarks. A list there has names and values by turns: what an
//! element says is about the next one.

use std::collections::HashMap;

use serde_json::Value;

use super::{Found, Gathering, Table, add_folder, name_or};
use crate::bookmarks::file::Imported;

pub(super) const FILE: &str = "StorableSidebar.json";

/// `None` when it is not a file of Arc.
pub(super) fn read(file: &[u8]) -> Option<Imported> {
    let value: Value = serde_json::from_slice(file).ok()?;
    let parts = value["sidebar"]["containers"].as_array()?;
    let global = parts.iter().position(|part| part.get("global").is_some())?;
    let own = parts.get(global + 1)?;
    let mut table = table(own["items"].as_array()?);
    let mut gathering = Gathering::new();
    let mut spaces = Vec::new();
    let all = own["spaces"].as_array().into_iter().flatten();
    for space in all.filter(|space| space.is_object()) {
        let mut inside = Vec::new();
        for list in pinned(space) {
            inside.extend(gathering.gather(table.open(list), |id| table.open(id)));
        }
        let name = space["title"].as_str().unwrap_or_default().into();
        spaces.push((name_or(name, "bookmarks.space"), inside));
    }
    spaces.retain(|(_, inside)| !inside.is_empty());
    let mut other = Vec::new();
    match spaces.len() {
        // The name of the only space says nothing.
        1 => other = spaces.remove(0).1,
        _ => spaces
            .into_iter()
            .for_each(|(name, inside)| add_folder(&mut other, &name, inside)),
    }
    Some(Imported {
        other,
        ..gathering.all
    })
}

/// The lists with the tabs that stay. The ones that are only open are not bookmarks.
fn pinned(space: &Value) -> impl Iterator<Item = &str> {
    let lists = space["newContainerIDs"].as_array().map(Vec::as_slice);
    let pairs = lists.unwrap_or(&[]).windows(2);
    let pinned = pairs.filter(|pair| pair[0].get("pinned").is_some());
    pinned.filter_map(|pair| pair[1].as_str())
}

fn table(items: &[Value]) -> Table<&str> {
    // Each folder knows the order of what it has, and the list of items has none.
    let mut order = HashMap::new();
    for item in items {
        let inside = item["childrenIds"].as_array().into_iter().flatten();
        for (index, id) in inside.filter_map(Value::as_str).enumerate() {
            order.entry(id).or_insert(index);
        }
    }
    let mut items: Vec<_> = items
        .iter()
        .filter_map(|item| Some((item["id"].as_str()?, item)))
        .collect();
    items.sort_by_key(|(id, _)| order.get(id).copied().unwrap_or(usize::MAX));
    let mut table = Table::new();
    for (id, item) in items {
        let Some(parent) = item["parentID"].as_str() else {
            continue;
        };
        let tab = &item["data"]["tab"];
        let own = item["title"].as_str().filter(|title| !title.is_empty());
        let name = own.or(tab["savedTitle"].as_str()).unwrap_or_default();
        let name = name.into();
        let found = match tab["savedURL"].as_str() {
            Some(url) => Found::Page {
                name,
                url: url.into(),
            },
            None => Found::Folder { name, inside: id },
        };
        table.add(parent, found);
    }
    table
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::tests::drawn;
    use super::*;

    fn tab(id: &str, parent: &str, title: Value) -> Value {
        let tab = json!({ "savedTitle": format!("saved {id}"), "savedURL": format!("https://{id}.test/") });
        json!({ "id": id, "parentID": parent, "title": title, "data": { "tab": tab } })
    }

    fn folder(id: &str, parent: &str, inside: Value) -> Value {
        json!({ "id": id, "parentID": parent, "title": id, "childrenIds": inside, "data": { "list": {} } })
    }

    fn space(title: &str, pinned: &str) -> Value {
        json!({ "title": title, "newContainerIDs": [{ "unpinned": {} }, "open", { "pinned": {} }, pinned] })
    }

    fn file(spaces: Value, items: Value) -> Vec<u8> {
        let own = json!({ "spaces": spaces, "items": items });
        json!({ "sidebar": { "containers": [{ "global": {} }, own] } })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn each_space_is_a_folder_with_its_pinned_tabs() {
        let items = json!([
            "b", tab("b", "one", Value::Null),
            "a", tab("a", "one", json!("Mine")),
            "f", folder("f", "one", json!(["c"])),
            "c", tab("c", "f", Value::Null),
            "one", { "id": "one", "childrenIds": ["a", "f", "b"] },
            "d", tab("d", "two", Value::Null),
            "e", tab("e", "open", Value::Null),
        ]);
        let spaces = json!(["1", space("Casa", "one"), "2", space("Trabajo", "two")]);
        let both = read(&file(spaces, items.clone())).unwrap();
        assert_eq!(
            drawn(&both.other),
            "Casa [Mine <https://a.test/>, f [saved c <https://c.test/>], saved b <https://b.test/>], Trabajo [saved d <https://d.test/>]"
        );
        assert_eq!((both.pages, both.bar.len()), (4, 0));
        let one = read(&file(json!([space("Casa", "two")]), items)).unwrap();
        assert_eq!(drawn(&one.other), "saved d <https://d.test/>");
    }

    #[test]
    fn two_folders_inside_of_each_other_have_an_end() {
        let items = json!([
            folder("one", "f", json!(["f"])),
            folder("f", "one", json!(["one"])),
            folder("f", "f", json!([])),
            tab("a", "f", Value::Null),
        ]);
        let read = read(&file(json!([space("s", "one")]), items)).unwrap();
        assert_eq!(drawn(&read.other), "f [saved a <https://a.test/>]");
    }

    #[test]
    fn something_else_is_not_a_file_of_arc() {
        for text in [
            "",
            "{}",
            "{\"sidebar\": {\"containers\": [{\"global\": 1}]}}",
            "{\"sidebar\": {\"containers\": [{}, {\"items\": []}]}}",
        ] {
            assert_eq!(read(text.as_bytes()), None, "{text}");
        }
    }
}
