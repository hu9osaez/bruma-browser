//! The HTML file with bookmarks that Chrome, Brave, Safari and Firefox write and read, called NETSCAPE-Bookmark-file-1.
//!
//! Nobody closes the tags of that file, so this is not HTML but a list of marks: a folder is an `H3` and the `DL` after it,
//! and a page is an `A`. Whatever else the file has is not read, and nothing in a name is read as a tag again.

use std::mem;

use rust_i18n::t;

use crate::article::escaped;
pub use crate::bookmarks::import::Place;
use crate::bookmarks::{BAR, DEEPEST, New, Node, OTHER, Tree, address_to_keep};

pub const LARGEST_FILE: usize = 64 * 1024 * 1024;
/// Where a file says what it is.
const START: usize = 1024;
const MARK: &str = "netscape-bookmark-file";
/// How many folders a file can have below its top, without counting the bar that holds them.
const LEVELS: usize = DEEPEST - 1;
/// How many things a reader looks at. Nobody has as many, and a file that says one thing many times over ends here.
pub const MOST: usize = 100_000;
/// How many bytes all their names and addresses have.
pub const TEXT: usize = 16 * 1024 * 1024;
/// The longest thing between `&` and `;`.
const LONGEST_ENTITY: usize = 10;

#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    /// What the bar of the other browser had.
    pub bar: Vec<New>,
    pub other: Vec<New>,
    pub pages: usize,
    /// How many addresses are not for Bruma, like the ones that run a script.
    pub skipped: usize,
    /// Whether there was more than what a person can have, and it was left out.
    pub is_cut: bool,
    /// Whether one of the files of the other browser could not be read, and what it had is not here.
    pub is_partial: bool,
}

/// A folder that is still open.
struct Open {
    name: String,
    is_bar: bool,
    inside: Vec<New>,
    /// Lists without a name that are open in it. What they have goes into the folder.
    lists: usize,
}

struct Reader {
    imported: Imported,
    file: Open,
    folders: Vec<Open>,
    /// A folder whose list did not come yet.
    waiting: Option<(String, bool)>,
    left: usize,
    text: usize,
}

/// `None` when it is not a file with bookmarks.
pub fn read(bytes: &[u8]) -> Option<Imported> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(START)]);
    if bytes.len() > LARGEST_FILE || !start.to_ascii_lowercase().contains(MARK) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let mut reader = Reader {
        imported: Imported::default(),
        file: Open::new(String::new(), false),
        folders: Vec::new(),
        waiting: None,
        left: MOST,
        text: TEXT,
    };
    reader.read(&text);
    Some(reader.imported)
}

impl Open {
    fn new(name: String, is_bar: bool) -> Self {
        Self {
            name,
            is_bar,
            inside: Vec::new(),
            lists: 0,
        }
    }
}

impl Reader {
    fn read(&mut self, text: &str) {
        let mut rest = text;
        while let Some((tag, after)) = next_tag(rest) {
            rest = after;
            match tag.name.as_str() {
                "h3" => {
                    self.no_list();
                    let (name, after) = text_until_a_mark(rest);
                    if !self.can_take(name.len()) {
                        break;
                    }
                    let is_bar = tag.value("personal_toolbar_folder").is_some();
                    self.waiting = Some((name, is_bar));
                    rest = after;
                }
                "a" => {
                    self.no_list();
                    let (name, after) = text_until_a_mark(rest);
                    let address = tag.value("href").unwrap_or_default();
                    if !self.can_take(name.len() + address.len()) {
                        break;
                    }
                    self.add_page(name, &tag);
                    rest = after;
                }
                "dl" => self.open_list(),
                "/dl" => {
                    self.no_list();
                    self.close_list();
                }
                _ => (),
            }
        }
        self.no_list();
        // A file that ends in the middle keeps what it had.
        while !self.folders.is_empty() {
            self.close();
        }
        self.imported.other = mem::take(&mut self.file.inside);
    }

    fn can_take(&mut self, text: usize) -> bool {
        let can = self.left > 0 && self.text >= text;
        if can {
            self.left -= 1;
            self.text -= text;
        }
        self.imported.is_cut |= !can;
        can
    }

    fn top(&mut self) -> &mut Open {
        self.folders.last_mut().unwrap_or(&mut self.file)
    }

    fn add_page(&mut self, name: String, tag: &Tag) {
        let address = tag.value("href").map(decode);
        match address.as_deref().and_then(address_to_keep) {
            Some(address) => {
                self.imported.pages += 1;
                self.top().inside.push(New::Page { name, address });
            }
            None => self.imported.skipped += 1,
        }
    }

