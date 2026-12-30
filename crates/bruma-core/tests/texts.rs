//! The texts of Bruma, in the files of `locales`, against the code that shows them. It reads the sources of every
//! crate, because a key with a mistake is not an error for the compiler: the person would read the key.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const LANGUAGES: [&str; 2] = ["en", "es"];

const NOT_FOR_THE_PERSON: [(&str, &str); 9] = [
    (
        "bruma-blocking/src/cost.rs",
        "the names in the answers of YouTube",
    ),
    ("bruma/src/automation/", "what the tests ask and hear"),
    (
        "bruma/src/browser/command.rs",
        "the names of the commands of the tests",
    ),
    (
        "bruma/src/page/context_menu.rs",
        "the names of the texts of WebKit",
    ),
    (
        "bruma/src/extensions/offscreen.rs",
        "what an extension hears, as Chrome says it",
    ),
    (
        "bruma/src/extensions/bridge.rs",
        "what an extension hears, as Chrome says it",
    ),
    (
        "bruma-core/src/bookmarks/import/",
        "the files and tables of other browsers, and the browsers",
    ),
    ("bruma-core/src/history.rs", "SQL"),
    ("bruma-paint/src/gpui_port.rs", "what a crash says"),
];

const SAME_IN_EVERY_LANGUAGE: [(&str, &str); 15] = [
    ("Bruma", "a name"),
    ("Google", "a name"),
    ("Bing", "a name"),
    ("Brave Search", "a name"),
    ("Ecosia", "a name"),
    (
        "Español",
        "in its own language, for whoever does not understand the other",
    ),
    (
        "English",
        "in its own language, for whoever does not understand the other",
    ),
    ("»", "a sign, and its name for VoiceOver is a text"),
    ("Downloads", "a folder of the profile of a test"),
    ("Localizable", "a file of the system"),
    ("Referer", "a header"),
    ("Security", "a framework"),
    ("Enable", "a key of the settings of a proxy"),
    ("Proxy", "a key of the settings of a proxy"),
    ("Port", "a key of the settings of a proxy"),
];

/// How the literals start that are code for a page, with places for its texts.
const CODE: [(&str, &str); 9] = [
    ("Mozilla/5.0 ", "what the sites hear"),
    ("window.opener", "a question to a page"),
    (
        "Not allowed to load local",
        "what Chrome says to an extension",
    ),
    ("(() => {{ const root", "it moves the text of the reader"),
    ("\n    const each = [", "it deletes what an extension left"),
    ("<!DOCTYPE html><html lang", "the page of the reader"),
    (":root {{ color-scheme", "the colors of a page of Bruma"),
    ("{start}:root:is(", "the colors of the reader"),
    ("bruma [--automation <json>]", "the help in the terminal"),
];

/// Why a request of a test, or of the terminal, could not be done. The person hears a beep.
const REFUSED: [&str; 15] = [
    "the server has no good answer",
    "the answer is too long",
    "no such bookmark",
    "no such tab",
    "no such group",
    "no such download",
    "no page in this tab",
    "the tab is asleep",
    "nothing to save",
    "the tab does not go there",
    "the group does not go there",
    "that extension is not installed",
    "that extension cannot be pressed now",
    "the list of extensions could not be saved",
    "it could not be kept",
];

const FOR_WHO_PROGRAMS: [&str; 10] = [
    "expect(",
    "panic!(",
    "assert!(",
    "unreachable!(",
    "eprintln!(",
    "println!(",
    "print!(",
    "writeln!(",
    "Err(",
    "ok_or(",
];

type Texts = BTreeMap<String, BTreeMap<String, String>>;

struct Literal {
    text: String,
    line: usize,
    /// Where the opening quote is in the source without comments and tests.
    at: usize,
}

struct Source {
    file: String,
    code: String,
    literals: Vec<Literal>,
}

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn files(folder: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).expect("a folder of sources") {
        let path = entry.expect("a file of the sources").path();
        if path.is_dir() {
            files(&path, extension, found);
        } else if path.extension().is_some_and(|its| its == extension) {
            found.push(path);
        }
    }
}

