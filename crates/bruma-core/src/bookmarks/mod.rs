//! The pages that a person keeps, in folders, and the file that has them.
//!
//! There are always two folders, the one of the bar and the one with the rest. Nobody moves, renames or removes them.

pub mod file;
pub mod import;

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use rust_i18n::t;
use serde_json::{Value, json};

use crate::address::without_password;
use crate::disk;
use crate::history::{searchable, site, without_scheme_and_www, words};

const FILE: &str = "bookmarks.json";
/// Longer addresses hold data and not a place.
const LONGEST_ADDRESS: usize = 32_768;
const LONGEST_NAME: usize = 500;
/// How many folders can be one inside another. Whatever goes through the tree calls itself once per folder.
pub const DEEPEST: usize = 32;
const MOST_UNDOS: usize = 20;
/// Larger numbers in the file are given again. JavaScript has them exact until twice this one, which leaves room for new ones.
const LAST: u64 = 1 << 52;

/// Identifies a bookmark while it exists, in this run and in the next ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mark(u64);

pub const BAR: Mark = Mark(1);
pub const OTHER: Mark = Mark(2);

impl Mark {
    pub fn number(self) -> u64 {
        self.0
    }
}

impl From<u64> for Mark {
    fn from(number: u64) -> Self {
        Self(number)
    }
}

impl FromStr for Mark {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Mark,
    /// Empty for a page without a title.
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The address, from `address_to_keep`.
    Page(String),
    Folder(Vec<Node>),
}

/// What goes into the tree, which gives it its number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum New {
    Page { name: String, address: String },
    Folder { name: String, inside: Vec<New> },
}

impl Node {
    /// Empty for a page.
    pub fn inside(&self) -> &[Node] {
        match &self.kind {
            Kind::Folder(inside) => inside,
            Kind::Page(_) => &[],
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.kind, Kind::Folder(_))
    }

    pub fn address(&self) -> Option<&str> {
        match &self.kind {
            Kind::Page(address) => Some(address),
            Kind::Folder(_) => None,
        }
    }

    /// The name to show, which is the address for a page without a title.
    pub fn label(&self) -> &str {
        match &self.kind {
            Kind::Page(address) if self.name.is_empty() => address,
            _ => &self.name,
        }
    }

    fn find(&self, id: Mark) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.inside().iter().find_map(|node| node.find(id))
    }

    fn find_mut(&mut self, id: Mark) -> Option<&mut Node> {
        if self.id == id {
            return Some(self);
        }
        match &mut self.kind {
            Kind::Folder(inside) => inside.iter_mut().find_map(|node| node.find_mut(id)),
            Kind::Page(_) => None,
        }
    }

    /// How many folders there are from this one down.
    fn depth(&self) -> usize {
        let deepest = self.inside().iter().map(Node::depth).max();
        usize::from(self.is_folder()) + deepest.unwrap_or(0)
    }

    /// This one and everything inside, from the top.
    fn walk<'a>(&'a self, see: &mut dyn FnMut(&'a Node)) {
        see(self);
        self.inside().iter().for_each(|node| node.walk(see));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    node: Node,
    folder: Mark,
    index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    roots: [Node; 2],
    /// The number of the next bookmark. It only grows, so that a number never means something else.
    next: u64,
}

impl Default for Tree {
    fn default() -> Self {
        let root = |id, name: Cow<str>| Node {
            id,
            name: name.into(),
            kind: Kind::Folder(Vec::new()),
        };
        Self {
            roots: [
                root(BAR, t!("bookmarks.bar")),
                root(OTHER, t!("bookmarks.others")),
            ],
            next: OTHER.0 + 1,
        }
    }
}

impl Tree {
    pub fn translate_roots(&mut self) {
        for (root, new) in self.roots.iter_mut().zip(Self::default().roots) {
            root.name = new.name;
        }
    }

    pub fn roots(&self) -> &[Node; 2] {
        &self.roots
    }

    pub fn is_empty(&self) -> bool {
        self.roots.iter().all(|root| root.inside().is_empty())
    }

    pub fn get(&self, id: Mark) -> Option<&Node> {
        self.roots.iter().find_map(|root| root.find(id))
    }

    fn get_mut(&mut self, id: Mark) -> Option<&mut Node> {
        self.roots.iter_mut().find_map(|root| root.find_mut(id))
    }

