//! How long a rule of a list can keep a page busy, known before the page has it.
//!
//! Nothing can stop a regular expression that is already running, so one that could take too long never gets there. The
//! answers of YouTube are one line of a megabyte: there, `/":.*?x/` takes 20 s, and the ones that pass take a few milliseconds.

use regex_syntax::ast::parse::Parser;
use regex_syntax::ast::{AssertionKind, Ast, RepetitionKind, RepetitionRange};
use serde_json::Value;

/// How many ways a pattern can try from one place. The ones of uBlock Origin have up to 4.
const WAYS: usize = 8;
/// In a rule, and the names in each one. The ones of uBlock Origin have up to 12 and 7.
const PATHS: usize = 20;
const NAMES: usize = 12;
/// How many steps of a path can be "each one".
const EACH: usize = 2;
/// What all the rules of a page can cost together. One is about a millisecond for each megabyte of an answer.
pub const MOST: usize = 200;

/// What `rule` costs, from the ones that `scriptlets` makes. `None` for one that no page can have.
pub fn of(rule: &Value) -> Option<usize> {
    let text = |name: &str| rule[name].as_str();
    // Between slashes it is a pattern, and otherwise a part of the address.
    if let Some((pattern, _)) = text("url").and_then(|url| url.strip_prefix('/')?.rsplit_once('/'))
    {
        ways(pattern, Text::Address)?;
    }
    match text("do")? {
        "pattern" => Some(3 * ways(text("pattern")?, Text::Answer)?),
        "prune" => {
            let paths = ["paths", "needs"]
                .iter()
                .filter_map(|key| rule[key].as_array());
            let paths: Vec<_> = paths.flatten().filter_map(Value::as_array).collect();
            let is_each =
                |step: &&Value| matches!(step.as_str(), Some("[]" | "{}" | "[-]" | "{-}" | "*"));
            let is_short = |path: &&Vec<Value>| {
                path.len() <= NAMES && path.iter().filter(is_each).count() <= EACH
            };
            // One that is only for some answers reads them again.
            let cost = if rule["by"].is_null() { 1 } else { 3 };
            (paths.len() <= PATHS && paths.iter().all(is_short)).then_some(cost)
        }
        _ => Some(1),
    }
}

/// Where a pattern looks.
#[derive(Clone, Copy)]
enum Text {
    Address,
    Answer,
}

impl Text {
    /// Whether only a few places have `start`.
    fn has_few(self, start: &str) -> bool {
        match self {
            // It is short, so it is enough that the pattern does not begin everywhere.
            Self::Address => start.len() >= 3,
            Self::Answer => is_about_ads(start),
        }
    }
}

/// Whether text that begins with `start` is the name of something about ads, like `"adSlots`. An answer has a few of them,
/// and hundreds of other names.
fn is_about_ads(start: &str) -> bool {
    let Some(name) = start.strip_prefix('"') else {
        return false;
    };
    let is_word = |after: &str| after.starts_with(|c: char| c == 's' || c.is_ascii_uppercase());
    name.strip_prefix("ad").is_some_and(is_word) || name.split("Ad").skip(1).any(is_word)
}

/// How many ways `pattern` can try from one place, each as long as the text. `None` when they are too many, when they grow
/// with the text, or when Bruma cannot tell.
fn ways(pattern: &str, text: Text) -> Option<usize> {
    if !means_the_same(pattern) {
        return None;
    }
    // As it is written: what `regex_syntax` makes of it later is simpler than what WebKit runs.
    let ast = Parser::new().parse(pattern).ok()?;
    let tries = Tries::of(&ast)?;
    (tries.long == 0 || tries.long == 1 && is_rare(&ast, text)).then_some(tries.ways)
}

/// Whether the pattern is written in the part of the language that WebKit and `regex_syntax` read in the same way.
fn means_the_same(pattern: &str) -> bool {
    let (mut is_class, mut chars) = (false, pattern.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            // Only signs, and the names of classes: a letter can mean something else.
            '\\' => match chars.next() {
                Some(c) if c.is_ascii_punctuation() && !matches!(c, '<' | '>') => (),
                Some('w' | 'W' | 'd' | 'D' | 's' | 'S') => (),
                Some('b' | 'B') if !is_class && chars.peek() != Some(&'{') => (),
                _ => return false,
            },
            '[' if is_class => return false,
            '[' => {
                is_class = true;
                chars.next_if_eq(&'^');
                // Here it is a letter of the class for one of them, and the end of the class for the other.
                if chars.peek() == Some(&']') {
                    return false;
                }
            }
            ']' => is_class = false,
            '(' if !is_class && chars.next_if_eq(&'?').is_some() => {
                if chars.next() != Some(':') {
                    return false;
                }
            }
            _ => (),
        }
    }
    true
}

struct Tries {
    ways: usize,
    /// How many parts of one way go on for as long as the text.
    long: usize,
}

