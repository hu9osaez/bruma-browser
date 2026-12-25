//! Safari, which keeps its bookmarks in a binary property list.
//!
//! Only what somebody asks for is read, and nothing calls itself: a list of these can have itself inside.

use std::iter;

use super::{Found, Gathering};
use crate::bookmarks::file::Imported;

pub(super) const FILE: &str = "Bookmarks.plist";

const BAR: &str = "BookmarksBar";
const MENU: &str = "BookmarksMenu";
/// What the person left for later, which is not a bookmark.
const READING_LIST: &str = "com.apple.ReadingList";

const START: &[u8] = b"bplist00";
/// The end of the file says where everything is.
const TRAILER: usize = 32;
/// The ones of Safari have about ten.
const KEYS: usize = 100;
const LONGEST_NAME: usize = 500;
/// One byte more than what a bookmark can have, so that a longer one is left out and not cut.
const LONGEST_ADDRESS: usize = 32_769;

/// `None` when it is not a file of Safari.
pub(super) fn read(bytes: &[u8]) -> Option<Imported> {
    let (list, top) = List::open(bytes)?;
    list.value(top, "Children")?;
    let mut gathering = Gathering::new();
    let (mut bar, mut other) = (Vec::new(), Vec::new());
    for index in 0..list.count(top) {
        let Some(root) = list.child(top, index) else {
            continue;
        };
        let title = list.text(root, "Title", LONGEST_NAME);
        let title = title.unwrap_or_default();
        let inside = |folder| (0..list.count(folder)).map(move |at| list.found(folder, at));
        match title.as_str() {
            READING_LIST => (),
            BAR => bar.extend(gathering.gather(inside(root), inside)),
            MENU => other.extend(gathering.gather(inside(root), inside)),
            // What is in no folder of Safari is next to them.
            _ => other.extend(gathering.gather(iter::once(list.found(top, index)), inside)),
        }
        if gathering.all.is_cut {
            break;
        }
    }
    Some(Imported {
        bar,
        other,
        ..gathering.all
    })
}

/// A binary property list. Its things have a number, and a table says in which byte each one begins.
#[derive(Clone, Copy)]
struct List<'a> {
    bytes: &'a [u8],
    /// Where the table begins, how long each place is there, and how many it has.
    table: usize,
    place: usize,
    things: usize,
    /// How long a number is inside of another thing.
    number: usize,
}

/// What a thing is, how many it has, and the byte where that begins.
type Head = (u8, usize, usize);

const TEXT: u8 = 0x5;
const WIDE_TEXT: u8 = 0x6;
const ARRAY: u8 = 0xA;
const DICTIONARY: u8 = 0xD;

impl<'a> List<'a> {
    /// With the number of the first thing.
    fn open(bytes: &'a [u8]) -> Option<(Self, usize)> {
        let end = bytes.len().checked_sub(TRAILER)?;
        let list = Self {
            bytes,
            table: whole(bytes, end + 24, 8)?,
            place: usize::from(bytes[end + 6]),
            things: whole(bytes, end + 8, 8)?,
            number: usize::from(bytes[end + 7]),
        };
        let sizes = 1..=8;
        let is_one =
            bytes.starts_with(START) && sizes.contains(&list.place) && sizes.contains(&list.number);
        is_one.then_some((list, whole(bytes, end + 16, 8)?))
    }

    fn head(&self, thing: usize) -> Option<Head> {
        if thing >= self.things {
            return None;
        }
        let at = self.table.checked_add(thing.checked_mul(self.place)?)?;
        let start = whole(self.bytes, at, self.place)?;
        let mark = *self.bytes.get(start)?;
        let (kind, count) = (mark >> 4, usize::from(mark & 0xF));
        let start = start + 1;
        if count < 0xF {
            return Some((kind, count, start));
        }
        // It did not fit there, so a whole number comes after.
        let mark = *self.bytes.get(start)?;
        let size = 1 << (mark & 0xF).min(4);
        let count = whole(self.bytes, start + 1, size).filter(|_| mark >> 4 == 1)?;
        Some((kind, count, start + 1 + size))
    }

    /// The number of another thing, which is the one at `index` of the ones that begin at `start`.
    fn other(&self, start: usize, index: usize) -> Option<usize> {
        let at = start.checked_add(index.checked_mul(self.number)?)?;
        whole(self.bytes, at, self.number)
    }

