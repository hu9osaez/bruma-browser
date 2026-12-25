//! What Bruma ships for sites that do not work without it. What the person decided for a site goes first.

use crate::sites::{Rule, Sites, covers};

/// A site that has to see Chrome.
pub struct Quirk {
    pub site: &'static str,
    /// What it does without this, for the person.
    pub reason: &'static str,
    /// When to find out whether it still needs it.
    pub review: Date,
}

/// Year, month and day.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Date(pub u16, pub u8, pub u8);

/// Only sites that somebody saw failing as Bruma and working as Chrome.
pub static QUIRKS: &[Quirk] = &[];

pub fn of(host: &str) -> Option<&'static Quirk> {
    find(QUIRKS, host)
}

fn find<'a>(quirks: &'a [Quirk], host: &str) -> Option<&'a Quirk> {
    quirks.iter().find(|quirk| covers(quirk.site, host))
}

/// Whether `host` has `rule`, because the person or Bruma says so.
pub fn applies(sites: &Sites, host: &str, rule: Rule) -> bool {
    applies_with(QUIRKS, sites, host, rule)
}

fn applies_with(quirks: &[Quirk], sites: &Sites, host: &str, rule: Rule) -> bool {
    match rule {
        Rule::SeesChrome => {
            let own = sites.sees_chrome(host);
            own.unwrap_or_else(|| find(quirks, host).is_some())
        }
        _ => sites.has(host, rule),
    }
}

/// Changes whether `host` has `rule`.
pub fn toggle(sites: &mut Sites, host: &str, rule: Rule) {
    toggle_with(QUIRKS, sites, host, rule);
}

fn toggle_with(quirks: &[Quirk], sites: &mut Sites, host: &str, rule: Rule) {
    match rule {
        Rule::SeesChrome => {
            let on = !applies_with(quirks, sites, host, rule);
            sites.set_sees_chrome(host, on, find(quirks, host).is_some());
        }
        _ => sites.toggle(host, rule),
    }
}

impl Date {
    /// `25 de junio de 2027`
    pub fn text(self) -> String {
        const MONTHS: [&str; 12] = [
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ];
        let Self(year, month, day) = self;
        format!("{day} de {} de {year}", MONTHS[usize::from(month) - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAT: [Quirk; 1] = [Quirk {
        site: "chat.test",
        reason: "",
        review: Date(2027, 6, 25),
    }];

    #[test]
    fn a_quirk_covers_its_site_and_nothing_else() {
        let applies = |host| applies_with(&CHAT, &Sites::default(), host, Rule::SeesChrome);
        for host in ["chat.test", "web.chat.test"] {
            assert!(applies(host), "{host}");
        }
        for host in ["test", "fakechat.test", "chat.test.evil.test"] {
            assert!(!applies(host), "{host}");
        }
    }

    #[test]
    fn the_person_can_turn_a_quirk_off_and_on_again() {
        let mut sites = Sites::default();
        for on in [false, true] {
            toggle_with(&CHAT, &mut sites, "www.chat.test", Rule::SeesChrome);
            let applies = applies_with(&CHAT, &sites, "web.chat.test", Rule::SeesChrome);
            assert_eq!(applies, on);
        }
        assert_eq!(sites, Sites::default());
    }

    #[test]
    fn every_quirk_has_a_real_date_and_a_reason() {
        for quirk in QUIRKS {
            let Date(year, month, day) = quirk.review;
            assert!(year > 2026 && (1..=12).contains(&month) && (1..=31).contains(&day));
            assert!(!quirk.reason.is_empty(), "{}", quirk.site);
        }
    }

    #[test]
    fn dates_have_an_order_and_a_name() {
        assert!(Date(2026, 12, 31) < Date(2027, 1, 1));
        assert!(Date(2027, 1, 31) < Date(2027, 2, 1));
        assert_eq!(Date(2027, 6, 25).text(), "25 de junio de 2027");
    }
}