impl Tries {
    /// `None` for too many. Numbers stay small, because each step has to fit.
    fn of(ast: &Ast) -> Option<Self> {
        let tries = match ast {
            Ast::Flags(_) => return None,
            Ast::Group(group) => Self::of(&group.ast)?,
            Ast::Concat(parts) => {
                let mut all = Self { ways: 1, long: 0 };
                for part in &parts.asts {
                    let one = Self::of(part)?;
                    all.ways *= one.ways;
                    all.long += one.long;
                    if all.ways > WAYS {
                        return None;
                    }
                }
                all
            }
            Ast::Alternation(parts) => {
                let mut all = Self { ways: 0, long: 0 };
                for part in &parts.asts {
                    let one = Self::of(part)?;
                    all.ways += one.ways;
                    all.long = all.long.max(one.long);
                }
                all
            }
            Ast::Repetition(times) => {
                let one = Self::of(&times.ast)?;
                let (least, most) = match &times.op.kind {
                    RepetitionKind::ZeroOrOne => (0, 1),
                    RepetitionKind::Range(RepetitionRange::Exactly(times)) => (*times, *times),
                    RepetitionKind::Range(RepetitionRange::Bounded(least, most)) => (*least, *most),
                    // Something that repeats inside of what repeats can be split in more ways for each letter.
                    _ => return is_letter(&times.ast).then_some(Self { ways: 1, long: 1 }),
                };
                if most.saturating_sub(least) as usize >= WAYS {
                    return None;
                }
                let mut ways = 0_usize;
                for number in least..=most {
                    ways = ways.checked_add(one.ways.checked_pow(number)?)?;
                }
                let long = one.long.checked_mul(most as usize)?;
                Self { ways, long }
            }
            _ => Self { ways: 1, long: 0 },
        };
        (tries.ways <= WAYS).then_some(tries)
    }
}

/// Whether it is always one letter, and there is one way to take it.
fn is_letter(ast: &Ast) -> bool {
    match ast {
        Ast::Group(group) => is_letter(&group.ast),
        Ast::Literal(_) | Ast::Dot(_) | Ast::ClassPerl(_) | Ast::ClassBracketed(_) => true,
        _ => false,
    }
}

/// Whether the parts of the pattern that go on for as long as the text are tried only from a few places.
fn is_rare(ast: &Ast, text: Text) -> bool {
    match ast {
        Ast::Group(group) => is_rare(&group.ast, text),
        Ast::Alternation(parts) => parts.asts.iter().all(|part| {
            Tries::of(part).is_some_and(|tries| tries.long == 0) || is_rare(part, text)
        }),
        Ast::Concat(parts) => match &parts.asts[..] {
            [Ast::Assertion(first), ..] if first.kind == AssertionKind::StartLine => {
                matches!(text, Text::Address)
            }
            parts => {
                let letters = parts.iter().map_while(|part| match part {
                    Ast::Literal(letter) => Some(letter.c),
                    _ => None,
                });
                text.has_few(&letters.collect::<String>())
            }
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn pattern(pattern: &str) -> Option<usize> {
        of(&json!({ "do": "pattern", "by": "xhr", "url": "player?", "pattern": pattern }))
    }

    fn url(url: &str) -> Option<usize> {
        of(&json!({ "do": "key", "by": "fetch", "url": url, "key": "ads" }))
    }

    #[test]
    fn the_patterns_of_the_lists_of_today_are_fine() {
        assert_eq!(
            pattern(r#""adPlacements.*?([A-Z]"\}|"\}{2,4})\}\],"#),
            Some(12)
        );
        assert_eq!(
            pattern(r#""adPlacements.*?("adSlots"|"adBreakHeartbeatParams")"#),
            Some(6)
        );
        for address in [
            "player?",
            "/playlist?",
            r"/^\W+$/",
            r"/\/player(\?|$)/",
            r"/player\?|get_watch|^\W+$/",
            r"/playlist\?list=|\/player(?:\?.+)?$|watch\?[tv]=/",
        ] {
            assert_eq!(url(address), Some(1), "{address}");
        }
    }

    #[test]
    fn a_pattern_that_can_take_too_long_is_not() {
        for slow in [
            // More ways for each letter.
            r#""adSlots(?:\w+)+x"#,
            r#""adSlots(?:\w|\d)*x"#,
            r#""adSlots(?:a?){30}x"#,
            r#""adSlots(?:a|a){9}x"#,
            r#""adSlots\w{0,900}x"#,
            // The text again from each place of the text.
            r#""adSlots.*?a.*?x"#,
            r#""adSlots(?:a.*?){2}x"#,
            // The same, from each place where it begins.
            r".*?x",
            r#"":.*?x"#,
            r#""url.*?x"#,
            r#""ad.*?x"#,
            r#""address.*?x"#,
            r#"(?:a|"adSlots).*?x"#,
            r#"(?:"adSlots)?.*?x"#,
            r"^.*?x",
            // What WebKit reads in another way.
            r#""adSlots(?=.*x)"#,
            r#""adSlots(.)\1"#,
            r#""adSlots(?:[[a]+])x"#,
            r#""adSlots[]a]+x"#,
            r#""adSlots("#,
        ] {
            assert_eq!(pattern(slow), None, "{slow}");
        }
        for slow in [r"/(\w+)+$/", r"/.*.*x/", r"/e.+x/"] {
            assert_eq!(url(slow), None, "{slow}");
        }
    }

    #[test]
    fn a_rule_has_a_few_short_paths() {
        let prune =
            |paths: Vec<Vec<&str>>| of(&json!({ "do": "prune", "paths": paths, "needs": [] }));
        assert_eq!(prune(vec![vec!["[]", "a", "[-]", "b"]; PATHS]), Some(1));
        assert_eq!(prune(vec![vec!["a"]; PATHS + 1]), None);
        assert_eq!(prune(vec![vec!["a"; NAMES + 1]]), None);
        assert_eq!(prune(vec![vec!["*", "*", "*", "a"]]), None);
    }
}
