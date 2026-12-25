//! The engines that can look for what is not an address.

use crate::address::percent_encode;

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

    /// In the file with the settings.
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

    /// The address with what it finds.
    pub fn results(self, text: &str) -> String {
        self.results_page().to_owned() + &percent_encode(text)
    }

    /// How the address of everything that it finds starts.
    pub fn results_page(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search?q=",
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Bing => "https://www.bing.com/search?q=",
            Self::Brave => "https://search.brave.com/search?q=",
            Self::Ecosia => "https://www.ecosia.org/search?q=",
        }
    }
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
            let found = Engine::Google.results(text);
            assert_eq!(found, format!("https://www.google.com/search?q={query}"));
        }
    }

    #[test]
    fn each_one_has_its_own_name() {
        for engine in Engine::ALL {
            assert_eq!(Engine::named(engine.name()), Some(engine));
        }
    }
}
