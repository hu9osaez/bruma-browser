use serde_json::Value;

use crate::address::{Address, percent_encode};

/// How many suggestions to take, and the longest text to ask about or to show, in characters.
const MOST: usize = 5;
const LONGEST: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Engine {
    #[default]
    Google,
    DuckDuckGo,
    Bing,
    Brave,
    Ecosia,
}

impl Engine {
    pub const ALL: [Self; 5] = [
        Self::Google,
        Self::DuckDuckGo,
        Self::Bing,
        Self::Brave,
        Self::Ecosia,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::DuckDuckGo => "duckduckgo",
            Self::Bing => "bing",
            Self::Brave => "brave",
            Self::Ecosia => "ecosia",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|engine| engine.name() == name)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Brave => "Brave Search",
            Self::Ecosia => "Ecosia",
        }
    }

    pub fn results_url(self, text: &str) -> String {
        self.results_url_start().to_owned() + &percent_encode(text)
    }

    pub fn results_url_start(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search?q=",
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Bing => "https://www.bing.com/search?q=",
            Self::Brave => "https://search.brave.com/search?q=",
            Self::Ecosia => "https://www.ecosia.org/search?q=",
        }
    }

    /// Where to ask what others look for after `typed`. `None` when it looks like something that nobody searches, such as an
    /// address, a phone number or a mail: that has no reason to leave the computer.
    pub fn suggestions(self, typed: &str) -> Option<String> {
        let Some(Address::Search(text)) = Address::from_typed(typed) else {
            return None;
        };
        let is_one_word = !text.contains(char::is_whitespace);
        let is_worth_it = text.contains(char::is_alphabetic)
            && !text.contains(['@', '\\'])
            && !text.contains("://")
            && !(is_one_word && text.contains([':', '/']))
            && !text.split_whitespace().any(is_like_an_address)
            && text.chars().count() <= LONGEST;
        let service = match self {
            Self::Google => {
                "https://www.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q="
            }
            Self::DuckDuckGo => "https://duckduckgo.com/ac/?type=list&q=",
            Self::Bing => "https://www.bing.com/osjson.aspx?query=",
            Self::Brave => "https://search.brave.com/api/suggest?q=",
            Self::Ecosia => "https://ac.ecosia.org/?type=list&q=",
        };
        is_worth_it.then(|| service.to_owned() + &percent_encode(&text))
    }
}

/// Reads `["what was asked", ["suggestion", …], …]`, which is how all of them answer. Anything else has no suggestions.
pub fn read_suggestions(answer: &[u8]) -> Vec<String> {
    let answer: Value = serde_json::from_slice(answer).unwrap_or_default();
    let mut found: Vec<String> = Vec::new();
    for text in answer[1].as_array().into_iter().flatten() {
        let text = text.as_str().unwrap_or_default().trim();
        let is_good = !text.is_empty()
            && !text.contains(char::is_control)
            && text.chars().count() <= LONGEST
            && !found.iter().any(|one| one == text);
        if is_good && found.len() < MOST {
            found.push(text.into());
        }
    }
    found
}

/// One with a space in it is a search for `Address`, but what is around the space can still say where somebody goes.
fn is_like_an_address(word: &str) -> bool {
    let host = word.split(['/', '?', '#']).next().unwrap_or_default();
    let has_more = host.len() < word.len();
    word.starts_with('/')
        || word.starts_with("~/")
        || has_more && (host.contains(['.', ':']) || Address::is_host(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_searched_cannot_add_anything_to_the_address() {
        for (text, query) in [
            ("hola mundo", "hola%20mundo"),
            ("c++ & más?", "c%2B%2B%20%26%20m%C3%A1s%3F"),
            ("a&start=9#x", "a%26start%3D9%23x"),
        ] {
            let found = Engine::Google.results_url(text);
            assert_eq!(found, format!("https://www.google.com/search?q={query}"));
        }
    }

    #[test]
    fn only_what_somebody_would_search_is_asked() {
        for (typed, asked) in [
            ("gato", Some("gato")),
            (" año nuevo ", Some("a%C3%B1o%20nuevo")),
            ("site:rust-lang.org box", Some("site%3Arust-lang.org%20box")),
            ("", None),
            ("rust-lang.org", None),
            ("localhost:8080/a", None),
            ("https://example.com/?token=a", None),
            ("mira https://example.com/?token=a", None),
            ("bruma://histo", None),
            ("docs.test/My File", None),
            ("docs.test#private notes", None),
            ("localhost/My File", None),
            ("bank.test/?token=a b", None),
            ("192.168.1.1/admin panel", None),
            ("localhost:8080/a b", None),
            ("/Users/ana/Mis cosas/a.pdf", None),
            ("c/c++ libro", Some("c%2Fc%2B%2B%20libro")),
            ("24/7 farmacia", Some("24%2F7%20farmacia")),
            ("someone@example", None),
            ("escribe a someone@example.com", None),
            ("C:\\a", None),
            ("12.345.678-9", None),
            ("+56 9 1234 5678", None),
        ] {
            let wanted = asked.map(|text| format!("https://duckduckgo.com/ac/?type=list&q={text}"));
            assert_eq!(Engine::DuckDuckGo.suggestions(typed), wanted, "{typed}");
        }
        assert!(Engine::Google.suggestions(&"a".repeat(100)).is_some());
        assert_eq!(Engine::Google.suggestions(&"a".repeat(101)), None);
    }

    #[test]
    fn an_answer_gives_a_few_clean_texts() {
        let long = format!(r#"["a",["{}"]]"#, "a".repeat(101));
        for (answer, wanted) in [
            (r#"["a",["a b","a c"],[],{"x":1}]"#, &["a b", "a c"][..]),
            (
                r#"["a",[" a ","a","","a\u0000b",7,["b"],"c"]]"#,
                &["a", "c"],
            ),
            (
                r#"["a",["1","2","3","4","5","6"]]"#,
                &["1", "2", "3", "4", "5"],
            ),
            (r#"["a",{"b":"c"}]"#, &[]),
            (r#"{"1":["a"]}"#, &[]),
            ("<html>", &[]),
            ("", &[]),
            (&long, &[]),
        ] {
            let found = read_suggestions(answer.as_bytes());
            assert_eq!(found, wanted, "{answer}");
        }
    }

    #[test]
    fn each_one_has_its_own_name() {
        for engine in Engine::ALL {
            assert_eq!(Engine::named(engine.name()), Some(engine));
        }
    }
}