/// A source with its comments and its unit tests in blank, so that every line keeps its number, and its literals.
fn read(file: String, source: &str) -> Source {
    let bytes = source.as_bytes();
    let mut code = bytes.to_vec();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &source.as_bytes()[at..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|byte| *byte == b'\n')
                .unwrap_or(rest.len());
            code[at..at + end].fill(b' ');
            at += end;
        } else if rest.starts_with(b"'\"'") || rest.starts_with(b"'\\") {
            at += if rest[1] == b'\\' { 4 } else { 3 };
        } else if rest[0] == b'"' {
            let raw = code[..at]
                .iter()
                .rev()
                .take_while(|byte| **byte == b'#')
                .count();
            let is_raw = at > raw && code[at - raw - 1] == b'r';
            let close = format!("\"{}", "#".repeat(if is_raw { raw } else { 0 }));
            let mut end = 1;
            while end < rest.len() && !rest[end..].starts_with(close.as_bytes()) {
                end += if rest[end] == b'\\' && !is_raw { 2 } else { 1 };
            }
            found.push((at, at + 1, at + end));
            at += end + close.len();
        } else {
            at += 1;
        }
    }
    let code = String::from_utf8(code).expect("a source is text");
    let starts = ["mod ", "pub(crate) mod "].map(|start| format!("#[cfg(test)]\n{start}"));
    let end = starts.iter().filter_map(|start| code.find(start)).min();
    let end = end.unwrap_or(code.len());
    let is_quoted = |at: &usize| found.iter().any(|(_, from, to)| (*from..*to).contains(at));
    let mut ends = code[end..].match_indices("\n}").map(|(at, _)| end + at);
    let after = ends
        .find(|at| !is_quoted(at))
        .map_or("", |at| &code[at + 2..]);
    assert!(after.trim().is_empty(), "{file} has code after its tests");
    let literals = found
        .into_iter()
        .filter(|(at, ..)| *at < end)
        .map(|(at, from, to)| Literal {
            text: source[from..to].replace("\\\n", ""),
            line: source[..at].matches('\n').count() + 1,
            at,
        })
        .collect();
    Source {
        file,
        code: code[..end].to_owned(),
        literals,
    }
}

fn sources(of: &Path) -> Vec<Source> {
    let mut paths = Vec::new();
    files(&of.join("src"), "rs", &mut paths);
    paths.sort();
    paths
        .iter()
        .map(|path| {
            let name = path.strip_prefix(crates()).expect("a file of the crates");
            read(
                name.display().to_string(),
                &fs::read_to_string(path).expect("a source"),
            )
        })
        .collect()
}

/// The folder of each crate, its texts and its name.
fn with_texts() -> Vec<(PathBuf, Texts, String)> {
    let mut all: Vec<PathBuf> = fs::read_dir(crates())
        .expect("the folder of the crates")
        .map(|entry| entry.expect("a crate").path())
        .filter(|path| path.join("locales").is_dir())
        .collect();
    all.sort();
    all.into_iter()
        .map(|path| {
            let locales = path.join("locales");
            let texts =
                rust_i18n::try_load_locales(&locales.display().to_string(), |_| false, false);
            let name = path.file_name().expect("a crate has a name");
            let its = name.display().to_string();
            (path, texts.expect("the texts can be read"), its)
        })
        .collect()
}

fn places(text: &str) -> BTreeSet<&str> {
    text.split("%{")
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name)
        .collect()
}

fn is_for_the_compiler(source: &Source, literal: &Literal) -> bool {
    source.code[..literal.at].ends_with("reason = ")
}

/// What goes before a literal, when it is the first thing in the parentheses of a call: `t!(`, `.expect(`.
fn call_of<'a>(source: &'a Source, literal: &Literal) -> &'a str {
    let before = source.code[..literal.at].trim_end();
    if !before.ends_with('(') {
        return "";
    }
    let name = before[..before.len() - 1]
        .rfind(|its: char| !(its.is_alphanumeric() || "_!".contains(its)))
        .map_or(0, |at| at + 1);
    &before[name..]
}