    /// The folder where something is, and its position there.
    pub fn place(&self, id: Mark) -> Option<(Mark, usize)> {
        let mut place = None;
        self.walk(&mut |node| {
            let index = node.inside().iter().position(|one| one.id == id);
            place = place.or(index.map(|index| (node.id, index)));
        });
        place
    }

    fn walk<'a>(&'a self, see: &mut dyn FnMut(&'a Node)) {
        self.roots.iter().for_each(|root| root.walk(see));
    }

    /// The first bookmark of a page.
    pub fn of_address(&self, address: &str) -> Option<Mark> {
        let mut found = None;
        self.walk(&mut |node| {
            if found.is_none() && node.address() == Some(address) {
                found = Some(node.id);
            }
        });
        found
    }

    /// All the folders in their order, with how many others each one is inside of.
    pub fn folders(&self) -> Vec<(Mark, String, usize)> {
        fn add(node: &Node, level: usize, all: &mut Vec<(Mark, String, usize)>) {
            if node.is_folder() {
                all.push((node.id, node.name.clone(), level));
                node.inside()
                    .iter()
                    .for_each(|one| add(one, level + 1, all));
            }
        }
        let mut all = Vec::new();
        self.roots.iter().for_each(|root| add(root, 0, &mut all));
        all
    }

    /// The sites of all the pages, each one once.
    pub fn sites(&self) -> HashSet<&str> {
        let mut sites = HashSet::new();
        self.walk(&mut |node| sites.extend(node.address().map(site)));
        sites
    }

    /// The pages and the folders with every word of `text`, in the order of the tree.
    pub fn find(&self, text: &str) -> Vec<&Node> {
        let words = words(text);
        let mut found = Vec::new();
        self.walk(&mut |node| {
            let is_root = [BAR, OTHER].contains(&node.id);
            let all = searchable(node.address().unwrap_or_default(), &node.name);
            if !is_root && words.iter().all(|word| all.contains(word)) {
                found.push(node);
            }
        });
        found
    }

    /// The pages that somebody who typed `text` may want, each address once: first the ones with an address that starts
    /// like it.
    pub fn suggest(&self, text: &str, limit: usize) -> Vec<&Node> {
        let text = without_scheme_and_www(text.trim_start());
        if words(text).is_empty() {
            return Vec::new();
        }
        let start = searchable(text, "");
        let start = start.trim_end();
        let mut found = self.find(text);
        let mut seen = HashSet::new();
        found.retain(|node| node.address().is_some_and(|address| seen.insert(address)));
        found.sort_by_key(|node| {
            let address = node.address().unwrap_or_default();
            !searchable(address, "").starts_with(start)
        });
        found.truncate(limit);
        found
    }

    /// Puts something in a folder, at the end when nobody says where. `None` when it does not fit there.
    pub fn add(&mut self, folder: Mark, index: Option<usize>, new: New) -> Option<Mark> {
        let level = self.level(folder)?;
        let mut next = self.next;
        let node = number(new, level + 1, &mut next)?;
        let id = node.id;
        self.put(node, folder, index.unwrap_or(usize::MAX))?;
        self.next = next;
        Some(id)
    }

    /// Puts many at the end of a folder, without the ones that do not fit. It looks for the folder once: a file can have
    /// hundreds of thousands.
    pub fn add_all(&mut self, folder: Mark, all: Vec<New>) {
        let Some(level) = self.level(folder) else {
            return;
        };
        let mut next = self.next;
        let nodes: Vec<Node> = all
            .into_iter()
            .filter_map(|new| number(new, level + 1, &mut next))
            .collect();
        if let Some(Kind::Folder(inside)) = self.get_mut(folder).map(|node| &mut node.kind) {
            inside.extend(nodes);
            self.next = next;
        }
    }

    fn put(&mut self, node: Node, folder: Mark, index: usize) -> Option<()> {
        match &mut self.get_mut(folder)?.kind {
            Kind::Folder(inside) => inside.insert(index.min(inside.len()), node),
            Kind::Page(_) => return None,
        }
        Some(())
    }

    fn take(&mut self, id: Mark) -> Option<Removed> {
        let (folder, index) = self.place(id)?;
        match &mut self.get_mut(folder)?.kind {
            Kind::Folder(inside) => Some(Removed {
                node: inside.remove(index),
                folder,
                index,
            }),
            Kind::Page(_) => None,
        }
    }

