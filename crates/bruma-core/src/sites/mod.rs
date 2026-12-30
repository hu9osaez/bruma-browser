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
    /// It opens windows without a click.
    OpensWindows,
}

impl Rule {
    pub const SWITCHES: [Self; 3] = [Self::ShowsAds, Self::StaysAwake, Self::OpensWindows];

    pub fn name(self) -> &'static str {
        match self {
            Self::ShowsAds => "shows-ads",
            Self::StaysAwake => "stays-awake",
            Self::OpensWindows => "opens-windows",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::SWITCHES.into_iter().find(|rule| rule.name() == name)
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

    pub fn toggle(&mut self, site: &str, rule: Rule) {
        if self.has(site, rule) {
            self.0
                .retain(|(own, own_rule)| *own_rule != rule || !covers(own, site));
        } else {
            self.0.push((site.into(), rule));
        }
    }

    /// Takes away every rule of `site`, but not the ones of its subdomains.
    pub fn forget(&mut self, site: &str) {
        self.0.retain(|(own, _)| own != site);
    }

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

/// `www.com` and `www.gov.uk` keep their `www.`, or they would stand for every site that ends in `.com` or `.gov.uk`.
pub fn name(host: &str) -> &str {
    host.strip_prefix("www.")
        .filter(|rest| psl::suffix_str(rest) != Some(rest))
        .unwrap_or(host)
}

pub fn covers(site: &str, host: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::Rule::{ShowsAds, StaysAwake};
    use super::*;

    fn off(hosts: &[&str]) -> Sites {
        let mut sites = Sites::default();
        hosts
            .iter()
            .for_each(|host| sites.toggle(name(host), ShowsAds));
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
    fn only_one_www_is_taken_off() {
        assert_eq!(name("www.www.example.com"), "www.example.com");
        let sites = off(&["www.www.example.com"]);
        assert!(sites.has("www.www.example.com", ShowsAds));
        assert!(!sites.has("shop.example.com", ShowsAds));
    }

    #[test]
    fn a_whole_top_level_domain_is_never_a_site() {
        let sites = off(&["www.com"]);
        assert!(sites.has("www.com", ShowsAds));
        assert!(!sites.has("news.com", ShowsAds));
        let sites = off(&["www.gov.uk", "www.github.io"]);
        assert!(sites.has("www.gov.uk", ShowsAds));
        assert!(!sites.has("tax.gov.uk", ShowsAds));
        assert!(!sites.has("somebody.github.io", ShowsAds));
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
    fn forgets_a_site_with_all_its_rules_and_no_other() {
        let mut sites = off(&["m.news.test", "news.test"]);
        sites.toggle("news.test", StaysAwake);
        sites.forget("news.test");
        assert_eq!(sites.names(), BTreeSet::from(["m.news.test".into()]));
    }
}
