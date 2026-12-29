//! Which tabs make no sound. Nothing of it goes to the disk: a new run starts with every tab and site able to sound.

use std::collections::BTreeSet;

/// The sites muted in this run. Unlike the rules of a site, one is exactly its host: not its subdomains, nor `www.`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MutedHosts(BTreeSet<String>);

impl MutedHosts {
    pub fn has(&self, host: &str) -> bool {
        self.0.contains(host)
    }

    pub fn set(&mut self, host: &str, muted: bool) {
        if muted {
            self.0.insert(host.into());
        } else {
            self.0.remove(host);
        }
    }
}

/// What the person asked of one tab. `host` is always the one of the page that the tab shows, over http or https.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mute {
    /// It does what its site does.
    #[default]
    Inherit,
    /// Whatever its site does, and wherever it goes.
    Muted,
    /// It sounds although this host is muted, while it stays there.
    UnmutedFor(String),
}

impl Mute {
    pub fn silences(&self, host: Option<&str>, muted: &MutedHosts) -> bool {
        match self {
            Self::Muted => true,
            Self::UnmutedFor(own) if host == Some(own) => false,
            _ => host.is_some_and(|host| muted.has(host)),
        }
    }

    /// The person mutes the tab or lets it sound, while it shows `host`.
    pub fn choose(&mut self, silent: bool, host: Option<&str>, muted: &MutedHosts) {
        *self = match host {
            _ if silent => Self::Muted,
            Some(host) if muted.has(host) => Self::UnmutedFor(host.into()),
            _ => Self::Inherit,
        };
    }

    /// The tab shows `host` now. An exception for another one ends.
    pub fn arrived_at(&mut self, host: Option<&str>) {
        if matches!(self, Self::UnmutedFor(own) if host != Some(own)) {
            *self = Self::Inherit;
        }
    }

    /// Nobody mutes `host` any more, so there is nothing to be an exception to.
    pub fn site_unmuted(&mut self, host: &str) {
        if matches!(self, Self::UnmutedFor(own) if own == host) {
            *self = Self::Inherit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn muted(host: &str) -> MutedHosts {
        let mut muted = MutedHosts::default();
        muted.set(host, true);
        muted
    }

    #[test]
    fn a_muted_site_is_one_host_and_nothing_around_it() {
        let muted = muted("example.com");
        let tab = Mute::default();
        assert!(tab.silences(Some("example.com"), &muted));
        for other in ["video.example.com", "www.example.com", "com", "example.org"] {
            assert!(!tab.silences(Some(other), &muted), "{other}");
        }
        assert!(!tab.silences(None, &muted));
    }

    #[test]
    fn a_tab_that_sounds_on_a_muted_site_is_the_only_one_until_it_leaves() {
        let muted = muted("example.com");
        let (mut tab, other) = (Mute::default(), Mute::default());
        tab.choose(false, Some("example.com"), &muted);
        assert!(!tab.silences(Some("example.com"), &muted));
        assert!(other.silences(Some("example.com"), &muted));

        tab.arrived_at(Some("example.com"));
        assert!(
            !tab.silences(Some("example.com"), &muted),
            "a reload keeps it"
        );

        tab.arrived_at(Some("video.example.com"));
        tab.arrived_at(Some("example.com"));
        assert!(
            tab.silences(Some("example.com"), &muted),
            "it does not come back"
        );
    }

    #[test]
    fn an_exception_ends_with_the_rule_of_its_host() {
        let muted = muted("example.com");
        let mut tab = Mute::default();
        tab.choose(false, Some("example.com"), &muted);
        tab.site_unmuted("example.org");
        assert_eq!(tab, Mute::UnmutedFor("example.com".into()));
        tab.site_unmuted("example.com");
        assert_eq!(tab, Mute::Inherit);
    }

    #[test]
    fn a_muted_tab_stays_so_whatever_happens_to_sites() {
        let mut tab = Mute::default();
        tab.choose(true, Some("example.com"), &MutedHosts::default());
        tab.arrived_at(Some("example.org"));
        tab.arrived_at(None);
        tab.site_unmuted("example.com");
        assert!(tab.silences(Some("example.org"), &MutedHosts::default()));
        assert!(tab.silences(None, &MutedHosts::default()));

        tab.choose(false, Some("example.org"), &MutedHosts::default());
        assert_eq!(tab, Mute::Inherit);
    }
}
