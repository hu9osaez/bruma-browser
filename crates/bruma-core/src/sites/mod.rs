//! What the person decided for some sites.

pub mod quirks;
pub mod zooms;

use std::collections::BTreeSet;

/// A site is a host without its `www.`, and covers its subdomains.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sites(Vec<(String, Rule)>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// Nothing is blocked there.
    ShowsAds,
    /// Its tabs never go to sleep.
    StaysAwake,
    /// It gets the user agent of Chrome.
    SeesChrome,
    /// It gets the user agent of Bruma, although Bruma ships another one for it.
    SeesBruma,
    /// It opens windows without a click.
    OpensWindows,
}

impl Rule {
    const NAMES: [(Self, &str); 5] = [
        (Self::ShowsAds, "shows-ads"),
        (Self::StaysAwake, "stays-awake"),
        (Self::SeesChrome, "sees-chrome"),
        (Self::SeesBruma, "sees-bruma"),
        (Self::OpensWindows, "opens-windows"),
    ];
    /// The ones that a person turns on and off. `SeesBruma` is the opposite of `SeesChrome`.
    pub const SWITCHES: [Self; 4] = [
        Self::ShowsAds,
        Self::StaysAwake,
        Self::SeesChrome,
        Self::OpensWindows,
    ];

    pub fn name(self) -> &'static str {
        let found = Self::NAMES.iter().find(|(rule, _)| *rule == self);
        found.expect("every rule has a name").1
    }

    pub fn named(name: &str) -> Option<Self> {
        let found = Self::NAMES.iter().find(|(_, own)| *own == name);
        found.map(|(rule, _)| *rule)
    }
}

impl Sites {
    pub fn new(pairs: Vec<(String, Rule)>) -> Self {
        Self(pairs)
    }

    pub fn pairs(&self) -> &[(String, Rule)] {
        &self.0
    }

    pub fn has(&self, host: &str, rule: Rule) -> bool {
        let mut own = self.0.iter().filter(|(_, own)| *own == rule);
        own.any(|(site, _)| covers(site, host))
    }

    pub fn toggle(&mut self, host: &str, rule: Rule) {
        if self.has(host, rule) {
            self.0
                .retain(|(site, own)| *own != rule || !covers(site, host));
        } else {
            self.0.push((name(host).into(), rule));
        }
    }

    /// Whether the person wants `host` to see Chrome. The rule of the closest site is the one that counts.
    pub fn sees_chrome(&self, host: &str) -> Option<bool> {
        let own = self.0.iter().filter(|(site, _)| covers(site, host));
        let own = own.filter_map(|(site, rule)| match rule {
            Rule::SeesChrome => Some((site.len(), true)),
            Rule::SeesBruma => Some((site.len(), false)),
            _ => None,
        });
        own.max().map(|(_, chrome)| chrome)
    }

    /// Without a rule when `on` is what happens without one.
    pub fn set_sees_chrome(&mut self, host: &str, on: bool, without_rule: bool) {
        let is_about_it = |rule| matches!(rule, Rule::SeesChrome | Rule::SeesBruma);
        self.0
            .retain(|(site, rule)| !is_about_it(*rule) || !covers(site, host));
        if on != without_rule {
            let rule = if on {
                Rule::SeesChrome
            } else {
                Rule::SeesBruma
            };
            self.0.push((name(host).into(), rule));
        }
    }

    /// Takes away every rule of `site`, but not the ones of its subdomains.
    pub fn forget(&mut self, site: &str) {
        self.0.retain(|(own, _)| own != site);
    }

    /// Whether both say the same about `site`.
    pub fn agree(&self, other: &Self, site: &str) -> bool {
        let about = |sites: &Self| -> Vec<_> {
            let own = sites.0.iter().filter(|(own, _)| covers(own, site));
            own.cloned().collect()
        };
        about(self) == about(other)
    }

    /// The sites with rules, in alphabetical order.
    pub fn names(&self) -> BTreeSet<String> {
        self.0.iter().map(|(site, _)| site.clone()).collect()
    }
}

/// `www.com` keeps its `www.`, or it would stand for every site that ends in `.com`.
pub fn name(host: &str) -> &str {
    host.strip_prefix("www.")
        .filter(|rest| rest.contains('.'))
        .unwrap_or(host)
}

pub fn covers(site: &str, host: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::Rule::{SeesBruma, SeesChrome, ShowsAds, StaysAwake};
    use super::*;

    fn off(hosts: &[&str]) -> Sites {
        let mut sites = Sites::default();
        hosts.iter().for_each(|host| sites.toggle(host, ShowsAds));
        sites
    }

    #[test]
    fn covers_a_site_and_its_subdomains() {
        let sites = off(&["www.news.test"]);
        for host in ["news.test", "www.news.test", "m.news.test", "a.b.news.test"] {
            assert!(sites.has(host, ShowsAds), "{host}");
        }
        for host in ["fakenews.test", "news.test.evil.test", "test", ""] {
            assert!(!sites.has(host, ShowsAds), "{host}");
        }
    }

    #[test]
    fn a_subdomain_does_not_cover_its_parent() {
        let sites = off(&["m.news.test"]);
        assert!(sites.has("m.news.test", ShowsAds));
        assert!(!sites.has("news.test", ShowsAds));
    }

    #[test]
    fn a_whole_top_level_domain_is_never_a_site() {
        let sites = off(&["www.com"]);
        assert!(sites.has("www.com", ShowsAds));
        assert!(!sites.has("news.com", ShowsAds));
    }

    #[test]
    fn taking_a_rule_away_removes_every_entry_that_covers_the_host_and_no_other_rule() {
        let mut sites = off(&["m.news.test", "news.test", "other.test"]);
        sites.toggle("news.test", StaysAwake);
        sites.toggle("m.news.test", ShowsAds);
        let left = [
            ("other.test".into(), ShowsAds),
            ("news.test".into(), StaysAwake),
        ];
        assert_eq!(sites.pairs(), left);
    }

    #[test]
    fn the_person_decides_what_a_site_sees_over_what_bruma_ships() {
        let mut sites = Sites::default();
        assert_eq!(sites.sees_chrome("chat.test"), None);
        // As for a site that sees Chrome without a rule.
        sites.set_sees_chrome("www.chat.test", false, true);
        assert_eq!(sites.sees_chrome("web.chat.test"), Some(false));
        sites.set_sees_chrome("chat.test", true, true);
        assert_eq!(sites.pairs(), []);
        sites.set_sees_chrome("chat.test", true, false);
        assert_eq!(sites.sees_chrome("chat.test"), Some(true));
    }

    #[test]
    fn a_subdomain_can_see_something_else_than_its_parent() {
        let pairs = [("m.chat.test", SeesBruma), ("chat.test", SeesChrome)];
        let sites = Sites::new(pairs.map(|(site, rule)| (site.into(), rule)).into());
        assert_eq!(sites.sees_chrome("a.m.chat.test"), Some(false));
        assert_eq!(sites.sees_chrome("web.chat.test"), Some(true));
    }

    #[test]
    fn forgets_a_site_with_all_its_rules_and_no_other() {
        let mut sites = off(&["m.news.test", "news.test"]);
        sites.toggle("news.test", StaysAwake);
        sites.forget("news.test");
        assert_eq!(sites.names(), BTreeSet::from(["m.news.test".into()]));
    }
}
