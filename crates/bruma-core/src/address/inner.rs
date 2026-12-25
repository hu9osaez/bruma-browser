//! The pages that Bruma draws on its own. Their addresses are only names: no page of the web can go to one.

use std::borrow::Cow;

use rust_i18n::t;

/// How the addresses of the pages of Bruma begin.
pub const SCHEME: &str = "bruma";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inner {
    NewTab,
    Welcome,
    History,
    Downloads,
    Extensions,
}

impl Inner {
    pub const ALL: [Self; 5] = [
        Self::NewTab,
        Self::Welcome,
        Self::History,
        Self::Downloads,
        Self::Extensions,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::NewTab => "newtab",
            Self::Welcome => "welcome",
            Self::History => "history",
            Self::Downloads => "downloads",
            Self::Extensions => "extensions",
        }
    }

    pub fn title(self) -> Cow<'static, str> {
        match self {
            Self::NewTab => t!("pages.new_tab"),
            Self::Welcome => t!("pages.welcome"),
            Self::History => t!("pages.history"),
            Self::Downloads => t!("pages.downloads"),
            Self::Extensions => t!("pages.extensions"),
        }
    }

    pub fn address(self) -> String {
        format!("{SCHEME}://{}", self.name())
    }

    /// The one with this whole address.
    pub fn at(address: &str) -> Option<Self> {
        let (scheme, name) = address.split_once("://")?;
        let name = name.strip_suffix('/').unwrap_or(name);
        let is = |inner: &Self| inner.name().eq_ignore_ascii_case(name);
        let own = scheme.eq_ignore_ascii_case(SCHEME);
        Self::ALL.into_iter().filter(|_| own).find(is)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_one_is_at_its_address() {
        for inner in Inner::ALL {
            assert_eq!(Inner::at(&inner.address()), Some(inner));
        }
        assert_eq!(Inner::at("BRUMA://History/"), Some(Inner::History));
    }

    #[test]
    fn nothing_else_is_one() {
        for address in [
            "bruma://",
            "bruma://history/a",
            "bruma://history?q=a",
            "bruma:history",
            "https://history",
            "history",
        ] {
            assert_eq!(Inner::at(address), None, "{address}");
        }
    }
}
