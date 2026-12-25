//! What other browsers keep as bookmarks: which files, in which folders, and how to read each kind.
//!
//! All of it comes from outside, so every reader stops at the same limits, and none of them follows a folder into itself.

mod arc;
mod chromium;
pub mod files;
mod firefox;
mod safari;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::vec::IntoIter;

use serde_json::{Deserializer, Value};

use self::files::Unread;
use crate::bookmarks::file::Imported;
use crate::bookmarks::{BAR, DEEPEST, Mark, New, Node, OTHER, Tree, address_to_keep, clean};

/// Leaves room for "Otros marcadores", for the folder of the browser and for the one of its bar.
const LEVELS: usize = DEEPEST - 3;
/// How many things a reader looks at. Nobody has as many, and a file that says one thing many times over ends here.
const MOST: usize = 100_000;
/// How many bytes all their names and addresses have. A small file can say the same long address many times.
const TEXT: usize = 16 * 1024 * 1024;
/// What Chrome and Firefox bring from the phone of the person.
const PHONE: &str = "Marcadores del teléfono";
const NO_NAME: &str = "Carpeta sin nombre";

/// One in the list of a browser.
#[derive(Debug, PartialEq)]
struct Profile {
    /// From the folder of the browser, unless it begins with a slash.
    folder: String,
    name: Option<String>,
    /// Whether the browser made up the name.
    is_usual: bool,
}

/// One thing in a folder, as a reader finds it. `K` is how the reader finds what a folder has.
enum Found<K> {
    Page {
        name: String,
        url: String,
    },
    Folder {
        name: String,
        inside: K,
    },
    /// Something else, which still took time to look at.
    Nothing,
}

/// Puts together what a reader finds.
struct Gathering {
    all: Imported,
    left: usize,
    text: usize,
}

impl Gathering {
    fn new() -> Self {
        Self {
            all: Imported::default(),
            left: MOST,
            text: TEXT,
        }
    }

    /// Everything from `first` down. Whatever is too deep goes to the last folder that fits, and an empty folder is left
    /// out. It never calls itself, because a file can be deeper than the stack.
    fn gather<'a, K, I: Iterator<Item = Found<K>> + 'a>(
        &mut self,
        first: impl Iterator<Item = Found<K>> + 'a,
        mut inside: impl FnMut(K) -> I,
    ) -> Vec<New> {
        type Waiting<'a, K> = Box<dyn Iterator<Item = Found<K>> + 'a>;
        // Each one that is open has its name, or `None` when it is too deep to be a folder.
        let mut open: Vec<(Option<String>, Waiting<K>)> = vec![(None, Box::new(first))];
        // What the ones with a name have. The first one is the answer.
        let mut folders = vec![Vec::new()];
        while let Some((_, waiting)) = open.last_mut() {
            let mut next = waiting.next();
            if next.is_some() && !self.can_take(next.as_ref()) {
                self.all.is_cut = true;
                next = None;
            }
            match next {
                Some(Found::Nothing) => (),
                Some(Found::Page { name, url }) => match address_to_keep(&url) {
                    Some(address) => {
                        self.all.pages += 1;
                        let page = New::Page { name, address };
                        folders.last_mut().expect("the first one").push(page);
                    }
                    None => self.all.skipped += 1,
                },
                Some(Found::Folder { name, inside: key }) => {
                    let name = (folders.len() <= LEVELS).then_some(name);
                    if name.is_some() {
                        folders.push(Vec::new());
                    }
                    open.push((name, Box::new(inside(key))));
                }
                None => {
                    if let Some((Some(name), _)) = open.pop() {
                        let inside = folders.pop().expect("one for each name");
                        let all = folders.last_mut().expect("the first one");
                        add_folder(all, &name_or(name, NO_NAME), inside);
                    }
                }
            }
        }
        folders.pop().expect("the first one")
    }

