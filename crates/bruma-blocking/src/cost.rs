//! How long a rule of a list can keep a page busy, known before the page has it.
//!
//! Nothing can stop a regular expression that is already running, so one that could take too long never gets there. The
//! answers of YouTube are one line of a megabyte: there, `/":.*?x/` takes 20 s, and the ones that pass take a few milliseconds.

use regex_syntax::ast::parse::Parser;
use regex_syntax::ast::{AssertionKind, Ast, RepetitionKind, RepetitionRange};
use serde_json::Value;

const MOST_WAYS: usize = 8;
/// How many letters the parts that repeat a number of times can take from each place.
const MOST_REPEATED: usize = 100;
const MOST_PATHS: usize = 20;
const LONGEST_PATH: usize = 12;
const MOST_EACH_STEPS: usize = 2;
/// What all the rules of a page can cost together. One is about a millisecond for each megabyte of an answer.
pub const MOST: usize = 200;

pub fn if_allowed(rule: &Value) -> Option<usize> {
    let text = |name: &str| rule[name].as_str();
    // Any other flag changes what the pattern means, and so how long it takes.
    let has_only =
        |flags: &str, known: &str| flags.chars().all(|flag| known.contains(flag)).then_some(());
    if let Some((pattern, flags)) =
        text("url").and_then(|url| url.strip_prefix('/')?.rsplit_once('/'))
    {
        has_only(flags, "gis")?;
        ways(pattern, MatchedText::Address)?;
    }
    match text("do")? {
        "pattern" => {
            has_only(text("flags").unwrap_or_default(), "gs")?;
            Some(3 * ways(text("pattern")?, MatchedText::Answer)?)
        }
        "prune" => {
            let paths = ["paths", "needs"]
                .iter()
                .filter_map(|key| rule[key].as_array());
            let paths: Vec<_> = paths.flatten().filter_map(Value::as_array).collect();
            let is_each =
                |step: &&Value| matches!(step.as_str(), Some("[]" | "{}" | "[-]" | "{-}" | "*"));
            let is_short = |path: &&Vec<Value>| {
                path.len() <= LONGEST_PATH && path.iter().filter(is_each).count() <= MOST_EACH_STEPS
            };
            let reads_again = !rule["by"].is_null();
            let cost = if reads_again { 3 } else { 1 };
            (paths.len() <= MOST_PATHS && paths.iter().all(is_short)).then_some(cost)
        }
        _ => Some(1),
    }
}

#[derive(Clone, Copy)]
enum MatchedText {
    Address,
    Answer,
}

impl MatchedText {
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
fn ways(pattern: &str, text: MatchedText) -> Option<usize> {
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
                // One of them reads this as a letter of the class, and the other as the end of the class.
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
    /// How many letters its counts can take.
    repeated: usize,
}

impl Tries {
    const LETTER: Self = Self {
        ways: 1,
        long: 0,
        repeated: 0,
    };

    /// `None` for too many. Numbers stay small, because each step has to fit.
    fn of(ast: &Ast) -> Option<Self> {
        let tries = match ast {
            Ast::Flags(_) => return None,
            Ast::Group(group) => Self::of(&group.ast)?,
            Ast::Concat(parts) => {
                let mut all = Self::LETTER;
                for part in &parts.asts {
                    let one = Self::of(part)?;
                    all.ways *= one.ways;
                    all.long += one.long;
                    all.repeated += one.repeated;
                    if all.ways > MOST_WAYS || all.repeated > MOST_REPEATED {
                        return None;
                    }
                }
                all
            }
            Ast::Alternation(parts) => {
                let mut all = Self {
                    ways: 0,
                    ..Self::LETTER
                };
                for part in &parts.asts {
                    let one = Self::of(part)?;
                    all.ways += one.ways;
                    all.long = all.long.max(one.long);
                    all.repeated = all.repeated.max(one.repeated);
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
                    _ => {
                        return is_letter(&times.ast).then_some(Self {
                            long: 1,
                            ..Self::LETTER
                        });
                    }
                };
                if most.saturating_sub(least) as usize >= MOST_WAYS {
                    return None;
                }
                let mut ways = 0_usize;
                for number in least..=most {
                    ways = ways.checked_add(one.ways.checked_pow(number)?)?;
                }
                let long = one.long.checked_mul(most as usize)?;
                let repeated = one.repeated.max(1).checked_mul(most as usize)?;
                Self {
                    ways,
                    long,
                    repeated,
                }
            }
            _ => Self::LETTER,
        };
        (tries.ways <= MOST_WAYS && tries.repeated <= MOST_REPEATED).then_some(tries)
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
fn is_rare(ast: &Ast, text: MatchedText) -> bool {
    match ast {
        Ast::Group(group) => is_rare(&group.ast, text),
        Ast::Alternation(parts) => parts.asts.iter().all(|part| {
            Tries::of(part).is_some_and(|tries| tries.long == 0) || is_rare(part, text)
        }),
        Ast::Concat(parts) => match &parts.asts[..] {
            [Ast::Assertion(first), ..] if first.kind == AssertionKind::StartLine => {
                matches!(text, MatchedText::Address)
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
        if_allowed(&json!({ "do": "pattern", "by": "xhr", "url": "player?", "pattern": pattern }))
    }

    fn url(url: &str) -> Option<usize> {
        if_allowed(&json!({ "do": "key", "by": "fetch", "url": url, "key": "ads" }))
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
            // Many letters from each place.
            r#".{100000}x"#,
            r#"(?:.{20}){20}x"#,
            r#".{60}.{60}x"#,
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
    fn a_flag_cannot_change_what_the_pattern_costs() {
        let with = |flags: &str| {
            let pattern = r#""adPlacements.*?x"#;
            if_allowed(&json!({ "do": "pattern", "pattern": pattern, "flags": flags }))
        };
        assert_eq!([with(""), with("g"), with("gs")], [Some(3); 3]);
        assert_eq!([with("i"), with("gi"), with("v"), with("m")], [None; 4]);
        assert_eq!(url("/player/i"), Some(1));
        assert_eq!(url("/player/v"), None);
    }

    #[test]
    fn a_rule_has_a_few_short_paths() {
        let prune = |paths: Vec<Vec<&str>>| {
            if_allowed(&json!({ "do": "prune", "paths": paths, "needs": [] }))
        };
        assert_eq!(
            prune(vec![vec!["[]", "a", "[-]", "b"]; MOST_PATHS]),
            Some(1)
        );
        assert_eq!(prune(vec![vec!["a"]; MOST_PATHS + 1]), None);
        assert_eq!(prune(vec![vec!["a"; LONGEST_PATH + 1]]), None);
        assert_eq!(prune(vec![vec!["*", "*", "*", "a"]]), None);
    }
}
