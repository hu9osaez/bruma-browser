//! How big the person wants the pages of each site.

use std::collections::BTreeMap;

use crate::sites::{covers, name};

const STEP_FACTOR: f64 = 1.1;
const SMALLEST: f64 = 0.3;
const BIGGEST: f64 = 5.0;

/// By site, which covers its subdomains. A site is not here when it has the size that it would have anyway.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zooms(BTreeMap<String, f64>);

impl Zooms {
    pub fn new(pairs: impl IntoIterator<Item = (String, f64)>) -> Self {
        let pairs = pairs.into_iter();
        Self(pairs.map(|(site, zoom)| (site, round(zoom))).collect())
    }

    pub fn pairs(&self) -> &BTreeMap<String, f64> {
        &self.0
    }

    /// The zoom of `host`. The closest site with one counts.
    pub fn of(&self, host: &str) -> f64 {
        let own = self.0.iter().filter(|(site, _)| covers(site, host));
        let closest = own.max_by_key(|(site, _)| site.len());
        closest.map_or(1.0, |(_, zoom)| *zoom)
    }

    pub fn set(&mut self, host: &str, zoom: f64) {
        let (site, zoom) = (name(host), round(zoom));
        self.0.remove(site);
        if self.of(site) != zoom {
            self.0.insert(site.into(), zoom);
        }
    }

    pub fn forget(&mut self, site: &str) {
        self.0.remove(site);
    }
}

/// Without this the error of each step would add up, and 100 % would never come back.
fn round(zoom: f64) -> f64 {
    let zoom = if zoom.is_finite() { zoom } else { 1.0 };
    (zoom.clamp(SMALLEST, BIGGEST) * 1000.0).round() / 1000.0
}

/// The size next to `zoom`. The steps always go through 100 %.
pub fn step(zoom: f64, bigger: bool) -> f64 {
    let steps = zoom.log(STEP_FACTOR).round() + if bigger { 1.0 } else { -1.0 };
    round(STEP_FACTOR.powf(steps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_a_site_and_the_closest_one_counts() {
        let mut zooms = Zooms::default();
        zooms.set("www.news.test", 1.5);
        assert_eq!(
            (zooms.of("m.news.test"), zooms.of("fakenews.test")),
            (1.5, 1.0)
        );
        zooms.set("m.news.test", 1.0);
        assert_eq!(
            (zooms.of("a.m.news.test"), zooms.of("news.test")),
            (1.0, 1.5)
        );
        zooms.set("m.news.test", 1.5);
        assert_eq!(zooms.pairs().len(), 1);
    }

    #[test]
    fn a_site_at_its_normal_size_is_not_kept() {
        let mut zooms = Zooms::default();
        zooms.set("news.test", 0.9);
        zooms.set("news.test", 1.0);
        assert_eq!(zooms, Zooms::default());
    }

    #[test]
    fn steps_come_back_to_where_they_were_and_stop_at_both_ends() {
        for bigger in [true, false] {
            let mut zooms = vec![1.0];
            while zooms.len() < 40 {
                zooms.push(step(zooms[zooms.len() - 1], bigger));
            }
            assert_eq!(zooms[39], if bigger { BIGGEST } else { SMALLEST });
            zooms.dedup();
            for pair in zooms.windows(2) {
                assert_eq!(step(pair[1], !bigger), pair[0]);
            }
        }
        assert_eq!(step(1.25, true), 1.331);
        assert_eq!(Zooms::new([("a.test".into(), f64::NAN)]).of("a.test"), 1.0);
    }
}
