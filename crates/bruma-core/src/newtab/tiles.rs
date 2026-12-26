//! The sites that the new tab offers: first the ones that the person fixed, then the ones that they visit the most.

use crate::history::{Used, site};

use super::NewTab;

/// Two rows of five.
pub const MOST: usize = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub address: String,
    pub name: String,
    pub is_fixed: bool,
}

/// A tile that stays where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    pub address: String,
    pub name: String,
}

impl Fixed {
    /// An empty `name` becomes the name of the site.
    pub fn new(address: &str, name: &str) -> Self {
        let name = match name.trim() {
            "" => name_of(site(address), ""),
            name => name.into(),
        };
        Self {
            address: address.into(),
            name,
        }
    }
}

impl NewTab {
    /// How many of the most visited sites are enough to fill what the fixed ones leave.
    pub fn needs(&self) -> usize {
        MOST + self.hidden.len()
    }

    /// One tile for each site in `used`, which starts with the most visited.
    pub fn tiles(&self, used: &[Used]) -> Vec<Tile> {
        let fixed = self.fixed.iter().map(|fixed| Tile {
            address: fixed.address.clone(),
            name: fixed.name.clone(),
            is_fixed: true,
        });
        let is_offered = |used: &&Used| {
            let is_there = |fixed: &Fixed| site(&fixed.address) == used.site;
            !self.hidden.contains(&used.site) && !self.fixed.iter().any(is_there)
        };
        let used = used.iter().filter(is_offered).map(|used| Tile {
            address: used.address.clone(),
            name: name_of(&used.site, &used.title),
            is_fixed: false,
        });
        fixed.chain(used).take(MOST).collect()
    }

    pub fn has_room(&self) -> bool {
        self.fixed.len() < MOST
    }

    /// Puts `new` in the place of the tile with the address `old`, or at the end. Returns false when there is no room.
    pub fn fix(&mut self, old: Option<&str>, new: Fixed) -> bool {
        let place = self.place(old.unwrap_or(&new.address));
        if place.is_none() && !self.has_room() {
            return false;
        }
        self.hidden.retain(|hidden| hidden != site(&new.address));
        let address = new.address.clone();
        let place = match place {
            Some(place) => {
                self.fixed[place] = new;
                place
            }
            None => {
                self.fixed.push(new);
                self.fixed.len() - 1
            }
        };
        self.keep_address_only_at(place, &address);
        if let Some(old) = old.filter(|old| site(old) != site(&address)) {
            // Something else is in its place, and its visits do not bring it back.
            self.remove(old);
        }
        true
    }

    fn keep_address_only_at(&mut self, place: usize, address: &str) {
        let mut at = 0..;
        self.fixed
            .retain(|fixed| at.next() == Some(place) || fixed.address != address);
    }

    /// Stops fixing a tile. Its site can still be offered for its visits.
    pub fn release(&mut self, address: &str) -> bool {
        let place = self.place(address);
        place.map(|place| self.fixed.remove(place)).is_some()
    }

    /// Removes a tile. Its site is not offered again.
    pub fn remove(&mut self, address: &str) {
        self.release(address);
        let site = site(address);
        let is_hidden = self.hidden.iter().any(|hidden| hidden == site);
        let is_fixed = |fixed: &Fixed| self::site(&fixed.address) == site;
        if !is_hidden && !self.fixed.iter().any(is_fixed) {
            self.hidden.push(site.into());
        }
    }

    fn place(&self, address: &str) -> Option<usize> {
        self.fixed.iter().position(|fixed| fixed.address == address)
    }
}

