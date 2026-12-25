//! The ordered pages of a window and which one is in front.

pub struct Tabs<P> {
    pages: Vec<P>,
    active: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    Front,
    Behind,
}

#[derive(Debug, PartialEq)]
pub enum Closed<P> {
    Page(P),
    /// It was the only tab, so it is still there: the window has to close instead.
    Window,
}

impl<P> Tabs<P> {
    pub fn new(page: P) -> Self {
        Self {
            pages: vec![page],
            active: 0,
        }
    }

    pub fn pages(&self) -> &[P] {
        &self.pages
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &P {
        &self.pages[self.active]
    }

    pub fn pages_mut(&mut self) -> &mut [P] {
        &mut self.pages
    }

    pub fn active_mut(&mut self) -> &mut P {
        &mut self.pages[self.active]
    }

    /// Inserts `page` right after the active tab.
    pub fn open(&mut self, page: P, placement: Placement) {
        self.pages.insert(self.active + 1, page);
        if placement == Placement::Front {
            self.active += 1;
        }
    }

    /// The one in front stays in front.
    pub fn put_before(&mut self, pages: Vec<P>) {
        self.active += pages.len();
        self.pages.splice(..0, pages);
    }

    /// Returns false when there is no such tab.
    pub fn select(&mut self, index: usize) -> bool {
        let exists = index < self.pages.len();
        if exists {
            self.active = index;
        }
        exists
    }

    pub fn select_next(&mut self) {
        self.active = (self.active + 1) % self.pages.len();
    }

    pub fn select_previous(&mut self) {
        self.active = self.active.checked_sub(1).unwrap_or(self.pages.len() - 1);
    }

    /// Closing the active tab shows the one that takes its place, or the new last one. `None` when there is no such tab.
    pub fn close(&mut self, index: usize) -> Option<Closed<P>> {
        if index >= self.pages.len() {
            return None;
        }
        if self.pages.len() == 1 {
            return Some(Closed::Window);
        }
        let page = self.pages.remove(index);
        if index < self.active || self.active == self.pages.len() {
            self.active -= 1;
        }
        Some(Closed::Page(page))
    }
}

#[cfg(test)]
mod tests {
    use super::Placement::{Behind, Front};
    use super::*;

    fn tabs(pages: &str, active: usize) -> Tabs<char> {
        Tabs {
            pages: pages.chars().collect(),
            active,
        }
    }

    fn shape(tabs: &Tabs<char>) -> (String, char) {
        (tabs.pages.iter().collect(), *tabs.active())
    }

    #[test]
    fn opens_next_to_the_active_tab() {
        let mut t = Tabs::new('a');
        t.open('b', Front);
        assert_eq!(shape(&t), ("ab".into(), 'b'));
        t.select(0);
        t.open('c', Behind);
        assert_eq!(shape(&t), ("acb".into(), 'a'));
    }

    #[test]
    fn what_goes_before_leaves_the_same_tab_in_front() {
        let mut t = tabs("ab", 1);
        t.put_before(vec!['c', 'd']);
        assert_eq!(shape(&t), ("cdab".into(), 'b'));
    }

    #[test]
    fn selects_only_tabs_that_exist() {
        let mut t = tabs("abc", 0);
        assert!(t.select(2));
        assert!(!t.select(3));
        assert_eq!(*t.active(), 'c');
    }

    #[test]
    fn steps_wrap_around() {
        let mut t = tabs("abc", 2);
        t.select_next();
        assert_eq!(*t.active(), 'a');
        t.select_previous();
        assert_eq!(*t.active(), 'c');
        t.select_previous();
        assert_eq!(*t.active(), 'b');
    }

    #[test]
    fn closing_keeps_a_sensible_tab_in_front() {
        for (active, close, left, front) in [
            (1, 1, "ac", 'c'),
            (2, 2, "ab", 'b'),
            (2, 0, "bc", 'c'),
            (0, 2, "ab", 'a'),
        ] {
            let mut t = tabs("abc", active);
            let gone = "abc".chars().nth(close).unwrap();
            assert_eq!(t.close(close), Some(Closed::Page(gone)));
            assert_eq!(shape(&t), (left.into(), front));
        }
    }

    #[test]
    fn closing_the_only_tab_asks_for_the_window() {
        let mut t = Tabs::new('a');
        assert_eq!(t.close(1), None);
        assert_eq!(t.close(0), Some(Closed::Window));
        assert_eq!(shape(&t), ("a".into(), 'a'));
    }
}