    fn can_take<K>(&mut self, found: Option<&Found<K>>) -> bool {
        let text = match found {
            Some(Found::Page { name, url }) => name.len() + url.len(),
            Some(Found::Folder { name, .. }) => name.len(),
            Some(Found::Nothing) | None => 0,
        };
        let can = self.left > 0 && self.text >= text;
        if can {
            self.left -= 1;
            self.text -= text;
        } else {
            self.left = 0;
        }
        can
    }
}

fn name_or(name: String, usual: &str) -> String {
    match name.trim() {
        "" => usual.into(),
        _ => name,
    }
}

/// Reads JSON where a folder can be inside of hundreds of others. The usual limit is about 60 of them, because the reader
/// calls itself for each one.
fn json(file: &[u8]) -> Option<Value> {
    /// A folder is two: itself and the list of what it has.
    const DEEPEST: usize = 1000;
    let (mut level, mut is_text, mut bytes) = (0_usize, false, file.iter());
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => is_text = !is_text,
            b'\\' if is_text => _ = bytes.next(),
            b'[' | b'{' if !is_text => level += 1,
            b']' | b'}' if !is_text => level = level.saturating_sub(1),
            _ => (),
        }
        if level > DEEPEST {
            return None;
        }
    }
    let mut reader = Deserializer::from_slice(file);
    reader.disable_recursion_limit();
    let mut all = reader.into_iter();
    let value = all.next()?.ok()?;
    all.next().is_none().then_some(value)
}

/// Adds a folder to `all`, unless it is empty.
fn add_folder(all: &mut Vec<New>, name: &str, inside: Vec<New>) {
    if !inside.is_empty() {
        let name = name.into();
        all.push(New::Folder { name, inside });
    }
}

/// For the browsers that say of each thing in which folder it is. Each folder can be opened once, so that two of them
/// inside of each other have an end.
struct Table<K>(HashMap<K, Vec<Found<K>>>);

impl<K: Eq + Hash> Table<K> {
    fn new() -> Self {
        Self(HashMap::new())
    }

    fn add(&mut self, parent: K, found: Found<K>) {
        self.0.entry(parent).or_default().push(found);
    }

    fn open(&mut self, folder: K) -> IntoIter<Found<K>> {
        self.0.remove(&folder).unwrap_or_default().into_iter()
    }
}

/// Where the bookmarks of a browser went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// The person had none, so they are where they were in the other browser.
    Same,
    /// In the folder of that browser, inside of "Otros marcadores".
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Put {
    pub place: Place,
    pub added: usize,
    /// How many pages were already kept, here or in the folder of another browser.
    pub repeated: usize,
}

/// The folder for what comes from `browser`.
pub fn folder_name(browser: &str) -> String {
    clean(&format!("Importado de {browser}"))
}

/// Adds what is not there yet. A page that is already kept stays only where it is, because the person may have moved it
/// since the last time. One that `is_alone` can take the place that it had, but two of them would get mixed there.
pub fn put(imported: Imported, browser: &str, is_alone: bool, tree: &mut Tree) -> Put {
    let Imported { bar, mut other, .. } = imported;
    if is_alone && tree.is_empty() {
        let added = count(&bar) + count(&other);
        tree.add_all(BAR, bar);
        tree.add_all(OTHER, other);
        return Put {
            place: Place::Same,
            added,
            repeated: 0,
        };
    }
    if !bar.is_empty() {
        let name = tree.roots()[0].name.clone();
        other.insert(0, New::Folder { name, inside: bar });
    }
    let all = count(&other);
    let kept: HashSet<String> = {
        let mut kept = HashSet::new();
        tree.walk(&mut |node| kept.extend(node.address().map(String::from)));
        kept
    };
    let mut added = 0;
    walk(&other, &mut |address| {
        added += usize::from(!kept.contains(address))
    });
    if added > 0 {
        let folder = New::Folder {
            name: folder_name(browser),
            inside: other,
        };
        merge(tree, OTHER, vec![folder], &kept);
    }
    Put {
        place: Place::Folder,
        added,
        repeated: all - added,
    }
}