    fn value(&self, dictionary: usize, key: &str) -> Option<usize> {
        let (kind, count, start) = self.head(dictionary)?;
        if kind != DICTIONARY {
            return None;
        }
        let is_it = |index: &usize| {
            let own = self.other(start, *index).and_then(|own| self.head(own));
            own.is_some_and(|(kind, length, start)| {
                let end = start.checked_add(length);
                let own = end.and_then(|end| self.bytes.get(start..end));
                kind == TEXT && own == Some(key.as_bytes())
            })
        };
        let index = (0..count.min(KEYS)).find(is_it)?;
        self.other(start, count.checked_add(index)?)
    }

    /// Up to `longest` bytes, or as many letters of two bytes.
    fn text(&self, dictionary: usize, key: &str, longest: usize) -> Option<String> {
        let (kind, count, start) = self.head(self.value(dictionary, key)?)?;
        let count = count.min(longest);
        match kind {
            TEXT => {
                let own = self.bytes.get(start..start + count)?;
                Some(String::from_utf8_lossy(own).into_owned())
            }
            WIDE_TEXT => {
                let own = self.bytes.get(start..start + 2 * count)?;
                let (pairs, _) = own.as_chunks::<2>();
                let letters: Vec<_> = pairs.iter().map(|two| u16::from_be_bytes(*two)).collect();
                Some(String::from_utf16_lossy(&letters))
            }
            _ => None,
        }
    }

    fn children(&self, folder: usize) -> Option<Head> {
        let all = self.head(self.value(folder, "Children")?)?;
        (all.0 == ARRAY).then_some(all)
    }

    /// A broken file can say any number, but each one takes at least a byte.
    fn count(&self, folder: usize) -> usize {
        let said = self.children(folder).map_or(0, |(_, count, _)| count);
        said.min(self.bytes.len())
    }

    fn child(&self, folder: usize, index: usize) -> Option<usize> {
        let (_, _, start) = self.children(folder)?;
        self.other(start, index)
    }

    fn found(&self, folder: usize, index: usize) -> Found<usize> {
        let Some(own) = self.child(folder, index) else {
            return Found::Nothing;
        };
        let kind = self.text(own, "WebBookmarkType", LONGEST_NAME);
        match kind.as_deref() {
            Some("WebBookmarkTypeList") => Found::Folder {
                name: self.text(own, "Title", LONGEST_NAME).unwrap_or_default(),
                inside: own,
            },
            Some("WebBookmarkTypeLeaf") => {
                let about = self.value(own, "URIDictionary");
                let name = about.and_then(|about| self.text(about, "title", LONGEST_NAME));
                Found::Page {
                    name: name.unwrap_or_default(),
                    url: self
                        .text(own, "URLString", LONGEST_ADDRESS)
                        .unwrap_or_default(),
                }
            }
            _ => Found::Nothing,
        }
    }
}