    /// How many folders there are from the top to this one, itself included. `None` when it is not a folder.
    fn level(&self, folder: Mark) -> Option<usize> {
        let folders = self.folders();
        let found = folders.into_iter().find(|(id, ..)| *id == folder);
        found.map(|(.., level)| level + 1)
    }

    fn topmost_in_order(&self, ids: &[Mark]) -> Vec<Mark> {
        fn add(node: &Node, ids: &[Mark], found: &mut Vec<Mark>) {
            for one in node.inside() {
                if ids.contains(&one.id) {
                    found.push(one.id);
                } else {
                    add(one, ids, found);
                }
            }
        }
        let mut found = Vec::new();
        self.roots
            .iter()
            .for_each(|root| add(root, ids, &mut found));
        found
    }

    /// Whether `move_to` would take them there.
    pub fn can_move(&self, ids: &[Mark], folder: Mark) -> bool {
        let is_node = |id: &Mark| ![BAR, OTHER].contains(id) && self.get(*id).is_some();
        if ids.is_empty() || !ids.iter().all(is_node) {
            return false;
        }
        let ids = self.topmost_in_order(ids);
        let Some(level) = self.level(folder) else {
            return false;
        };
        let fits = |id: &Mark| {
            let node = self.get(*id);
            node.is_some_and(|node| node.find(folder).is_none() && level + node.depth() <= DEEPEST)
        };
        !ids.is_empty() && ids.iter().all(fits)
    }

    /// Moves `ids` to a folder, before what is now at `index` there, in the same order. Moves all of them or none.
    pub fn move_to(&mut self, ids: &[Mark], folder: Mark, index: usize) -> bool {
        if !self.can_move(ids, folder) {
            return false;
        }
        let ids = self.topmost_in_order(ids);
        let mut index = index;
        let mut moved = Vec::new();
        for id in ids {
            let Some(one) = self.take(id) else { continue };
            if one.folder == folder && one.index < index {
                index -= 1;
            }
            moved.push(one.node);
        }
        for (after, node) in moved.into_iter().enumerate() {
            self.put(node, folder, index.saturating_add(after));
        }
        true
    }

    /// Returns false when nothing changes. A folder needs a name.
    pub fn rename(&mut self, id: Mark, name: &str) -> bool {
        let name = one_short_line(name);
        if [BAR, OTHER].contains(&id) {
            return false;
        }
        match self.get_mut(id) {
            Some(node) if node.name != name && !(node.is_folder() && name.is_empty()) => {
                node.name = name;
                true
            }
            _ => false,
        }
    }