/// What happened with one browser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// `is_cut` says that there were more than what Bruma takes.
    Put {
        put: Put,
        is_cut: bool,
        /// How many have an address that is not a page.
        skipped: usize,
        /// Whether one of the files of the browser could not be read.
        is_partial: bool,
    },
    Empty {
        skipped: usize,
        is_partial: bool,
    },
    Unread(Unread),
}

/// What to tell the person after the import, one line for each browser and where to find the bookmarks.
pub fn report(all: &[(String, Outcome)]) -> String {
    let mut lines: Vec<String> = all
        .iter()
        .map(|(name, outcome)| line(name, *outcome))
        .collect();
    let mut places = all.iter().filter_map(|(name, outcome)| match outcome {
        Outcome::Put { put, .. } if put.added > 0 => Some((name, put.place)),
        _ => None,
    });
    lines.extend(match (places.next(), places.next()) {
        (None, _) => None,
        (Some((_, Place::Same)), _) => Some("Conservan las carpetas que tenían.".into()),
        (Some((name, Place::Folder)), None) => Some(format!(
            "Están en la carpeta «{}», dentro de «Otros marcadores».",
            folder_name(name)
        )),
        _ => Some("Cada navegador tiene su carpeta dentro de «Otros marcadores».".into()),
    });
    lines.join("\n")
}

fn line(name: &str, outcome: Outcome) -> String {
    let said = match outcome {
        Outcome::Put {
            put,
            is_cut,
            skipped,
            is_partial,
        } => {
            let new: String = match (put.added, put.repeated) {
                (0, _) => "ya tenías todos sus marcadores".into(),
                (1, 0) => "llegó 1 marcador".into(),
                (added, 0) => format!("llegaron {added} marcadores"),
                (1, repeated) => format!("1 nuevo y {repeated} que ya tenías"),
                (added, repeated) => format!("{added} nuevos y {repeated} que ya tenías"),
            };
            let cut = if is_cut {
                ". Tiene más de los que caben, y el resto quedó fuera"
            } else {
                ""
            };
            let skipped = match skipped {
                0 => String::new(),
                1 => ". Uno quedó fuera porque su dirección no es una página".into(),
                _ => format!(". {skipped} quedaron fuera porque sus direcciones no son páginas"),
            };
            let partial = if is_partial {
                ". Uno de sus archivos está dañado, y lo que tenía quedó fuera"
            } else {
                ""
            };
            new + cut + &skipped + partial
        }
        Outcome::Empty {
            is_partial: true, ..
        } => "uno de sus archivos está dañado, y en el otro no hay marcadores".into(),
        Outcome::Empty { skipped: 0, .. } => "no tiene marcadores".into(),
        Outcome::Empty { .. } => "ninguno de sus marcadores es una página".into(),
        Outcome::Unread(Unread::Closed) => "macOS no deja que Bruma los lea".into(),
        Outcome::Unread(Unread::Strange) => {
            "no se pudieron leer. Cierra ese navegador y vuelve a intentarlo".into()
        }
    };
    format!("{name}: {said}.")
}

fn count(all: &[New]) -> usize {
    let one = |new: &New| match new {
        New::Page { .. } => 1,
        New::Folder { inside, .. } => count(inside),
    };
    all.iter().map(one).sum()
}

/// Calls `see` with the address of each page, from the top.
fn walk<'a>(all: &'a [New], see: &mut dyn FnMut(&'a str)) {
    for new in all {
        match new {
            New::Page { address, .. } => see(address),
            New::Folder { inside, .. } => walk(inside, see),
        }
    }
}

fn without(all: Vec<New>, kept: &HashSet<String>) -> Vec<New> {
    let left = all.into_iter().filter_map(|new| match new {
        New::Page { ref address, .. } => (!kept.contains(address)).then_some(new),
        New::Folder { name, inside } => {
            let inside = without(inside, kept);
            (!inside.is_empty()).then_some(New::Folder { name, inside })
        }
    });
    left.collect()
}