    /// The folder that waits has no list, so it is empty.
    fn no_list(&mut self) {
        if let Some((name, is_bar)) = self.waiting.take()
            && self.has_room()
        {
            self.folders.push(Open::new(name, is_bar));
            self.close();
        }
    }

    fn has_room(&self) -> bool {
        let bar = usize::from(self.folders.first().is_some_and(|folder| folder.is_bar));
        self.folders.len() - bar < LEVELS
    }

    fn open_list(&mut self) {
        let folder = self.waiting.take().filter(|_| self.has_room());
        match folder {
            Some((name, is_bar)) => self.folders.push(Open::new(name, is_bar)),
            None => self.top().lists += 1,
        }
    }

    fn close_list(&mut self) {
        let top = self.top();
        if top.lists > 0 {
            top.lists -= 1;
        } else {
            self.close();
        }
    }

    fn close(&mut self) {
        let Some(folder) = self.folders.pop() else {
            return;
        };
        if folder.is_bar {
            return self.imported.bar.extend(folder.inside);
        }
        let name = match folder.name.trim() {
            "" => t!("bookmarks.no_name").into(),
            _ => folder.name,
        };
        let inside = folder.inside;
        self.top().inside.push(New::Folder { name, inside });
    }
}

struct Tag<'a> {
    name: String,
    values: Vec<(&'a str, &'a str)>,
}

impl<'a> Tag<'a> {
    fn value(&self, name: &str) -> Option<&'a str> {
        let mut values = self.values.iter();
        let found = values.find(|(own, _)| own.eq_ignore_ascii_case(name));
        found.map(|(_, value)| *value)
    }
}

/// The next tag and what comes after it. One that never ends is the end of the file.
fn next_tag(text: &str) -> Option<(Tag<'_>, &str)> {
    let mut rest = text;
    loop {
        rest = &rest[rest.find('<')? + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = &comment[comment.find("-->")? + 3..];
        } else if rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            return tag(rest);
        }
    }
}

/// Reads a tag from after its `<`. What is between quotes can have any letter.
fn tag(text: &str) -> Option<(Tag<'_>, &str)> {
    let end = text.find(|c: char| c == '>' || c.is_ascii_whitespace())?;
    let name = text[..end].to_ascii_lowercase();
    let mut rest = &text[end..];
    let mut values = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/' || c == '=');
        if let Some(after) = rest.strip_prefix('>') {
            return Some((Tag { name, values }, after));
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace() || "=>/".contains(c))?;
        let key = &rest[..end];
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next()? {
                quote @ ('"' | '\'') => {
                    let inside = &after[1..];
                    let end = inside.find(quote)?;
                    (&inside[..end], &inside[end + 1..])
                }
                _ => after.split_at(after.find(|c: char| c == '>' || c.is_ascii_whitespace())?),
            };
        }
        values.push((key, value));
    }
}

/// The text up to the next tag that means something here, without the other tags in the middle.
fn text_until_a_mark(text: &str) -> (String, &str) {
    let mut found = String::new();
    let mut rest = text;
    loop {
        let Some(next) = rest.find('<') else {
            found.push_str(rest);
            return (decode(&found), "");
        };
        found.push_str(&rest[..next]);
        let here = &rest[next..];
        let after = &here[1..];
        let end = after.find(|c: char| !c.is_ascii_alphanumeric() && c != '/');
        let name = after[..end.unwrap_or(after.len())].to_ascii_lowercase();
        let is_mark = ["a", "h3", "dl", "dt", "dd", "hr"].contains(&name.trim_start_matches('/'));
        if is_mark {
            return (decode(&found), here);
        }
        if let Some(comment) = after.strip_prefix("!--") {
            match comment.find("-->") {
                Some(end) => rest = &comment[end + 3..],
                None => return (decode(&found), ""),
            }
        } else if after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            match next_tag(here) {
                Some((_, after)) => rest = after,
                None => return (decode(&found), ""),
            }
        } else {
            found.push('<');
            rest = after;
        }
    }
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.bytes().take(LONGEST_ENTITY).position(|b| b == b';');
        match end.and_then(|end| Some((entity(&after[..end])?, end))) {
            Some((letter, end)) => {
                out.push(letter);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let number = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(number.ok()?).filter(|letter| *letter != '\0');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => return None,
    })
}

