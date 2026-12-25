//! The address to give to somebody else: without a password, and without what only says who followed it and from where.

use crate::address::without_password;

/// Parameters that a site works the same without, because they only follow people from one site to another.
const FOLLOWERS: [&str; 24] = [
    "_hsenc",
    "_hsmi",
    "_openstat",
    "dclid",
    "fbclid",
    "gbraid",
    "gclid",
    "gclsrc",
    "igsh",
    "igshid",
    "li_fat_id",
    "mc_cid",
    "mc_eid",
    "mkt_tok",
    "msclkid",
    "oly_anon_id",
    "oly_enc_id",
    "srsltid",
    "ttclid",
    "twclid",
    "vero_id",
    "wbraid",
    "wickedid",
    "yclid",
];
/// The ones of a campaign, which are many.
const CAMPAIGN: &str = "utm_";

/// What stays is the same byte for byte: a site may sign its addresses, or read them in its own way.
pub fn clean(url: &str) -> String {
    let url = without_password(url);
    let (address, fragment) = match url.find('#') {
        Some(at) => url.split_at(at),
        None => (url.as_str(), ""),
    };
    let Some((path, query)) = address.split_once('?') else {
        return url;
    };
    let parts: Vec<&str> = query.split('&').filter(|part| !follows(part)).collect();
    if parts.is_empty() {
        format!("{path}{fragment}")
    } else {
        format!("{path}?{}{fragment}", parts.join("&"))
    }
}

fn follows(part: &str) -> bool {
    let name = part.split('=').next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    name.starts_with(CAMPAIGN) || FOLLOWERS.contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn takes_away_only_what_follows_people() {
        for (url, expected) in [
            ("https://a.test/x?utm_source=b&utm_id=1", "https://a.test/x"),
            (
                "https://a.test/x?q=a%20b+c&fbclid=1&&y&UTM_Medium=z#utm_term=1",
                "https://a.test/x?q=a%20b+c&&y#utm_term=1",
            ),
            ("https://a.test/?gclid=1#top", "https://a.test/#top"),
            ("https://ana:clave@a.test/?id=1", "https://a.test/?id=1"),
        ] {
            assert_eq!(clean(url), expected);
        }
    }

    #[test]
    fn leaves_the_rest_as_it_is() {
        for url in [
            "https://a.test/",
            "https://a.test/?",
            "https://a.test/x?utm=1&my_utm_source=2&fbclidx=3&=&a==b",
            "https://a.test/utm_source=1/#/x?utm_source=1",
            "https://a.test/?to=https%3A%2F%2Fb.test%2F%3Futm_source%3D1",
            "about:blank",
        ] {
            assert_eq!(clean(url), url);
        }
    }
}