/// What people call `site`, written as in `title` when it is there: "GitHub" and not "Github". A site inside another
/// keeps its whole name, because its first word alone says little.
fn name_of(site: &str, title: &str) -> String {
    let labels: Vec<&str> = site.split('.').collect();
    let word = match labels[..] {
        [name, _] => name,
        // As in `bbc.co.uk`.
        [name, middle, end] if middle.len() <= 3 && end.len() == 2 => name,
        _ => return site.into(),
    };
    let is_number = word.chars().all(|c| c.is_ascii_digit());
    if word.is_empty() || is_number || site.contains(':') {
        return site.into();
    }
    let written = title
        .split(|c: char| !c.is_alphanumeric())
        .find(|part| part.eq_ignore_ascii_case(word));
    if let Some(written) = written {
        return written.into();
    }
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// What to draw for a site without an icon.
pub fn letter(name: &str) -> String {
    let first = name.chars().find(|c| c.is_alphanumeric());
    first.map_or_else(|| "·".into(), |first| first.to_uppercase().collect())
}

/// An index under `colors`, always the same for each site.
pub fn color(address: &str, colors: usize) -> usize {
    let sum = site(address).bytes().fold(7_usize, |sum, byte| {
        sum.wrapping_mul(31) + usize::from(byte)
    });
    sum % colors.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(site: &str) -> Used {
        Used {
            site: site.into(),
            address: format!("https://{site}/"),
            title: String::new(),
        }
    }

    fn shown(new_tab: &NewTab, used: &[Used]) -> Vec<String> {
        let tiles = new_tab.tiles(used).into_iter();
        tiles.map(|tile| site(&tile.address).into()).collect()
    }

    #[test]
    fn the_fixed_ones_go_first_and_no_site_is_twice() {
        let mut new_tab = NewTab::default();
        let visited = ["a.test", "b.test", "c.test"].map(used);
        assert_eq!(shown(&new_tab, &visited), ["a.test", "b.test", "c.test"]);
        assert!(new_tab.fix(None, Fixed::new("https://www.b.test/mine", "")));
        assert_eq!(shown(&new_tab, &visited), ["b.test", "a.test", "c.test"]);
        assert_eq!(new_tab.tiles(&visited)[0].name, "B");
        assert!(new_tab.release("https://www.b.test/mine"));
        assert_eq!(shown(&new_tab, &visited), ["a.test", "b.test", "c.test"]);
    }

    #[test]
    fn one_that_was_taken_away_only_comes_back_when_somebody_adds_it() {
        let mut new_tab = NewTab::default();
        let visited = ["a.test", "b.test"].map(used);
        new_tab.fix(None, Fixed::new("https://a.test/", "A"));
        new_tab.remove("https://a.test/");
        new_tab.remove("https://a.test/");
        assert_eq!(shown(&new_tab, &visited), ["b.test"]);
        assert_eq!((new_tab.hidden.len(), new_tab.needs()), (1, MOST + 1));
        new_tab.fix(None, Fixed::new("https://a.test/", "A"));
        assert_eq!(shown(&new_tab, &visited), ["a.test", "b.test"]);
    }

    #[test]
    fn two_never_have_the_same_address() {
        let mut new_tab = NewTab::default();
        for name in ["a", "b", "c"] {
            new_tab.fix(None, Fixed::new(&format!("https://{name}.test/"), name));
        }
        assert!(new_tab.fix(Some("https://c.test/"), Fixed::new("https://a.test/", "C")));
        let names = |new_tab: &NewTab| -> Vec<String> {
            let tiles = new_tab.tiles(&[]).into_iter();
            tiles.map(|tile| tile.name).collect()
        };
        assert_eq!(names(&new_tab), ["b", "C"]);
        new_tab.remove("https://a.test/");
        assert_eq!(names(&new_tab), ["b"]);
    }

    #[test]
    fn a_fixed_one_that_changes_its_site_does_not_leave_the_old_one() {
        let mut new_tab = NewTab::default();
        let visited = ["a.test", "b.test"].map(used);
        new_tab.fix(None, Fixed::new("https://a.test/", "A"));
        new_tab.fix(Some("https://a.test/"), Fixed::new("https://c.test/", "C"));
        assert_eq!(shown(&new_tab, &visited), ["c.test", "b.test"]);
    }

    #[test]
    fn a_visited_one_that_changes_its_site_does_not_stay() {
        let mut new_tab = NewTab::default();
        let visited = ["a.test", "b.test"].map(used);
        new_tab.fix(Some("https://a.test/"), Fixed::new("https://c.test/", "C"));
        assert_eq!(shown(&new_tab, &visited), ["c.test", "b.test"]);
        new_tab.fix(
            Some("https://b.test/"),
            Fixed::new("https://b.test/", "Bee"),
        );
        assert_eq!(shown(&new_tab, &visited), ["c.test", "b.test"]);
        assert_eq!(new_tab.tiles(&visited)[1].name, "Bee");
    }

    #[test]
    fn there_are_never_more_than_two_rows() {
        let mut new_tab = NewTab::default();
        let visited: Vec<_> = (0..20).map(|n| used(&format!("v{n}.test"))).collect();
        assert_eq!(new_tab.tiles(&visited).len(), MOST);
        for n in 0..MOST {
            let new = Fixed::new(&format!("https://f{n}.test/"), "");
            assert!(new_tab.fix(None, new));
        }
        assert!(!new_tab.fix(None, Fixed::new("https://more.test/", "")));
        // One that is there can still change.
        let changed = Fixed::new("https://other.test/", "Other");
        assert!(new_tab.fix(Some("https://f3.test/"), changed));
        assert_eq!(shown(&new_tab, &visited)[3], "other.test");
    }

    #[test]
    fn a_site_is_called_as_people_do() {
        for (site, title, name) in [
            ("github.com", "GitHub · Build software", "GitHub"),
            ("emol.com", "Noticias", "Emol"),
            ("bbc.co.uk", "BBC - Home", "BBC"),
            ("mail.google.com", "Inbox", "mail.google.com"),
            ("localhost:3000", "App", "localhost:3000"),
            ("127.0.0.1", "", "127.0.0.1"),
        ] {
            assert_eq!(name_of(site, title), name);
        }
        assert_eq!((letter("éxito"), letter("…")), ("É".into(), "·".into()));
        assert_eq!(color("https://a.test/x", 6), color("http://www.a.test/", 6));
    }
}