/// The number of `size` bytes that begins at `at`.
fn whole(bytes: &[u8], at: usize, size: usize) -> Option<usize> {
    let own = bytes.get(at..at.checked_add(size)?)?;
    let mut number: usize = 0;
    for byte in own {
        number = number.checked_mul(256)?.checked_add(usize::from(*byte))?;
    }
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::super::tests::drawn;
    use super::*;

    /// What a test writes in a list.
    enum Thing {
        Text(String),
        Array(Vec<usize>),
        Dictionary(Vec<(usize, usize)>),
    }

    #[derive(Default)]
    struct Writer(Vec<Thing>);

    impl Writer {
        fn add(&mut self, thing: Thing) -> usize {
            self.0.push(thing);
            self.0.len() - 1
        }

        fn text(&mut self, text: &str) -> usize {
            self.add(Thing::Text(text.into()))
        }

        fn dictionary(&mut self, pairs: &[(&str, usize)]) -> usize {
            let mut own = Vec::new();
            for (key, value) in pairs {
                own.push((self.text(key), *value));
            }
            self.add(Thing::Dictionary(own))
        }

        fn page(&mut self, name: &str, url: &str) -> usize {
            let title = self.text(name);
            let about = self.dictionary(&[("title", title)]);
            let (kind, url) = (self.text("WebBookmarkTypeLeaf"), self.text(url));
            self.dictionary(&[
                ("WebBookmarkType", kind),
                ("URLString", url),
                ("URIDictionary", about),
            ])
        }

        fn folder(&mut self, name: &str, inside: Vec<usize>) -> usize {
            let (kind, title) = (self.text("WebBookmarkTypeList"), self.text(name));
            let inside = self.add(Thing::Array(inside));
            self.dictionary(&[
                ("WebBookmarkType", kind),
                ("Title", title),
                ("Children", inside),
            ])
        }

        /// `top` is the first thing.
        fn write(&self, top: usize) -> Vec<u8> {
            let mut out = START.to_vec();
            let mut places = Vec::new();
            let head = |out: &mut Vec<u8>, kind: u8, count: usize| {
                if count < 0xF {
                    out.push(kind << 4 | count as u8);
                } else {
                    out.extend([kind << 4 | 0xF, 0x12]);
                    out.extend((count as u32).to_be_bytes());
                }
            };
            for thing in &self.0 {
                places.push(out.len());
                match thing {
                    Thing::Text(text) if text.is_ascii() => {
                        head(&mut out, TEXT, text.len());
                        out.extend(text.as_bytes());
                    }
                    Thing::Text(text) => {
                        head(&mut out, WIDE_TEXT, text.encode_utf16().count());
                        out.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
                    }
                    Thing::Array(all) => {
                        head(&mut out, ARRAY, all.len());
                        let all = all.iter();
                        out.extend(all.flat_map(|one| (*one as u32).to_be_bytes()));
                    }
                    Thing::Dictionary(all) => {
                        head(&mut out, DICTIONARY, all.len());
                        let keys = all.iter().map(|(key, _)| key);
                        let all = keys.chain(all.iter().map(|(_, value)| value));
                        out.extend(all.flat_map(|one| (*one as u32).to_be_bytes()));
                    }
                }
            }
            let table = out.len();
            for place in &places {
                out.extend((*place as u32).to_be_bytes());
            }
            out.extend([0, 0, 0, 0, 0, 0, 4, 4]);
            for number in [places.len(), top, table] {
                out.extend((number as u64).to_be_bytes());
            }
            out
        }
    }

    fn sample() -> Vec<u8> {
        let mut own = Writer::default();
        let (a, b) = (
            own.page("a", "https://a.test/"),
            own.page("año nuevo ✓", "https://b.test/"),
        );
        let script = own.page("s", "javascript:alert(1)");
        let folder = own.folder("f", vec![b]);
        let bar = own.folder(BAR, vec![a, folder, script]);
        let later = own.page("later", "https://later.test/");
        let list = own.folder(READING_LIST, vec![later]);
        let (c, d, e) = (
            own.page("c", "https://c.test/"),
            own.page("d", "https://d.test/"),
            own.page("e", "https://e.test/"),
        );
        let menu = own.folder(MENU, vec![c]);
        let mine = own.folder("Mine", vec![e]);
        let history = own.text("WebBookmarkTypeProxy");
        let history = own.dictionary(&[("WebBookmarkType", history)]);
        let top = own.folder("", vec![history, bar, menu, d, mine, list]);
        own.write(top)
    }

    #[test]
    fn reads_everything_but_the_reading_list() {
        let read = read(&sample()).unwrap();
        assert_eq!(
            drawn(&read.bar),
            "a <https://a.test/>, f [año nuevo ✓ <https://b.test/>]"
        );
        assert_eq!(
            drawn(&read.other),
            "c <https://c.test/>, d <https://d.test/>, Mine [e <https://e.test/>]"
        );
        assert_eq!((read.pages, read.skipped, read.is_cut), (5, 1, false));
    }

    #[test]
    fn a_broken_file_never_breaks_the_reader() {
        let whole = sample();
        for end in 0..whole.len() {
            let _ = read(&whole[..end]);
        }
        for at in 0..whole.len() {
            for byte in [0xAF, 0xFF] {
                let mut broken = whole.clone();
                broken[at] = byte;
                let _ = read(&broken);
            }
        }
        assert_eq!(read(b"<?xml version=\"1.0\"?>"), None);
        assert_eq!(read(&[0xFF; 64]), None);
    }

    #[test]
    fn a_folder_that_says_more_than_it_can_have_has_an_end() {
        let mut file = b"bplist00".to_vec();
        file.extend([0xD1, 1, 2]);
        file.extend(b"\x58Children");
        file.extend([0xAF, 0x13]);
        file.extend((1_u64 << 56).to_be_bytes());
        let table = file.len() as u64;
        file.extend([8, 11, 20]);
        file.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        for number in [3, 0, table] {
            file.extend(u64::to_be_bytes(number));
        }
        assert_eq!(read(&file).unwrap().pages, 0);
    }

    #[test]
    fn a_folder_inside_of_itself_has_an_end() {
        let mut own = Writer::default();
        let long = format!("https://a.test/{}", "a".repeat(30_000));
        let page = own.page("a", &long);
        // The next one is the array of the folder: its key and its kind come before.
        let folder = own.folder("f", vec![page; 1000]);
        for thing in &mut own.0 {
            if let Thing::Array(all) = thing {
                all.insert(500, folder);
            }
        }
        let bar = own.folder(BAR, vec![folder; 1000]);
        let top = own.folder("", vec![bar; 1000]);
        let read = read(&own.write(top)).unwrap();
        assert!(read.is_cut);
        assert!(read.pages > 100);
    }
}