    /// Returns false when nothing changes. `address` comes from `address_to_keep`.
    pub fn redirect(&mut self, id: Mark, address: String) -> bool {
        match self.get_mut(id).map(|node| &mut node.kind) {
            Some(Kind::Page(old)) if *old != address => {
                *old = address;
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, ids: &[Mark]) -> Vec<Removed> {
        let ids = self.topmost_in_order(ids);
        ids.into_iter().filter_map(|id| self.take(id)).collect()
    }

    pub fn restore(&mut self, removed: Vec<Removed>) {
        for one in removed.into_iter().rev() {
            let level = self.level(one.folder);
            let fits = level.is_some_and(|level| level + one.node.depth() <= DEEPEST);
            let folder = if fits { one.folder } else { OTHER };
            self.put(one.node, folder, one.index);
        }
    }
}

/// `level` is how many folders there are from the top to this one, itself included when it is a folder.
fn number(new: New, level: usize, next: &mut u64) -> Option<Node> {
    let id = Mark(*next);
    *next += 1;
    Some(match new {
        New::Page { name, address } => Node {
            id,
            name: one_short_line(&name),
            kind: Kind::Page(address),
        },
        New::Folder { name, inside } => {
            if level > DEEPEST {
                return None;
            }
            let inside = inside.into_iter().map(|one| number(one, level + 1, next));
            Node {
                id,
                name: name_of_folder(&name),
                kind: Kind::Folder(inside.collect::<Option<_>>()?),
            }
        }
    })
}

fn name_of_folder(name: &str) -> String {
    let name = one_short_line(name);
    if name.is_empty() {
        t!("bookmarks.no_name").into()
    } else {
        name
    }
}

pub fn one_short_line(name: &str) -> String {
    let is_space = |letter: char| letter.is_whitespace() || letter.is_control();
    let words: Vec<&str> = name
        .split(is_space)
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ").chars().take(LONGEST_NAME).collect()
}

/// How a bookmark writes an address, without the user and the password that it may have.
/// `None` for what Bruma does not open from the address field, like the ones that run a script.
pub fn address_to_keep(url: &str) -> Option<String> {
    // Browsers ignore these characters in an address.
    let url: String = url.trim().replace(['\t', '\n', '\r'], "");
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let is_kept =
        ["http", "https", "file"].contains(&scheme.as_str()) && !url.contains(char::is_control);
    if !is_kept {
        return None;
    }
    let url = without_password(&format!("{scheme}://{rest}"));
    if scheme == "file" {
        return (url.len() <= LONGEST_ADDRESS).then_some(url);
    }
    // WebKit writes the address of a page like this, and the star compares the two.
    let start = scheme.len() + "://".len();
    let end = url[start..].find(['/', '?', '#']);
    let end = end.map_or(url.len(), |end| start + end);
    let (host, path) = (url[..end].to_ascii_lowercase(), &url[end..]);
    let slash = if path.starts_with('/') { "" } else { "/" };
    let kept = format!("{host}{slash}{path}");
    (end > start && kept.len() <= LONGEST_ADDRESS).then_some(kept)
}

pub struct Kept {
    /// `None` when they only last for this run.
    file: Option<PathBuf>,
    now: RefCell<Tree>,
    removed: RefCell<Vec<Vec<Removed>>>,
    /// Whether the last change is only in memory.
    is_unsaved: Cell<bool>,
    /// Whether there was a file and it made no sense, so this run began without bookmarks.
    pub was_broken: bool,
}

impl Kept {
    /// In memory without a `folder`.
    pub fn open(folder: Option<&Path>) -> Self {
        let file = folder.map(|folder| folder.join(FILE));
        let existed = file.as_ref().is_some_and(|file| file.exists());
        let mut was_broken = false;
        let (file, now) = match file.as_deref().map(|file| disk::read(file, from_json)) {
            None | Some(Ok(None)) => {
                was_broken = existed;
                (file, Tree::default())
            }
            Some(Ok(Some(now))) => (file, now),
            // It still has the bookmarks of the person, so nothing replaces it.
            Some(Err(_)) => {
                return Self {
                    is_unsaved: Cell::new(true),
                    ..Self::open(None)
                };
            }
        };
        Self {
            file,
            now: RefCell::new(now),
            removed: RefCell::default(),
            is_unsaved: Cell::default(),
            was_broken,
        }
    }

    pub fn now(&self) -> Ref<'_, Tree> {
        self.now.borrow()
    }

    /// Writes the file after `change`, unless it says that nothing changed.
    pub fn change(&self, change: impl FnOnce(&mut Tree) -> bool) -> bool {
        let is_changed = change(&mut self.now.borrow_mut());
        if is_changed && let Some(file) = &self.file {
            let text = to_json(&self.now()).to_string();
            self.is_unsaved.set(disk::replace(file, &text).is_err());
        }
        is_changed
    }

    pub fn is_unsaved(&self) -> bool {
        self.is_unsaved.get()
    }

    pub fn remove(&self, ids: &[Mark]) -> bool {
        self.change(|tree| {
            let removed = tree.remove(ids);
            let is_something = !removed.is_empty();
            if is_something {
                let mut all = self.removed.borrow_mut();
                all.push(removed);
                let old = all.len().saturating_sub(MOST_UNDOS);
                all.drain(..old);
            }
            is_something
        })
    }

    pub fn can_restore(&self) -> bool {
        !self.removed.borrow().is_empty()
    }

    /// Undoes the last deletion.
    pub fn restore(&self) -> bool {
        let Some(removed) = self.removed.borrow_mut().pop() else {
            return false;
        };
        self.change(|tree| {
            tree.restore(removed);
            true
        })
    }
}

/// `{"bar": [{"id": 3, "name": "News", "url": "https://news.test/"}], "other": [{"id": 4, "name": "Trip", "inside": []}]}`
pub fn to_json(tree: &Tree) -> Value {
    fn all(inside: &[Node]) -> Value {
        let nodes = inside.iter().map(|node| match &node.kind {
            Kind::Page(url) => json!({ "id": node.id.0, "name": node.name, "url": url }),
            Kind::Folder(inside) => {
                json!({ "id": node.id.0, "name": node.name, "inside": all(inside) })
            }
        });
        nodes.collect()
    }
    let [bar, other] = &tree.roots;
    json!({ "bar": all(bar.inside()), "other": all(other.inside()) })
}

/// Somebody may have changed the file by hand, so it takes whatever says what it is.
fn from_json(value: &Value) -> Option<Tree> {
    /// `seen` has the numbers that are taken. The ones without a good number get 0.
    fn all(value: &Value, level: usize, seen: &mut HashSet<u64>) -> Option<Vec<Node>> {
        if level > DEEPEST {
            return None;
        }
        let mut nodes = Vec::new();
        for value in value.as_array()? {
            let kind = match (value["url"].as_str(), &value["inside"]) {
                (Some(url), _) => match address_to_keep(url) {
                    Some(address) => Kind::Page(address),
                    None => continue,
                },
                (None, inside @ Value::Array(_)) => Kind::Folder(all(inside, level + 1, seen)?),
                (None, _) => continue,
            };
            let name = value["name"].as_str().unwrap_or_default();
            let id = value["id"].as_u64();
            let id = id.filter(|id| *id < LAST && seen.insert(*id));
            nodes.push(Node {
                id: Mark(id.unwrap_or(0)),
                name: match kind {
                    Kind::Page(_) => one_short_line(name),
                    Kind::Folder(_) => name_of_folder(name),
                },
                kind,
            });
        }
        Some(nodes)
    }
    fn number(nodes: &mut [Node], next: &mut u64) {
        for node in nodes {
            if node.id == Mark(0) {
                node.id = Mark(*next);
                *next += 1;
            }
            if let Kind::Folder(inside) = &mut node.kind {
                number(inside, next);
            }
        }
    }
    let mut seen = HashSet::from([0, BAR.0, OTHER.0]);
    let mut tree = Tree::default();
    for (root, name) in tree.roots.iter_mut().zip(["bar", "other"]) {
        root.kind = Kind::Folder(all(&value[name], 1, &mut seen)?);
    }
    tree.next = seen.into_iter().max()? + 1;
    for root in &mut tree.roots {
        if let Kind::Folder(inside) = &mut root.kind {
            number(inside, &mut tree.next);
        }
    }
    Some(tree)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::clean_folder;

    pub(super) fn page(name: &str) -> New {
        New::Page {
            name: name.into(),
            address: format!("https://{name}.test/"),
        }
    }

    pub(super) fn folder(name: &str, inside: Vec<New>) -> New {
        New::Folder {
            name: name.into(),
            inside,
        }
    }

    fn drawn(tree: &Tree) -> String {
        fn all(inside: &[Node]) -> String {
            let nodes = inside.iter().map(|node| match &node.kind {
                Kind::Page(_) => node.name.clone(),
                Kind::Folder(inside) => format!("{}[{}]", node.name, all(inside)),
            });
            nodes.collect::<Vec<_>>().join(" ")
        }
        let [bar, other] = tree.roots();
        format!("{} | {}", all(bar.inside()), all(other.inside()))
    }

    #[test]
    fn each_site_is_there_once() {
        let (mut tree, _) = sample();
        let address = "https://www.a.test/deep?x".into();
        let name = String::new();
        tree.add(OTHER, None, New::Page { name, address });
        let mut sites: Vec<_> = tree.sites().into_iter().collect();
        sites.sort_unstable();
        assert_eq!(sites, ["a.test", "b.test", "c.test", "d.test", "e.test"]);
    }

    /// `a f[b g[c]] d | e`
    fn sample() -> (Tree, impl Fn(&Tree, &str) -> Mark) {
        let mut tree = Tree::default();
        let inside = vec![page("b"), folder("g", vec![page("c")])];
        for new in [page("a"), folder("f", inside), page("d")] {
            tree.add(BAR, None, new).unwrap();
        }
        tree.add(OTHER, None, page("e")).unwrap();
        assert_eq!(drawn(&tree), "a f[b g[c]] d | e");
        (tree, |tree: &Tree, name: &str| {
            let mut found = None;
            tree.walk(&mut |node| {
                if node.name == name {
                    found = Some(node.id);
                }
            });
            found.unwrap_or_else(|| panic!("no {name}"))
        })
    }

    #[test]
    fn move_to_a_place_that_is_counted_before_they_leave() {
        for (names, to, index, wanted) in [
            (&["a"][..], "", 3, "f[b g[c]] d a | e"),
            (&["a"], "", 1, "a f[b g[c]] d | e"),
            (&["a"], "", 2, "f[b g[c]] a d | e"),
            (&["d"], "", 0, "d a f[b g[c]] | e"),
            (&["a", "d"], "f", 1, "f[b a d g[c]] | e"),
            (&["d", "a"], "f", 99, "f[b g[c] a d] | e"),
            (&["a", "c", "e"], "", 3, "f[b g[]] d a c e | "),
            // What is inside of a folder that moves stays there.
            (&["f", "c", "d"], "", 0, "f[b g[c]] d a | e"),
            (&["g"], "", 0, "g[c] a f[b] d | e"),
        ] {
            let (mut tree, id) = sample();
            let ids: Vec<Mark> = names.iter().map(|name| id(&tree, name)).collect();
            let to = if to.is_empty() { BAR } else { id(&tree, to) };
            assert!(tree.move_to(&ids, to, index), "{names:?}");
            assert_eq!(drawn(&tree), wanted, "{names:?} to {index}");
        }
    }

    #[test]
    fn a_folder_never_goes_into_itself_nor_anything_into_a_page() {
        let (tree, id) = sample();
        let [a, f, g] = ["a", "f", "g"].map(|name| id(&tree, name));
        for (ids, to) in [
            (&[f][..], f),
            (&[f], g),
            // None of them goes when one cannot.
            (&[a, f], g),
            (&[f], a),
            (&[a], Mark(99)),
            (&[Mark(99)], BAR),
            (&[BAR], OTHER),
            (&[a, Mark(99)], BAR),
            (&[a, BAR], OTHER),
            (&[], BAR),
        ] {
            let mut now = tree.clone();
            assert!(!now.move_to(ids, to, 0), "{ids:?} to {to:?}");
            assert_eq!(now, tree);
        }
    }

    #[test]
    fn what_is_deleted_comes_back_where_it_was() {
        let (tree, id) = sample();
        for names in [
            &["a"][..],
            &["f"],
            &["a", "d", "e"],
            &["b", "g", "c"],
            &["c"],
        ] {
            let ids: Vec<Mark> = names.iter().map(|name| id(&tree, name)).collect();
            let mut now = tree.clone();
            let removed = now.remove(&ids);
            assert!(ids.iter().all(|id| now.get(*id).is_none()), "{names:?}");
            now.restore(removed);
            assert_eq!(now, tree, "{names:?}");
        }
        // Without its folder it goes with the rest.
        let mut now = tree.clone();
        let removed = now.remove(&[id(&tree, "c")]);
        now.remove(&[id(&tree, "f")]);
        now.restore(removed);
        assert_eq!(drawn(&now), "a d | c e");
    }

    #[test]
    fn the_two_folders_stay() {
        let mut tree = Tree::default();
        assert!(tree.remove(&[BAR, OTHER]).is_empty());
        assert!(!tree.rename(BAR, "Mine"));
        assert_eq!(tree, Tree::default());
    }

    #[test]
    fn a_number_is_never_used_again() {
        let mut tree = Tree::default();
        let first = tree.add(BAR, None, page("a")).unwrap();
        let removed = tree.remove(&[first]);
        let second = tree.add(BAR, None, page("b")).unwrap();
        assert_ne!(first, second);
        tree.restore(removed);
        assert_eq!(tree.of_address("https://a.test/"), Some(first));
    }

    #[test]
    fn folders_have_a_name_and_a_limit() {
        let (mut tree, id) = sample();
        let (a, f) = (id(&tree, "a"), id(&tree, "f"));
        assert!(!tree.rename(f, " \n "));
        assert!(tree.rename(f, " Two\n words "));
        assert_eq!(tree.get(f).unwrap().name, "Two words");
        assert!(tree.rename(a, ""));
        assert_eq!(tree.get(a).unwrap().label(), "https://a.test/");
        let blank = tree.add(BAR, None, folder("\u{1}", Vec::new())).unwrap();
        assert_eq!(tree.get(blank).unwrap().name, t!("bookmarks.no_name"));
        let blank = tree.add(BAR, None, folder("\u{1}", Vec::new())).unwrap();
        assert_eq!(tree.get(blank).unwrap().name, t!("bookmarks.no_name"));

        // The two that stay count too.
        let mut deep = folder("x", Vec::new());
        for _ in 2..DEEPEST {
            deep = folder("x", vec![deep]);
        }
        assert!(
            tree.add(BAR, None, folder("y", vec![deep.clone()]))
                .is_none()
        );
        let before = tree.clone();
        assert!(tree.add(f, None, deep.clone()).is_none());
        assert_eq!(tree, before);
        let deep = tree.add(BAR, None, deep).unwrap();
        assert!(!tree.move_to(&[deep], f, 0));
        assert!(tree.move_to(&[deep], OTHER, 0));
    }

    #[test]
    fn only_addresses_that_bruma_opens_are_kept() {
        for (url, kept) in [
            ("https://a.test/x?y#z", Some("https://a.test/x?y#z")),
            ("HTTPS://A.Test", Some("https://a.test/")),
            ("http://a.test?Q=1", Some("http://a.test/?Q=1")),
            (
                " https://a.test/Caf\u{e9} \n",
                Some("https://a.test/Caf\u{e9}"),
            ),
            ("https://me:secret@a.test/", Some("https://a.test/")),
            ("file:///tmp/a.html", Some("file:///tmp/a.html")),
            ("javascript:alert(1)", None),
            ("java\nscript:alert(1)//://x", None),
            ("javascript://a.test/%0aalert(1)", None),
            ("data:text/html,<script>://", None),
            ("about:blank", None),
            ("place:sort=8", None),
            ("https://", None),
            ("https://a.test/\u{0}", None),
            ("a.test", None),
            ("", None),
        ] {
            assert_eq!(address_to_keep(url).as_deref(), kept, "{url:?}");
        }
        let long = format!("https://a.test/{}", "a".repeat(LONGEST_ADDRESS));
        assert_eq!(address_to_keep(&long), None);
        let fits = format!("https://a.test?{}", "a".repeat(LONGEST_ADDRESS - 16));
        assert_eq!(fits.len(), LONGEST_ADDRESS - 1);
        let kept = address_to_keep(&fits).unwrap();
        assert_eq!(kept.len(), LONGEST_ADDRESS);
        let too_long = format!("https://a.test?{}", "a".repeat(LONGEST_ADDRESS - 15));
        assert_eq!(too_long.len(), LONGEST_ADDRESS);
        assert_eq!(address_to_keep(&too_long), None);
    }

    #[test]
    fn finds_words_and_suggests_each_address_once() {
        let mut tree = Tree::default();
        for (name, address) in [
            ("Canción de la bruma", "https://www.musica.test/x"),
            ("Musica in the name", "https://b.test/"),
            ("The same page", "https://www.musica.test/x"),
        ] {
            let (name, address) = (name.into(), address.into());
            tree.add(OTHER, None, New::Page { name, address }).unwrap();
        }
        tree.add(BAR, None, folder("Música", Vec::new())).unwrap();
        let names = |found: Vec<&Node>| -> Vec<String> {
            found.into_iter().map(|node| node.name.clone()).collect()
        };
        assert_eq!(names(tree.find("bruma cancion")), ["Canción de la bruma"]);
        assert_eq!(names(tree.find("musica")).len(), 4);
        assert_eq!(names(tree.find("otros")).len(), 0);
        let both = ["Canción de la bruma", "Musica in the name"];
        assert_eq!(names(tree.suggest("https://www.musica", 9)), both);
        assert_eq!(names(tree.suggest("name", 9)), ["Musica in the name"]);
        assert_eq!(names(tree.suggest("musica", 1)), both[..1]);
        assert!(tree.suggest("  ", 9).is_empty());
    }

    #[test]
    fn come_back_the_next_time() {
        let place = clean_folder("bookmarks-again");
        let kept = Kept::open(Some(&place));
        let (tree, id) = sample();
        kept.change(|now| {
            *now = tree.clone();
            true
        });
        let again = Kept::open(Some(&place));
        assert_eq!(*again.now(), tree);
        again.remove(&[id(&tree, "a"), id(&tree, "g")]);
        assert_eq!(drawn(&Kept::open(Some(&place)).now()), "f[b] d | e");
        assert!(again.restore());
        assert!(!again.restore());
        assert_eq!(*Kept::open(Some(&place)).now(), tree);
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_file_that_makes_no_sense_is_kept_aside() {
        let place = clean_folder("bookmarks-broken");
        fs::create_dir_all(&place).unwrap();
        let (file, aside) = (place.join(FILE), place.join("bookmarks.broken"));
        let deep = "[{\"id\": 1, \"name\": \"\", \"inside\": ".repeat(5000);
        for text in ["", "{}", "[1", deep.as_str()] {
            fs::write(&file, text).unwrap();
            let kept = Kept::open(Some(&place));
            assert!(kept.now().is_empty() && kept.was_broken);
            assert_eq!(fs::read_to_string(&aside).unwrap(), text);
            assert!(!file.exists());
        }
        assert!(!Kept::open(Some(&place)).was_broken, "it says it once");
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_stays_and_the_person_knows() {
        let place = clean_folder("bookmarks-closed");
        fs::create_dir_all(place.join(FILE)).unwrap();
        let kept = Kept::open(Some(&place));
        let address = "https://a.test/".to_string();
        let page = New::Page {
            name: "a".into(),
            address,
        };
        assert!(kept.change(|tree| tree.add(BAR, None, page).is_some()));
        assert!(kept.is_unsaved());
        assert!(place.join(FILE).is_dir());
        assert!(!place.join("bookmarks.broken").exists());
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_bad_entry_does_not_take_the_others_with_it() {
        let text = format!(
            r#"{{"bar": [{{"id": 3, "name": "a", "url": "https://a.test/"}}, {{"id": 3, "name": "b", "inside": [{{"name": "c", "url": "https://c.test/"}}]}}, 7, {{"id": 8, "name": "d"}}], "other": [{{"id": {LAST}, "name": "e", "url": "https://e.test/"}}]}}"#
        );
        let tree = from_json(&serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(drawn(&tree), "a b[c] | e");
        let all = [BAR, OTHER].map(|root| tree.get(root).unwrap().inside());
        let inside = all[0][1].inside();
        let nodes = all.into_iter().flatten().chain(inside);
        assert_eq!(nodes.map(|node| node.id).collect::<HashSet<_>>().len(), 4);
        assert_eq!(from_json(&to_json(&tree)), Some(tree));
    }

    #[test]
    fn a_number_near_the_largest_leaves_room_for_new_ones() {
        const EXACT: u64 = 1 << 53;
        for id in [LAST - 1, EXACT - 1, EXACT, u64::MAX] {
            let text = format!(
                r#"{{"bar": [{{"id": {id}, "name": "a", "url": "https://a.test/"}}], "other": []}}"#
            );
            let mut tree = from_json(&serde_json::from_str(&text).unwrap()).unwrap();
            tree.add_all(BAR, vec![page("b"), page("c")]);
            let inside = tree.get(BAR).unwrap().inside();
            assert_eq!(inside.len(), 3);
            assert!(inside.iter().all(|node| node.id.number() < EXACT), "{id}");
        }
    }

    #[test]
    fn a_folder_without_a_name_in_the_file_gets_one() {
        let text = r#"{"bar": [{"id": 3, "name": "", "inside": []}, {"id": 4, "name": "", "url": "https://a.test/"}], "other": []}"#;
        let tree = from_json(&serde_json::from_str(text).unwrap()).unwrap();
        let names = tree.get(BAR).unwrap().inside().iter();
        let names: Vec<_> = names.map(|node| node.name.clone()).collect();
        assert_eq!(names, [t!("bookmarks.no_name").as_ref(), ""]);
    }

    #[test]
    fn a_script_in_the_file_is_not_a_bookmark() {
        let text = r#"{"bar": [{"id": 3, "name": "x", "url": "javascript:alert(1)"}, {"id": 7, "name": "y", "url": "https://a.test/"}], "other": []}"#;
        let tree = from_json(&serde_json::from_str(text).unwrap()).unwrap();
        assert_eq!(drawn(&tree), "y | ");
    }
}
