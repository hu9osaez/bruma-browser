//! Names for downloaded files. Whoever sends a file chooses its name, so it can be anything.

/// Added to a file until all of it is there.
pub const UNFINISHED: &str = ".download";

/// In bytes. The disk takes 255, and there has to be room for a number and for `UNFINISHED`.
const LONGEST: usize = 230;
/// In bytes, with its dot. After a dot there can also be the rest of a sentence.
const LONGEST_EXTENSION: usize = 20;
const NAMELESS: &str = "descarga";

/// A name that stays in its folder, that can be seen there and that the disk takes.
pub fn safe(suggested: &str) -> String {
    let name: String = suggested
        .chars()
        .filter(|c| !turns_text_around(*c))
        .map(|c| {
            if c.is_control() || "/:\\".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    let name = name.trim_end();
    let (stem, extension) = split(name);
    let stem = &stem[..stem.floor_char_boundary(LONGEST - extension.len())];
    if stem.is_empty() {
        return NAMELESS.into();
    }
    format!("{stem}{extension}")
}

/// The same name for the copy number `n`. The first one, 0, has no number.
pub fn numbered(name: &str, n: usize) -> String {
    let (stem, extension) = split(name);
    match n {
        0 => name.into(),
        n => format!("{stem} ({n}){extension}"),
    }
}

/// These make `annexe\u{202e}fdp.app` look like a PDF.
fn turns_text_around(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The extension comes with its dot, and `.tar.gz` is one.
fn split(name: &str) -> (&str, &str) {
    let dot = name.rfind('.').filter(|dot| *dot > 0);
    let Some(dot) = dot.filter(|dot| name.len() - dot <= LONGEST_EXTENSION) else {
        return (name, "");
    };
    let start = name[..dot].strip_suffix(".tar").filter(|s| !s.is_empty());
    name.split_at(start.map_or(dot, str::len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_leave_its_folder_or_hide() {
        for (suggested, name) in [
            ("informe.pdf", "informe.pdf"),
            ("año nuevo.zip", "año nuevo.zip"),
            ("../../.ssh/config", "_.._.ssh_config"),
            ("..", NAMELESS),
            ("", NAMELESS),
            (" . .hola.zip ", "hola.zip"),
            ("a:b\\c\n\0.txt", "a_b_c__.txt"),
            ("annexe\u{202e}fdp.app", "annexefdp.app"),
        ] {
            assert_eq!(safe(suggested), name);
        }
    }

    #[test]
    fn a_long_name_keeps_its_extension() {
        for letter in ["a", "ñ", "😀"] {
            let name = safe(&(letter.repeat(300) + ".tar.gz"));
            assert!(name.ends_with(&format!("{letter}.tar.gz")));
            assert!((numbered(&name, 9999) + UNFINISHED).len() <= 255, "{name}");
        }
        let sentence = safe(&format!("a.{}", "b".repeat(300)));
        assert_eq!(sentence.len(), LONGEST);
    }

    #[test]
    fn the_number_goes_before_the_extension() {
        for (name, second) in [
            ("a.zip", "a (1).zip"),
            ("a.b.tar.gz", "a.b (1).tar.gz"),
            ("LEEME", "LEEME (1)"),
        ] {
            assert_eq!(numbered(name, 0), name);
            assert_eq!(numbered(name, 1), second);
        }
    }
}