/// Flattens the folders below `room` levels into the last one that fits.
fn limited(all: Vec<New>, room: usize) -> Vec<New> {
    fn walk(all: Vec<New>, left: usize, out: &mut Vec<New>) {
        for new in all {
            match new {
                New::Page { .. } => out.push(new),
                New::Folder { name, inside } if left > 0 => {
                    let mut children = Vec::new();
                    walk(inside, left - 1, &mut children);
                    out.push(New::Folder {
                        name,
                        inside: children,
                    });
                }
                New::Folder { inside, .. } => walk(inside, 0, out),
            }
        }
    }
    let mut out = Vec::new();
    walk(all, room, &mut out);
    out
}

pub fn put(imported: Imported, tree: &mut Tree) -> Place {
    let Imported { bar, mut other, .. } = imported;
    let (roots, place) = if tree.is_empty() {
        ([(BAR, bar), (OTHER, other)], Place::Same)
    } else {
        let bar = limited(bar, DEEPEST - 3);
        if !bar.is_empty() {
            let name = tree.roots()[0].name.clone();
            other.insert(0, New::Folder { name, inside: bar });
        }
        let other = limited(other, DEEPEST - 2);
        let folder = New::Folder {
            name: t!("bookmarks.imported").into(),
            inside: other,
        };
        ([(BAR, Vec::new()), (OTHER, vec![folder])], Place::Folder)
    };
    for (folder, all) in roots {
        // `LEVELS` leaves room for all of them in an empty tree, and `limited` inside of the new folder.
        tree.add_all(folder, all);
    }
    place
}

/// The file for another browser.
pub fn write(tree: &Tree) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    let [bar, other] = tree.roots();
    write_node(bar, 1, &mut out);
    for node in other.inside() {
        write_node(node, 1, &mut out);
    }
    out.push_str("</DL><p>\n");
    out
}