/// The names that a call gives to the places of its text: `t!("key", name = …)`.
fn given(source: &Source, literal: &Literal) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut depth = 0;
    let mut quoted = false;
    let mut part = String::new();
    let mut before = ' ';
    for its in source.code[literal.at..].chars() {
        match its {
            '"' if before != '\\' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth > 0 => depth -= 1,
            ')' | ',' if depth == 0 => {
                if let Some((name, _)) = part.split_once(" = ") {
                    names.insert(name.trim().to_owned());
                }
                part.clear();
                if its == ')' {
                    return names;
                }
                before = its;
                continue;
            }
            _ => {}
        }
        part.push(its);
        before = its;
    }
    names
}

fn assert_none(problems: Vec<String>) {
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn every_text_is_in_both_languages_with_the_same_places() {
    let mut problems = Vec::new();
    for (_, texts, its) in with_texts() {
        assert_eq!(
            texts.keys().collect::<Vec<_>>(),
            LANGUAGES,
            "the languages of {its}"
        );
        let keys: BTreeSet<&String> = texts.values().flat_map(BTreeMap::keys).collect();
        for key in keys {
            let [english, spanish] = LANGUAGES.map(|language| texts[language].get(key));
            match (english, spanish) {
                (Some(english), Some(spanish)) => {
                    // «1» can be written as a word, so one language can say the number of `one` and the other not.
                    if places(english) != places(spanish) {
                        problems.push(format!(
                            "{its}: {key} has other places: {english:?} and {spanish:?}"
                        ));
                    }
                    if english.trim().is_empty() || spanish.trim().is_empty() {
                        problems.push(format!("{its}: {key} is empty"));
                    }
                }
                (None, _) => problems.push(format!("{its}: {key} is not in English")),
                (_, None) => problems.push(format!("{its}: {key} is not in Spanish")),
            }
        }
    }
    assert_none(problems);
}

#[test]
fn the_code_and_the_files_have_the_same_keys() {
    let mut problems = Vec::new();
    for (path, texts, its) in with_texts() {
        let texts = &texts["en"];
        let subjects: BTreeSet<&str> = texts
            .keys()
            .filter_map(|key| key.split('.').next())
            .collect();
        let mut used = BTreeSet::new();
        for source in sources(&path) {
            for literal in &source.literals {
                let key = &literal.text;
                let call = call_of(&source, literal);
                let asks = ["t!(", "say!(", "many!("].contains(&call);
                let like_a_key = key.split_once('.').is_some_and(|(subject, name)| {
                    subjects.contains(subject)
                        && !["js", "json"].contains(&name)
                        && name.chars().all(|its| {
                            its.is_ascii_lowercase() || its.is_ascii_digit() || "._".contains(its)
                        })
                });
                if !asks && !like_a_key {
                    continue;
                }
                let keys = if call == "many!(" {
                    vec![format!("{key}.one"), format!("{key}.other")]
                } else {
                    vec![key.clone()]
                };
                let mut places_of_all = BTreeSet::new();
                for key in keys {
                    match texts.get(&key) {
                        Some(text) => {
                            places_of_all.extend(places(text).into_iter().map(str::to_owned))
                        }
                        None => problems.push(format!(
                            "{}:{}: there is no text {key}",
                            source.file, literal.line
                        )),
                    }
                    used.insert(key);
                }
                if asks {
                    let mut given = given(&source, literal);
                    if call == "many!(" {
                        given.insert("count".into());
                        places_of_all.insert("count".into());
                    }
                    if given != places_of_all {
                        problems.push(format!(
                            "{}:{}: {key} has the places {places_of_all:?} and gets {given:?}",
                            source.file, literal.line
                        ));
                    }
                }
            }
        }
        problems.extend(
            texts
                .keys()
                .filter(|key| !used.contains(*key))
                .map(|key| format!("{its}: nobody uses {key}")),
        );
    }
    assert_none(problems);
}

/// Whether a literal can be something to read: it has a letter of Spanish, two words, or one that starts as a name.
fn reads_as_a_text(text: &str) -> bool {
    let words = |text: &str| {
        text.split(' ')
            .filter(|word| {
                word.chars().count() > 1
                    && word
                        .chars()
                        .all(|its| its.is_alphabetic() || ",.:;…".contains(its))
            })
            .count()
    };
    let as_a_name = text.starts_with(|first: char| first.is_uppercase())
        && text.chars().skip(1).any(char::is_lowercase)
        && text
            .chars()
            .skip(1)
            .all(|its| its.is_lowercase() || its == '…');
    text.contains(|its| "áéíóúüñÁÉÍÓÚÑ¿¡«»".contains(its)) || words(text) > 1 || as_a_name
}

#[test]
fn no_text_for_the_person_is_in_the_code() {
    let mut problems = Vec::new();
    let mut needed = BTreeSet::new();
    let mut all: Vec<PathBuf> = fs::read_dir(crates())
        .expect("the folder of the crates")
        .map(|entry| entry.expect("a crate").path())
        .collect();
    all.sort();
    for path in all {
        for source in sources(&path) {
            for literal in &source.literals {
                let call = call_of(&source, literal);
                if !reads_as_a_text(&literal.text)
                    || FOR_WHO_PROGRAMS.contains(&call)
                    || is_for_the_compiler(&source, literal)
                {
                    continue;
                }
                if let Some(refusal) = REFUSED.iter().find(|text| **text == literal.text) {
                    needed.insert(*refusal);
                    continue;
                }
                let file = NOT_FOR_THE_PERSON
                    .iter()
                    .find(|(file, _)| source.file.contains(file));
                let same = SAME_IN_EVERY_LANGUAGE
                    .iter()
                    .find(|(text, _)| *text == literal.text);
                let code = CODE
                    .iter()
                    .find(|(start, _)| literal.text.replace("\\n", "\n").starts_with(start));
                match file.or(same).or(code) {
                    Some((excuse, _)) => {
                        needed.insert(*excuse);
                    }
                    None => problems.push(format!(
                        "{}:{}: {:?}",
                        source.file, literal.line, literal.text
                    )),
                }
            }
        }
    }
    problems.extend(
        NOT_FOR_THE_PERSON
            .iter()
            .chain(&SAME_IN_EVERY_LANGUAGE)
            .chain(&CODE)
            .map(|(excuse, _)| excuse)
            .chain(&REFUSED)
            .filter(|excuse| !needed.contains(*excuse))
            .map(|excuse| format!("the exception {excuse:?} is not needed")),
    );
    assert_none(problems);
}

/// The pairs of a file of texts of macOS: `"name" = "text";`.
fn texts_of_macos(language: &str) -> BTreeMap<String, String> {
    let file = crates().join(format!("../locales/{language}.lproj/InfoPlist.strings"));
    let text = fs::read_to_string(file).expect("the texts of macOS");
    text.lines()
        .filter_map(|line| {
            line.strip_prefix('"')?
                .strip_suffix("\";")?
                .split_once("\" = \"")
        })
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
        .collect()
}

#[test]
fn what_macos_says_for_bruma_is_in_both_languages() {
    let plist = fs::read_to_string(crates().join("../Info.plist")).expect("the Info.plist");
    let [english, spanish] = LANGUAGES.map(texts_of_macos);
    assert_eq!(
        english.keys().collect::<Vec<_>>(),
        spanish.keys().collect::<Vec<_>>()
    );
    for (name, text) in &spanish {
        let is_empty = text.trim().is_empty() || english[name].trim().is_empty();
        assert!(!is_empty, "{name} is empty");
        let key = if name.ends_with("UsageDescription") {
            format!("<key>{name}</key>\n\t")
        } else {
            String::new()
        };
        assert!(
            plist.contains(&format!("{key}<string>{text}</string>")),
            "{name} says something else in Info.plist"
        );
    }
    for asked in plist
        .split("<key>")
        .filter_map(|rest| rest.split_once("</key>"))
    {
        assert!(
            !asked.0.ends_with("UsageDescription") || spanish.contains_key(asked.0),
            "{} is only in Info.plist",
            asked.0
        );
    }
}