/// Adds what is not in `kept`. A folder that is already there gets what the new one has.
fn merge(tree: &mut Tree, folder: Mark, all: Vec<New>, kept: &HashSet<String>) {
    let there = tree.get(folder).map(|node| node.inside()).unwrap_or(&[]);
    let same = already_there(there, &all);
    let mut new = Vec::new();
    for (one, same) in all.into_iter().zip(same) {
        match (one, same) {
            (New::Folder { inside, .. }, Some(same)) => merge(tree, same, inside, kept),
            (one, _) => new.push(one),
        }
    }
    tree.add_all(folder, without(new, kept));
}

/// Which folder of `there` each one of `all` is. The name says it when only one has it. Two next to each other can have
/// the same name, and then it is the one with the most pages in common, or none.
fn already_there(there: &[Node], all: &[New]) -> Vec<Option<Mark>> {
    /// How many folders with the same name and the same page are looked at. Nobody has as many.
    const TWINS: usize = 16;
    let mut named: HashMap<&str, Vec<Mark>> = HashMap::new();
    let mut with: HashMap<(&str, &str), Vec<Mark>> = HashMap::new();
    for node in there.iter().filter(|node| node.is_folder()) {
        named.entry(&node.name).or_default().push(node.id);
        node.walk(&mut |page| {
            if let Some(address) = page.address() {
                let twins = with.entry((&node.name, address)).or_default();
                if twins.len() < TWINS && twins.last() != Some(&node.id) {
                    twins.push(node.id);
                }
            }
        });
    }
    let folders: Vec<_> = all
        .iter()
        .enumerate()
        .filter_map(|(index, new)| match new {
            New::Folder { name, inside } => Some((index, clean(name), inside)),
            New::Page { .. } => None,
        })
        .collect();
    let mut times: HashMap<&str, usize> = HashMap::new();
    let mut pairs = Vec::new();
    for (index, name, inside) in &folders {
        *times.entry(name).or_default() += 1;
        let mut common: HashMap<Mark, usize> = HashMap::new();
        walk(inside, &mut |address| {
            for twin in with.get(&(name.as_str(), address)).into_iter().flatten() {
                *common.entry(*twin).or_default() += 1;
            }
        });
        pairs.extend(
            common
                .into_iter()
                .map(|(id, pages)| (Reverse(pages), *index, id.0)),
        );
    }
    pairs.sort_unstable();
    let (mut same, mut taken) = (vec![None; all.len()], HashSet::new());
    for (_, index, id) in pairs {
        if same[index].is_none() && taken.insert(id) {
            same[index] = Some(Mark(id));
        }
    }
    for (index, name, _) in &folders {
        if let Some([only]) = named.get(name.as_str()).map(Vec::as_slice)
            && times[name.as_str()] == 1
        {
            same[*index] = Some(*only);
        }
    }
    same
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `a <https://a.test/>, f [b <https://b.test/>]`
    pub(super) fn drawn(all: &[New]) -> String {
        let one = |new: &New| match new {
            New::Page { name, address } => format!("{name} <{address}>"),
            New::Folder { name, inside } => format!("{name} [{}]", drawn(inside)),
        };
        all.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    fn page(name: &str) -> New {
        New::Page {
            name: name.into(),
            address: format!("https://{name}.test/"),
        }
    }

    fn folder(name: &str, inside: Vec<New>) -> New {
        let name = name.into();
        New::Folder { name, inside }
    }

    fn imported(bar: Vec<New>, other: Vec<New>) -> Imported {
        Imported {
            bar,
            other,
            ..Imported::default()
        }
    }

    fn names(tree: &Tree) -> String {
        fn all(nodes: &[crate::bookmarks::Node]) -> String {
            let one = |node: &crate::bookmarks::Node| match node.is_folder() {
                true => format!("{} [{}]", node.name, all(node.inside())),
                false => node.name.clone(),
            };
            nodes.iter().map(one).collect::<Vec<_>>().join(", ")
        }
        let [bar, other] = tree.roots();
        format!("{} | {}", all(bar.inside()), all(other.inside()))
    }

    #[test]
    fn the_first_one_goes_where_it_was_and_the_next_one_in_a_folder() {
        let mut tree = Tree::default();
        let first = || {
            imported(
                vec![page("a"), folder("f", vec![page("b")])],
                vec![page("c")],
            )
        };
        let done = put(first(), "Chrome", true, &mut tree);
        assert_eq!((done.place, done.added), (Place::Same, 3));
        assert_eq!(names(&tree), "a, f [b] | c");

        let second = imported(
            vec![page("d")],
            vec![folder("f", vec![page("a"), page("e")])],
        );
        let done = put(second, "Firefox", true, &mut tree);
        assert_eq!(
            (done.place, done.added, done.repeated),
            (Place::Folder, 2, 1)
        );
        let both = "a, f [b] | c, Importado de Firefox [Barra de marcadores [d], f [e]]";
        assert_eq!(names(&tree), both);

        let done = put(first(), "Chrome", true, &mut tree);
        assert_eq!((done.added, done.repeated), (0, 3));
        assert_eq!(names(&tree), both);
    }

    #[test]
    fn two_at_once_never_get_mixed() {
        let mut tree = Tree::default();
        for browser in ["Chrome", "Firefox"] {
            let done = put(
                imported(vec![page(browser)], vec![]),
                browser,
                false,
                &mut tree,
            );
            assert_eq!(done.place, Place::Folder);
        }
        let own = " | Importado de Chrome [Barra de marcadores [Chrome]], Importado de Firefox [Barra de marcadores [Firefox]]";
        assert_eq!(names(&tree), own);
    }

    #[test]
    fn says_what_happened_with_each_one() {
        let done = |added, repeated, place| Outcome::Put {
            put: Put {
                place,
                added,
                repeated,
            },
            is_cut: false,
            skipped: 0,
            is_partial: false,
        };
        let said = |all: &[(&str, Outcome)]| {
            let all = all
                .iter()
                .map(|(name, outcome)| (name.to_string(), *outcome));
            report(&all.collect::<Vec<_>>())
        };
        for (all, text) in [
            (
                vec![("Chrome", done(42, 0, Place::Same))],
                "Chrome: llegaron 42 marcadores.\nConservan las carpetas que tenían.",
            ),
            (
                vec![
                    ("Arc", done(3, 2, Place::Folder)),
                    (
                        "Edge",
                        Outcome::Empty {
                            skipped: 0,
                            is_partial: false,
                        },
                    ),
                ],
                "Arc: 3 nuevos y 2 que ya tenías.\nEdge: no tiene marcadores.\nEstán en la carpeta «Importado de Arc», dentro de «Otros marcadores».",
            ),
            (
                vec![("Arc", done(0, 2, Place::Folder))],
                "Arc: ya tenías todos sus marcadores.",
            ),
            (
                vec![
                    ("Arc", done(1, 0, Place::Folder)),
                    ("Edge", done(2, 0, Place::Folder)),
                ],
                "Arc: llegó 1 marcador.\nEdge: llegaron 2 marcadores.\nCada navegador tiene su carpeta dentro de «Otros marcadores».",
            ),
            (
                vec![(
                    "Arc",
                    Outcome::Empty {
                        skipped: 3,
                        is_partial: false,
                    },
                )],
                "Arc: ninguno de sus marcadores es una página.",
            ),
            (
                vec![(
                    "Arc",
                    Outcome::Put {
                        put: Put {
                            place: Place::Same,
                            added: 1,
                            repeated: 0,
                        },
                        is_cut: false,
                        skipped: 2,
                        is_partial: true,
                    },
                )],
                "Arc: llegó 1 marcador. 2 quedaron fuera porque sus direcciones no son páginas. Uno de sus archivos está dañado, y lo que tenía quedó fuera.\nConservan las carpetas que tenían.",
            ),
            (
                vec![(
                    "Chrome",
                    Outcome::Empty {
                        skipped: 0,
                        is_partial: true,
                    },
                )],
                "Chrome: uno de sus archivos está dañado, y en el otro no hay marcadores.",
            ),
            (
                vec![("Safari", Outcome::Unread(Unread::Closed))],
                "Safari: macOS no deja que Bruma los lea.",
            ),
        ] {
            assert_eq!(said(&all), text);
        }
    }

    #[test]
    fn what_is_new_the_second_time_goes_to_the_same_folders() {
        let mut tree = Tree::default();
        tree.add_all(BAR, vec![page("own")]);
        put(
            imported(vec![folder("f", vec![page("a")])], vec![]),
            "Chrome",
            true,
            &mut tree,
        );
        let more = vec![folder("f", vec![page("a"), page("b")]), page("c")];
        let done = put(imported(more, vec![]), "Chrome", true, &mut tree);
        assert_eq!((done.added, done.repeated), (2, 1));
        let own = "own | Importado de Chrome [Barra de marcadores [f [a, b], c]]";
        assert_eq!(names(&tree), own);
    }

    #[test]
    fn two_folders_with_the_same_name_never_get_mixed() {
        let mut tree = Tree::default();
        tree.add_all(BAR, vec![page("own")]);
        let mut bring = |all: Vec<Vec<&str>>| {
            let inside = |all: Vec<&str>| all.into_iter().map(page).collect();
            let all = all.into_iter().map(|all| folder("f", inside(all)));
            put(imported(vec![], all.collect()), "Chrome", true, &mut tree);
            names(&tree)
        };
        let own = |all: &str| format!("own | Importado de Chrome [{all}]");
        assert_eq!(bring(vec![vec!["a"], vec!["b"]]), own("f [a], f [b]"));
        let more = vec![vec!["a", "c"], vec!["b", "d"]];
        assert_eq!(bring(more), own("f [a, c], f [b, d]"));
        // In another order, with one that was not there, and with one that lost what it had.
        let more = vec![vec!["z"], vec!["b", "e"], vec!["a", "f"]];
        assert_eq!(bring(more), own("f [a, c, f], f [b, d, e], f [z]"));
        assert_eq!(
            bring(vec![vec!["y"]]),
            own("f [a, c, f], f [b, d, e], f [z], f [y]")
        );
    }

    #[test]
    fn the_same_page_twice_in_the_other_browser_stays_twice() {
        let mut tree = Tree::default();
        tree.add_all(BAR, vec![page("own")]);
        let twice = vec![page("a"), folder("f", vec![page("a")])];
        assert_eq!(
            put(imported(vec![], twice), "Chrome", true, &mut tree).added,
            2
        );
        assert_eq!(names(&tree), "own | Importado de Chrome [a, f [a]]");
    }

    #[test]
    fn the_deepest_one_still_fits_in_the_folder_of_its_browser() {
        // A chain where each folder has a page and the next folder.
        let inside = |level: usize| {
            let (name, url) = (format!("p{level}"), format!("https://a.test/{level}"));
            let next = Found::Folder {
                name: format!("f{level}"),
                inside: level + 1,
            };
            let page = Found::Page { name, url };
            [page, next].into_iter().filter(move |_| level < 50_000)
        };
        let mut gathering = Gathering::new();
        let bar = gathering.gather(inside(0), inside);
        assert_eq!(gathering.all.pages, 50_000);
        assert!(!gathering.all.is_cut);
        let mut tree = Tree::default();
        tree.add_all(BAR, vec![page("own")]);
        let done = put(imported(bar, vec![]), "Chrome", true, &mut tree);
        assert_eq!(done.added, 50_000);
        let mut kept = 0;
        tree.walk(&mut |node| kept += usize::from(node.address().is_some()));
        assert_eq!(kept, 50_001);
        assert!(tree.roots().iter().all(|root| root.depth() <= DEEPEST));
    }

    #[test]
    fn a_folder_that_never_ends_does_end() {
        let mut gathering = Gathering::new();
        let itself = |()| {
            let name = String::new();
            let url = "https://a.test/".into();
            let folder = Found::Folder {
                name: "f".into(),
                inside: (),
            };
            [folder, Found::Page { name, url }].into_iter()
        };
        assert!(gathering.gather(itself(()), itself).is_empty());
        assert!(gathering.all.is_cut);
    }
}
