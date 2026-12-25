//! Turns what a person types into where it goes.

pub mod clean;
pub mod inner;

use std::fmt::Write;
use std::net::{Ipv4Addr, Ipv6Addr};

use self::inner::Inner;
use crate::search::Engine;

/// Where a person can go.
#[derive(Clone, Debug, PartialEq)]
pub enum Address {
    /// An `http`, `https`, `file` or `about` URL.
    Web(String),
    Inner(Inner),
    /// Any other text, for the engine of the person.
    Search(String),
}

impl Address {
    /// `None` only when there is nothing but white space.
    pub fn from_typed(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let spaced = text.contains(char::is_whitespace);
        if let Some(inner) = Inner::at(text) {
            return Some(Self::Inner(inner));
        }
        Some(if is_url(text, spaced) {
            Self::Web(text.into())
        } else {
            match host_kind(text).filter(|_| !spaced) {
                Some(Host::Local) => Self::Web(format!("http://{text}")),
                Some(Host::Public) => Self::Web(format!("https://{text}")),
                None => Self::Search(text.into()),
            }
        })
    }

    /// Whether `text` is the whole name of a host, with no need to search for it.
    pub fn is_host(text: &str) -> bool {
        host_kind(text).is_some()
    }

    /// The whole of it, with `engine` for what has to be searched.
    pub fn url(&self, engine: Engine) -> String {
        match self {
            Self::Web(url) => url.clone(),
            Self::Inner(inner) => inner.address(),
            Self::Search(text) => engine.results(text),
        }
    }
}

fn is_url(text: &str, spaced: bool) -> bool {
    let starts = |prefix: &str| {
        text.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    ["http://", "https://", "file://"].into_iter().any(starts) || starts("about:") && !spaced
}

enum Host {
    /// Rarely has a certificate.
    Local,
    Public,
}

/// Reads `host[:port][/path]`.
fn host_kind(text: &str) -> Option<Host> {
    let authority = text.split(['/', '?', '#']).next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, Some(port)),
        _ => (authority, None),
    };
    if port.is_some_and(|port| port.parse::<u16>().is_err()) {
        return None;
    }
    let ipv6 = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    if ipv6.is_some_and(|h| h.parse::<Ipv6Addr>().is_ok()) || host.parse::<Ipv4Addr>().is_ok() {
        return Some(Host::Local);
    }
    let labels: Vec<&str> = host.strip_suffix('.').unwrap_or(host).split('.').collect();
    let valid = |label: &&str| {
        !label.is_empty()
            && label
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    let last = labels.last()?;
    if !labels.iter().all(valid) {
        None
    } else if last.eq_ignore_ascii_case("localhost") {
        Some(Host::Local)
    } else {
        let is_domain =
            labels.len() > 1 && last.chars().count() > 1 && last.starts_with(char::is_alphabetic);
        is_domain.then_some(Host::Public)
    }
}

pub(crate) fn percent_encode(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte.into());
        } else {
            write!(out, "%{byte:02X}").expect("writing to a string");
        }
        out
    })
}

/// An address without the user and the password that it may have.
pub fn without_password(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.into();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}{path}")
}

/// What to show of an address when the name of its server does not fit. Who the server belongs to is at the end of the name,
/// so the start goes. `None` when the whole name fits.
pub fn with_end_of_host(url: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if fits(&url[..url.len() - path.len()]) {
        return None;
    }
    let cut = |from: usize| format!("{scheme}://…{}", &host[from..]);
    let starts: Vec<_> = host.char_indices().map(|(at, _)| at).collect();
    let first = starts.partition_point(|from| !fits(&cut(*from)));
    Some(cut(*starts.get(first)?) + path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> String {
        Address::from_typed(text).unwrap().url(Engine::Google)
    }

    #[test]
    fn a_long_server_shows_its_end() {
        let shown = |url: &str| with_end_of_host(url, |text| text.chars().count() <= 24);
        assert_eq!(shown("https://example.com/a/long/path/that/goes/on"), None);
        assert_eq!(
            shown("https://www.bank.com.sign-in.evil.test/www.bank.com").as_deref(),
            Some("https://…gn-in.evil.test/www.bank.com")
        );
        assert_eq!(shown("about:blank"), None);
    }

    #[test]
    fn keeps_urls() {
        for url in [
            "http://example.com",
            "HTTPS://Example.com/a b",
            "file:///tmp/a.html",
            "about:blank",
        ] {
            assert_eq!(typed(url), url);
        }
        assert_eq!(typed("  https://a.b/c \n"), "https://a.b/c");
    }

    #[test]
    fn completes_hosts_with_https() {
        for host in [
            "example.com",
            "example.com.",
            "sub.example.co.uk/path?q=1#x",
            "example.com:8443/a",
            "example.com?q=a.b",
            "año.es",
            "xn--ao-zja.xn--p1ai",
        ] {
            assert_eq!(typed(host), format!("https://{host}"));
        }
    }

    #[test]
    fn completes_local_hosts_with_http() {
        for host in [
            "localhost",
            "localhost:3000/a?b",
            "app.localhost:80",
            "127.0.0.1",
            "192.168.1.1:8080/admin",
            "[::1]",
            "[::1]:3000/x",
        ] {
            assert_eq!(typed(host), format!("http://{host}"));
        }
    }

    #[test]
    fn searches_for_the_rest() {
        for text in [
            "rust",
            "hola mundo",
            "example.com is down",
            "c++ & más?",
            "javascript:alert(1)",
            "data:text/html,x",
            "about: what",
            "3.14",
            "etc.",
            "a..com",
            "1.2.3.999",
            "example.com:http",
            "me@example.com",
            "bruma://nothing",
        ] {
            let search = Address::Search(text.into());
            assert_eq!(Address::from_typed(text), Some(search));
        }
    }

    #[test]
    fn a_page_of_bruma_is_not_searched() {
        let history = Some(Address::Inner(Inner::History));
        assert_eq!(Address::from_typed(" bruma://history "), history);
    }

    #[test]
    fn nothing_typed_is_nothing_to_load() {
        assert_eq!(Address::from_typed(" \t"), None);
    }
}