fn write_node(node: &Node, level: usize, out: &mut String) {
    let space = "    ".repeat(level);
    let name = escaped(&node.name);
    if let Some(address) = node.address() {
        out.push_str(&format!(
            "{space}<DT><A HREF=\"{}\">{name}</A>\n",
            escaped(address)
        ));
        return;
    }
    let is_bar = if node.id == BAR {
        " PERSONAL_TOOLBAR_FOLDER=\"true\""
    } else {
        ""
    };
    out.push_str(&format!(
        "{space}<DT><H3{is_bar}>{name}</H3>\n{space}<DL><p>\n"
    ));
    for one in node.inside() {
        write_node(one, level + 1, out);
    }
    out.push_str(&format!("{space}</DL><p>\n"));
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::bookmarks::tests::{folder, page};

    const HEAD: &str = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n";

    /// `a <https://a.test/>, f [b <https://b.test/>]`
    fn drawn(all: &[New]) -> String {
        let one = |new: &New| match new {
            New::Page { name, address } => format!("{name} <{address}>"),
            New::Folder { name, inside } => format!("{name} [{}]", drawn(inside)),
        };
        all.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    fn body(text: &str) -> Imported {
        read(format!("{HEAD}{text}").as_bytes()).unwrap()
    }

    fn other(text: &str) -> String {
        drawn(&body(text).other)
    }

    #[test]
    fn reads_what_chrome_and_brave_write() {
        let read = body(
            r#"<!-- This is an automatically generated file.
     It will be read and overwritten.
     DO NOT EDIT! -->
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1700000000" LAST_MODIFIED="1700000001" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
        <DT><A HREF="https://a.test/?x=1&amp;y=2" ADD_DATE="1700000000" ICON="data:image/png;base64,iVBORw0KGgo=">A &amp; B</A>
        <DT><H3 ADD_DATE="1700000000" LAST_MODIFIED="0">Viajes</H3>
        <DL><p>
            <DT><A HREF="http://b.test">&lt;b&gt; &#39;x&#39;</A>
        </DL><p>
    </DL><p>
    <DT><A HREF="https://c.test/">C</A>
</DL><p>
"#,
        );
        let bar = "A & B <https://a.test/?x=1&y=2>, Viajes [<b> 'x' <http://b.test/>]";
        assert_eq!(drawn(&read.bar), bar);
        assert_eq!(drawn(&read.other), "C <https://c.test/>");
        assert_eq!((read.pages, read.skipped), (3, 0));
    }

    #[test]
    fn a_comment_inside_a_title_keeps_its_text_and_the_next_page() {
        assert_eq!(
            other("<DT><A HREF=https://a.test/>a<!-- n -->b</A>"),
            "ab <https://a.test/>"
        );
        assert_eq!(
            other("<DT><A HREF=https://a.test/>a<!-- n --><DT><A HREF=https://b.test/>b</A>"),
            "a <https://a.test/>, b <https://b.test/>"
        );
        assert_eq!(
            other("<DT><A HREF=https://a.test/>a<!-- n --></A><DT><A HREF=https://b.test/>b</A>"),
            "a <https://a.test/>, b <https://b.test/>"
        );
    }

    #[test]
    fn the_deepest_tree_comes_back_whole() {
        let depth = DEEPEST - 1;
        let mut text = String::new();
        for _ in 0..depth {
            text.push_str("<DT><H3>f</H3><DL>");
        }
        text.push_str("<DT><A HREF=https://a.test/>a</A>");
        for _ in 0..depth {
            text.push_str("</DL>");
        }
        let mut tree = Tree::default();
        put(body(&text), &mut tree);
        let mut node = &tree.roots()[1].inside()[0];
        for _ in 0..depth {
            node = &node.inside()[0];
        }
        assert_eq!(node.address(), Some("https://a.test/"));

        let deep = |node| (0..LEVELS).fold(node, |inside, _| folder("f", vec![inside]));
        let mut tree = Tree::default();
        tree.add_all(BAR, vec![deep(page("a"))]);
        let mut again = Tree::default();
        put(super::read(write(&tree).as_bytes()).unwrap(), &mut again);
        assert_eq!(write(&again), write(&tree));
        assert!(write(&tree).contains("https://a.test/"));
    }

    #[test]
    fn reads_what_safari_writes() {
        let text = r#"	<HTML>
	<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
	<Title>Bookmarks</Title>
	<H1>Bookmarks</H1>
	<DT><H3 FOLDED>Favorites</H3>
	<DL><p>
		<DT><A HREF="https://a.test/">Á</A>
	</DL><p>
	<DT><H3 FOLDED id="com.apple.ReadingList">Reading List</H3>
	<DL><p>
	</DL><p>
	</HTML>"#;
        let wanted = "Favorites [Á <https://a.test/>], Reading List []";
        assert_eq!(other(text), wanted);
    }

    #[test]
    fn reads_what_firefox_writes() {
        let read = body(
            r#"<TITLE>Bookmarks</TITLE><H1>Bookmarks Menu</H1>
<DL><p>
    <DT><A HREF="place:type=6&sort=14">Recent Tags</A>
    <HR>    <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks Toolbar</H3>
    <DD>Add bookmarks to this folder
    <DL><p>
        <DT><A HREF="https://a.test/" SHORTCUTURL="a" TAGS="x">A</A>
        <DD>What it is about
    </DL><p>
    <DT><H3 UNFILED_BOOKMARKS_FOLDER="true">Other Bookmarks</H3>
    <DL><p>
        <DT><A HREF="https://b.test/">B</A>
    </DL><p>
</DL>"#,
        );
        assert_eq!(drawn(&read.bar), "A <https://a.test/>");
        assert_eq!(drawn(&read.other), "Other Bookmarks [B <https://b.test/>]");
        assert_eq!((read.pages, read.skipped), (2, 1));
    }

    #[test]
    fn what_runs_is_left_out_however_it_is_written() {
        let read = body(
            r#"<DL><DT><A HREF="javascript:alert(1)">1</A><DT><A HREF="JaVa&#x0A;ScRiPt:alert(1)">2</A>
<DT><A HREF="&#106;avascript:alert(1)">3</A><DT><A HREF="data:text/html,<script>alert(1)</script>">4</A>
<DT><A>5</A><DT><A HREF="">6</A><DT><A HREF="https://a.test/"><script>alert(1)</script>7</A></DL>"#,
        );
        assert_eq!(drawn(&read.other), "alert(1)7 <https://a.test/>");
        assert_eq!(read.skipped, 6);
    }

    #[test]
    fn broken_files_give_what_they_have() {
        for (text, wanted) in [
            // It ends in the middle.
            (
                "<DL><DT><H3>f</H3><DL><DT><A HREF='https://a.test/'>a",
                "f [a <https://a.test/>]",
            ),
            (
                "<DL><DT><A HREF='https://a.test/'>a</A><DT><A HREF=\"ht",
                "a <https://a.test/>",
            ),
            // Lists that nobody opened, and folders without a list.
            (
                "</DL></DL><DT><A HREF=https://a.test/>a</A></DL><DT><H3>f<DT><H3>g</H3></DL>",
                "a <https://a.test/>, f [], g []",
            ),
            // Nothing closes a name but the next mark.
            (
                "<dl><dt><a href=https://a.test/>1 < 2 <b>&</b> 3 &bad; &#0;<dt><a href=https://b.test/>b",
                "1 < 2 & 3 &bad; &#0; <https://a.test/>, b <https://b.test/>",
            ),
            ("<DL><DT><H3></H3><DL></DL></DL>", "Carpeta sin nombre []"),
            ("<!-- <DT><A HREF=https://a.test/>a</A>", ""),
            ("", ""),
        ] {
            assert_eq!(other(text), wanted, "{text}");
        }
        let latin = [HEAD.as_bytes(), b"<A HREF=https://a.test/>caf\xe9</A>"].concat();
        let read = read(&latin).unwrap();
        assert_eq!(drawn(&read.other), "caf\u{fffd} <https://a.test/>");
    }

    #[test]
    fn other_files_are_not_bookmarks() {
        for text in ["", "<html><a href=https://a.test/>a</a></html>", "\0\0\0"] {
            assert_eq!(read(text.as_bytes()), None);
        }
    }

    /// The tree refuses folders that are too deep, and none of this may take more than an instant.
    #[test]
    fn hostile_files_end_soon_and_always_fit_in_the_tree() {
        let start = Instant::now();
        let many = 300_000;
        let mut deep = "<DT><H3>f</H3><DL>".repeat(many);
        deep.push_str("<A HREF=https://a.test/>a</A>");
        for text in [
            deep,
            "<DL>".repeat(many),
            "</DL>".repeat(many),
            "<".repeat(many),
            "&".repeat(many),
            "<A HREF=\"".repeat(many),
            "<!--".repeat(many),
            "<A ".repeat(many),
            format!("<A HREF=https://a.test/>{}", "<b".repeat(many)),
            format!("<A HREF=https://a.test/>{}", "<b>".repeat(many)),
            format!("<A {}>", "x=1 ".repeat(many)),
            "<H3>".repeat(many),
        ] {
            let read = body(&text);
            let pages = usize::from(text.starts_with("<A HREF=https://a.test/>"));
            assert_eq!(read.pages, pages);
            let mut tree = Tree::default();
            let count = |tree: &Tree| tree.find("").len();
            // First where it was, and then in a folder.
            for round in 1..=2 {
                let before = count(&tree);
                let new = read.other.len();
                put(body(&text), &mut tree);
                assert!(count(&tree) >= before + new.min(1));
                assert_eq!(tree.find("a.test").len(), round * pages);
            }
        }
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    #[test]
    fn a_file_with_more_than_a_person_has_is_cut() {
        let page = |name: &str| format!("<A HREF=https://a.test/>{name}</A>");
        let all = body(&page("a").repeat(MOST));
        assert_eq!((all.pages, all.is_cut), (MOST, false));
        let more = body(&("<DT><H3>f</H3><DL>".to_owned() + &page("a").repeat(MOST)));
        assert_eq!((more.pages, more.is_cut), (MOST - 1, true));
        assert_eq!(more.other.len(), 1);
        let long = page(&"x".repeat(TEXT / 4));
        let long = body(&long.repeat(5));
        assert_eq!((long.pages, long.is_cut), (3, true));
    }

    #[test]
    fn what_comes_after_the_first_time_goes_in_a_folder() {
        let text = r#"<DL><DT><H3 PERSONAL_TOOLBAR_FOLDER="true">x</H3><DL><DT><A HREF="https://a.test/">a</A></DL><DT><A HREF="https://b.test/">b</A></DL>"#;
        let mut tree = Tree::default();
        assert_eq!(put(body(text), &mut tree), Place::Same);
        let names = |tree: &Tree| -> Vec<String> {
            let nodes = tree.find("").into_iter();
            nodes.map(|node| node.name.clone()).collect()
        };
        assert_eq!(names(&tree), ["a", "b"]);
        assert_eq!(put(body(text), &mut tree), Place::Folder);
        let after = ["a", "b", "Importados", "Barra de marcadores", "a", "b"];
        assert_eq!(names(&tree), after);
    }

    #[test]
    fn what_bruma_writes_it_reads_again() {
        let text = r#"<DL><DT><H3 PERSONAL_TOOLBAR_FOLDER="true">x</H3><DL><DT><A HREF="https://a.test/?a=1&amp;b='&quot;">&lt;A&gt; &amp;amp; "x" 'y'</A>
<DT><H3>f &lt;/H3&gt;</H3><DL><DT><H3>empty</H3><DL></DL></DL></DL><DT><A HREF="file:///tmp/a%20b.html"></A></DL>"#;
        let first = body(text);
        let mut tree = Tree::default();
        for (folder, all) in [(BAR, &first.bar), (OTHER, &first.other)] {
            for new in all {
                tree.add(folder, None, new.clone()).unwrap();
            }
        }
        assert_eq!(read(write(&tree).as_bytes()), Some(first));
    }
}
