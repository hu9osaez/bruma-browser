//! The sites where the user turned blocking off.

/// A site is a host without its `www.`, and covers its subdomains.
#[derive(Default)]
pub struct Sites(Vec<String>);

impl Sites {
    pub fn new(names: Vec<String>) -> Self {
        Self(names)
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    pub fn covers(&self, host: &str) -> bool {
        self.0.iter().any(|site| covers(site, host))
    }

    pub fn toggle(&mut self, host: &str) {
        if self.covers(host) {
            self.0.retain(|site| !covers(site, host));
        } else {
            self.0.push(name(host).into());
        }
    }
}

/// `www.com` keeps its `www.`, or it would stand for every site that ends in `.com`.
pub fn name(host: &str) -> &str {
    host.strip_prefix("www.")
        .filter(|rest| rest.contains('.'))
        .unwrap_or(host)
}

fn covers(site: &str, host: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn off(hosts: &[&str]) -> Sites {
        let mut sites = Sites::default();
        hosts.iter().for_each(|host| sites.toggle(host));
        sites
    }

    #[test]
    fn covers_a_site_and_its_subdomains() {
        let sites = off(&["www.news.test"]);
        for host in ["news.test", "www.news.test", "m.news.test", "a.b.news.test"] {
            assert!(sites.covers(host), "{host}");
        }
        for host in ["fakenews.test", "news.test.evil.test", "test", ""] {
            assert!(!sites.covers(host), "{host}");
        }
    }

    #[test]
    fn a_subdomain_does_not_cover_its_parent() {
        let sites = off(&["m.news.test"]);
        assert!(sites.covers("m.news.test"));
        assert!(!sites.covers("news.test"));
    }

    #[test]
    fn a_whole_top_level_domain_is_never_a_site() {
        let sites = off(&["www.com"]);
        assert!(sites.covers("www.com"));
        assert!(!sites.covers("news.com"));
    }

    #[test]
    fn turning_back_on_removes_every_entry_that_covers_the_host() {
        let mut sites = off(&["m.news.test", "news.test", "other.test"]);
        sites.toggle("m.news.test");
        assert_eq!(sites.names(), ["other.test"]);
    }
}
