//! The ordered pages of a window, the groups that some of them are in, and which one is in front.

pub mod layout;
pub mod memory;
pub mod open_tabs;
pub mod palette;

use std::fmt;
use std::ops::Range;
use std::str::FromStr;

/// What goes in the strip.
pub trait Member {
    /// Whether it can be in a group.
    fn joins_groups(&self) -> bool {
        true
    }
}

/// The pages of a group are next to each other, every group has one, and the one in front is never in a collapsed group.
pub struct Tabs<P> {
    slots: Vec<Slot<P>>,
    groups: Vec<Group>,
    active: usize,
    /// How many groups there have been. No two have the same identity.
    made: u32,
}

struct Slot<P> {
    page: P,
    group: Option<GroupId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupId(u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: GroupId,
    pub look: Look,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Empty for a group without one.
    pub name: String,
    pub color: Color,
    /// Whether its tabs are out of sight.
    pub collapsed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Color {
    #[default]
    Grey,
    Blue,
    Red,
    Yellow,
    Green,
    Pink,
    Purple,
    Cyan,
    Orange,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Next to the tab in front and in its group, if it can be there. It takes its place.
    Front,
    /// Next to the tab in front and in its group.
    Behind,
    /// At the end and in front.
    Last,
}

/// Somewhere to move a tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Position of the tab that will be next, counted before the move. The number of tabs for the end.
    pub before: usize,
    pub group: Option<GroupId>,
}

#[derive(Debug, PartialEq)]
pub enum Closed<P> {
    Page(P),
    /// It was the only tab, so it is still there: the window has to close instead.
    Window,
}

impl Color {
    /// In the order that new groups take them.
    pub const ALL: [(Self, &str); 9] = [
        (Self::Blue, "blue"),
        (Self::Red, "red"),
        (Self::Yellow, "yellow"),
        (Self::Green, "green"),
        (Self::Pink, "pink"),
        (Self::Purple, "purple"),
        (Self::Cyan, "cyan"),
        (Self::Orange, "orange"),
        (Self::Grey, "grey"),
    ];

    pub fn name(self) -> &'static str {
        let found = Self::ALL.iter().find(|(color, _)| *color == self);
        found.expect("every color has a name").1
    }

    pub fn named(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, own)| *own == name);
        found.map(|(color, _)| *color)
    }
}

impl fmt::Display for GroupId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for GroupId {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

impl<P: Member> Tabs<P> {
    pub fn new(page: P) -> Self {
        Self {
            slots: vec![Slot { page, group: None }],
            groups: Vec::new(),
            active: 0,
            made: 0,
        }
    }

    #[expect(
        clippy::len_without_is_empty,
        reason = "the window closes with its last tab"
    )]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn pages(&self) -> impl Iterator<Item = &P> {
        self.slots.iter().map(|slot| &slot.page)
    }

    pub fn pages_mut(&mut self) -> impl Iterator<Item = &mut P> {
        self.slots.iter_mut().map(|slot| &mut slot.page)
    }

    /// `index` has to be a tab that exists.
    pub fn page_mut(&mut self, index: usize) -> &mut P {
        &mut self.slots[index].page
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &P {
        &self.slots[self.active].page
    }

    pub fn active_mut(&mut self) -> &mut P {
        self.page_mut(self.active)
    }

    /// In no particular order.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    /// `None` too for a tab that is not there.
    pub fn group_of(&self, index: usize) -> Option<GroupId> {
        self.slots.get(index)?.group
    }

    /// Whether the tab is in a collapsed group.
    pub fn is_hidden(&self, index: usize) -> bool {
        let group = self.group_of(index).and_then(|id| self.group(id));
        group.is_some_and(|group| group.look.collapsed)
    }

    /// The positions of its tabs.
    pub fn range(&self, id: GroupId) -> Option<Range<usize>> {
        let is_in = |slot: &Slot<P>| slot.group == Some(id);
        let start = self.slots.iter().position(is_in)?;
        let len = self.slots[start..].iter().take_while(|slot| is_in(slot));
        Some(start..start + len.count())
    }

    pub fn open(&mut self, page: P, placement: Placement) {
        let (index, group) = match placement {
            Placement::Front | Placement::Behind => {
                let group = self.group_of(self.active);
                match group.and_then(|id| self.range(id)) {
                    // The next place is in the group.
                    Some(range) if !page.joins_groups() => (range.end, None),
                    _ => (self.active + 1, group),
                }
            }
            Placement::Last => (self.len(), None),
        };
        self.insert(index, Slot { page, group });
        if placement != Placement::Behind {
            self.active = index;
        }
    }

    /// Opens a page that was closed, in the group where it was. The group comes back too when it is gone.
    pub fn reopen(&mut self, page: P, group: Option<Group>) {
        let id = group.as_ref().map(|group| group.id);
        let own = id.and_then(|id| self.range(id));
        let front = self.group_of(self.active).and_then(|id| self.range(id));
        let index = own.or(front).map_or(self.active + 1, |range| range.end);
        self.groups
            .extend(group.filter(|group| self.group(group.id).is_none()));
        self.insert(index, Slot { page, group: id });
        self.select(index);
    }

    /// The tabs of another time, each with the position in `looks` of its group. The one in front stays in front.
    pub fn put_before(&mut self, pages: Vec<(P, Option<usize>)>, looks: Vec<Look>) {
        let first = self.made;
        self.made += looks.len() as u32;
        let groups = (first..).map(GroupId).zip(looks);
        self.groups
            .extend(groups.map(|(id, look)| Group { id, look }));
        let mut last = None;
        let mut ended = Vec::new();
        let mut slots = Vec::new();
        for (page, group) in pages {
            let id = group.map(|group| GroupId(first + group as u32));
            // A file can say anything. A group that already ended does not start again.
            let id = id.filter(|id| self.group(*id).is_some() && !ended.contains(id));
            if last != id {
                ended.extend(last);
                last = id;
            }
            slots.push(Slot { page, group: id });
        }
        self.active += slots.len();
        self.slots.splice(..0, slots);
        self.drop_empty_groups();
    }

    /// Returns false when there is no such tab.
    pub fn select(&mut self, index: usize) -> bool {
        let exists = index < self.len();
        if exists {
            self.active = index;
            self.uncover();
        }
        exists
    }

    /// Goes over the tabs of collapsed groups.
    pub fn select_next(&mut self) {
        let after = (self.active + 1..self.len()).chain(0..self.active);
        self.active = self.first_in_sight(after).unwrap_or(self.active);
    }

    pub fn select_previous(&mut self) {
        let after = (self.active + 1..self.len()).rev();
        let before = (0..self.active).rev();
        self.active = self
            .first_in_sight(before.chain(after))
            .unwrap_or(self.active);
    }

    /// Closing the active tab shows the next one in sight, or the last before it. `None` when there is no such tab.
    pub fn close(&mut self, index: usize) -> Option<Closed<P>> {
        if index >= self.len() {
            return None;
        }
        if self.len() == 1 {
            return Some(Closed::Window);
        }
        let page = self.slots.remove(index).page;
        self.drop_empty_groups();
        if index < self.active {
            self.active -= 1;
        } else if index == self.active {
            let next = self.in_sight_from(index);
            self.active = next.unwrap_or(index.min(self.len() - 1));
            self.uncover();
        }
        Some(Closed::Page(page))
    }

    /// Returns false for a place that would break a group in two, for one in a group that the tab cannot join, and for a
    /// tab or a group that is not there.
    pub fn move_tab(&mut self, index: usize, to: Place) -> bool {
        if index >= self.len() || to.before > self.len() {
            return false;
        }
        if to.group.is_some() && !self.slots[index].page.joins_groups() {
            return false;
        }
        let group_at = |index: usize| self.group_of(index);
        let left = (0..to.before).rev().find(|i| *i != index);
        let right = (to.before..self.len()).find(|i| *i != index);
        let (left, right) = (left.and_then(group_at), right.and_then(group_at));
        let fits = if left.is_some() && left == right {
            to.group == left
        } else {
            let is_alone = to.group.and_then(|id| self.range(id)) == Some(index..index + 1);
            to.group.is_none() || to.group == left || to.group == right || is_alone
        };
        if fits {
            self.slots[index].group = to.group;
            self.shift(index..index + 1, to.before);
            self.drop_empty_groups();
            self.uncover();
        }
        fits
    }

    /// Puts a tab at the end of a group.
    pub fn join(&mut self, index: usize, id: GroupId) -> bool {
        let group = Some(id);
        let before = self.range(id).map(|range| range.end);
        before.is_some_and(|before| self.move_tab(index, Place { before, group }))
    }

    /// Takes a tab out of its group, to the place after it.
    pub fn leave(&mut self, index: usize) -> bool {
        let own = self.group_of(index).and_then(|id| self.range(id));
        own.is_some_and(|range| {
            let before = range.end;
            self.move_tab(
                index,
                Place {
                    before,
                    group: None,
                },
            )
        })
    }

    /// A group with only this tab, which leaves the one where it was. `None` when there is no such tab, or it cannot be in one.
    pub fn new_group(&mut self, index: usize) -> Option<GroupId> {
        let page = &self.slots.get(index)?.page;
        if !page.joins_groups() {
            return None;
        }
        let own = self.group_of(index).and_then(|id| self.range(id));
        let index = own.map_or(index, |range| {
            self.leave(index);
            range.end - 1
        });
        let is_free = |color: &Color| self.groups.iter().all(|group| group.look.color != *color);
        let mut colors = Color::ALL.iter().map(|(color, _)| *color);
        let again = Color::ALL[self.made as usize % Color::ALL.len()].0;
        let color = colors.find(is_free).unwrap_or(again);
        let id = GroupId(self.made);
        self.made += 1;
        let look = Look {
            color,
            ..Look::default()
        };
        self.groups.push(Group { id, look });
        self.slots[index].group = Some(id);
        Some(id)
    }

    /// `before` is like the one of `Place`. Returns false for the middle of another group.
    pub fn move_group(&mut self, id: GroupId, before: usize) -> bool {
        let Some(range) = self.range(id).filter(|_| before <= self.len()) else {
            return false;
        };
        if (range.start..=range.end).contains(&before) {
            return true;
        }
        let left = before.checked_sub(1).and_then(|index| self.group_of(index));
        let fits = left.is_none() || left != self.group_of(before);
        if fits {
            self.shift(range, before);
        }
        fits
    }

    /// Hides or shows the tabs of a group. The one in front gives its place to one in sight. Returns false when there is none, and then nothing changes.
    pub fn toggle(&mut self, id: GroupId) -> bool {
        let Some(range) = self.range(id) else {
            return false;
        };
        let is_open = self.group(id).is_some_and(|group| !group.look.collapsed);
        if is_open && range.contains(&self.active) {
            let outside = (range.end..self.len()).chain((0..range.start).rev());
            let Some(front) = self.first_in_sight(outside) else {
                return false;
            };
            self.active = front;
        }
        self.change(id, |look| look.collapsed = is_open)
    }

    pub fn rename(&mut self, id: GroupId, name: String) -> bool {
        self.change(id, |look| look.name = name)
    }

    pub fn paint(&mut self, id: GroupId, color: Color) -> bool {
        self.change(id, |look| look.color = color)
    }

    /// Its tabs stay where they are.
    pub fn ungroup(&mut self, id: GroupId) -> bool {
        let exists = self.group(id).is_some();
        for slot in &mut self.slots {
            slot.group = slot.group.filter(|own| *own != id);
        }
        self.drop_empty_groups();
        exists
    }

    fn change(&mut self, id: GroupId, change: impl FnOnce(&mut Look)) -> bool {
        let group = self.groups.iter_mut().find(|group| group.id == id);
        group.map(|group| change(&mut group.look)).is_some()
    }

    fn insert(&mut self, index: usize, slot: Slot<P>) {
        self.slots.insert(index, slot);
        if index <= self.active {
            self.active += 1;
        }
    }

    /// Moves some tabs in a row to the place before another, counted before the move.
    fn shift(&mut self, range: Range<usize>, before: usize) {
        let len = range.len();
        let is_moved = range.contains(&self.active);
        if before > range.end {
            self.slots[range.start..before].rotate_left(len);
            if is_moved {
                self.active += before - range.end;
            } else if (range.end..before).contains(&self.active) {
                self.active -= len;
            }
        } else if before < range.start {
            self.slots[before..range.end].rotate_right(len);
            if is_moved {
                self.active -= range.start - before;
            } else if (before..range.start).contains(&self.active) {
                self.active += len;
            }
        }
    }

    fn drop_empty_groups(&mut self) {
        let slots = &self.slots;
        self.groups
            .retain(|group| slots.iter().any(|slot| slot.group == Some(group.id)));
    }

    /// The group of the tab in front opens.
    fn uncover(&mut self) {
        if let Some(id) = self.group_of(self.active) {
            self.change(id, |look| look.collapsed = false);
        }
    }

    fn in_sight_from(&self, index: usize) -> Option<usize> {
        self.first_in_sight((index..self.len()).chain((0..index).rev()))
    }

    fn first_in_sight(&self, mut order: impl Iterator<Item = usize>) -> Option<usize> {
        order.find(|index| !self.is_hidden(*index))
    }
}

#[cfg(test)]
mod tests {
    use super::Placement::{Behind, Front, Last};
    use super::*;

    /// A letter for each tab, in capitals the one in front. `(ab)` is a group and `[ab]` is a collapsed one.
    /// `#` stays out of the groups.
    impl Member for char {
        fn joins_groups(&self) -> bool {
            *self != '#'
        }
    }
    impl Member for usize {}
    impl Member for i32 {}

    fn tabs(text: &str) -> Tabs<char> {
        let (mut pages, mut looks) = (Vec::new(), Vec::new());
        let (mut group, mut front) = (None, 0);
        for letter in text.chars() {
            match letter {
                '(' | '[' => {
                    group = Some(looks.len());
                    looks.push(Look {
                        collapsed: letter == '[',
                        ..Look::default()
                    });
                }
                ')' | ']' => group = None,
                _ => {
                    if letter.is_uppercase() {
                        front = pages.len();
                    }
                    pages.push((letter.to_ascii_lowercase(), group));
                }
            }
        }
        let mut tabs = Tabs::new('-');
        tabs.put_before(pages, looks);
        tabs.select(front);
        tabs.close(tabs.len() - 1);
        tabs
    }

    fn text(tabs: &Tabs<char>) -> String {
        let mut text = String::new();
        for (index, page) in tabs.pages().enumerate() {
            let group = tabs.group_of(index);
            let marks = group.map(|id| match tabs.group(id).unwrap().look.collapsed {
                true => ('[', ']'),
                false => ('(', ')'),
            });
            let borders_on = |other: Option<usize>| {
                other.is_some_and(|other| tabs.group_of(other) == group && other < tabs.len())
            };
            text.extend(
                marks
                    .filter(|_| !borders_on(index.checked_sub(1)))
                    .map(|m| m.0),
            );
            text.push(if index == tabs.active_index() {
                page.to_ascii_uppercase()
            } else {
                *page
            });
            text.extend(marks.filter(|_| !borders_on(Some(index + 1))).map(|m| m.1));
        }
        text
    }

    fn group(tabs: &Tabs<char>, index: usize) -> GroupId {
        tabs.group_of(index).unwrap()
    }

    #[test]
    fn a_tab_that_no_group_takes_goes_after_the_group_and_never_joins_one() {
        for placement in [Front, Behind] {
            let mut t = tabs("(Ab)c");
            t.open('#', placement);
            assert_eq!(t.pages().collect::<String>(), "ab#c");
            assert_eq!(t.group_of(2), None);
            assert_eq!(t.active_index(), if placement == Front { 2 } else { 0 });

            let id = group(&t, 0);
            let inside = Place {
                before: 1,
                group: Some(id),
            };
            assert!(!t.join(2, id) && !t.move_tab(2, inside));
            assert_eq!(t.new_group(2), None);
            assert_eq!(t.pages().collect::<String>(), "ab#c");
            assert_eq!((t.group_of(2), t.groups().len()), (None, 1));
        }
    }

    #[test]
    fn opens_next_to_the_active_tab_and_in_its_group_or_at_the_end() {
        for (before, placement, after) in [
            ("Ab", Front, "aXb"),
            ("Ab", Behind, "Axb"),
            ("Ab", Last, "abX"),
            ("(Ab)c", Behind, "(Axb)c"),
            ("(aB)c", Front, "(abX)c"),
            ("a(B)", Last, "a(b)X"),
        ] {
            let mut t = tabs(before);
            t.open('x', placement);
            assert_eq!(text(&t), after);
        }
    }

    #[test]
    fn a_closed_tab_comes_back_to_its_group() {
        let mut t = tabs("(ab)C");
        let own = t.group(group(&t, 0)).cloned();
        t.reopen('x', own.clone());
        assert_eq!(text(&t), "(abX)c");
        t.reopen('y', None);
        assert_eq!(text(&t), "(abx)Yc", "not in the group in front");
        while t.group_of(0).is_some() {
            t.close(0);
        }
        t.reopen('z', own.clone());
        assert_eq!(
            (text(&t), t.groups()),
            ("y(Z)c".into(), &[own.unwrap()][..])
        );
    }

    #[test]
    fn what_goes_before_leaves_the_same_tab_in_front() {
        let mut t = tabs("a(B)");
        let looks = vec![Look::default(); 2];
        t.put_before(vec![('c', Some(0)), ('d', None)], looks);
        assert_eq!(text(&t), "(c)da(B)");
        assert_eq!(t.groups().len(), 2, "the one without tabs is not there");
    }

    #[test]
    fn a_group_that_a_file_breaks_in_two_keeps_its_first_part() {
        let mut t = Tabs::new('z');
        let pages = [Some(0), None, Some(0), Some(7), Some(1), Some(0), Some(1)];
        t.put_before(
            "abcdefg".chars().zip(pages).collect(),
            vec![Look::default(); 2],
        );
        assert_eq!(text(&t), "(a)bcd(e)fgZ");
    }

    #[test]
    fn selects_only_tabs_that_exist_and_opens_their_group() {
        let mut t = tabs("Ab[c]");
        assert!(t.select(2));
        assert!(!t.select(3));
        assert_eq!(text(&t), "ab(C)");
    }

    #[test]
    fn steps_wrap_around_and_go_over_collapsed_groups() {
        let mut t = tabs("a[b]C");
        t.select_next();
        assert_eq!(text(&t), "A[b]c");
        t.select_previous();
        assert_eq!(text(&t), "a[b]C");
        t.select_previous();
        assert_eq!(text(&t), "A[b]c");
        let mut alone = tabs("A[b]");
        alone.select_next();
        assert_eq!(text(&alone), "A[b]");
    }

    #[test]
    fn closing_keeps_a_sensible_tab_in_front() {
        for (before, close, after) in [
            ("aBc", 1, "aC"),
            ("abC", 2, "aB"),
            ("abC", 0, "bC"),
            ("Abc", 2, "Ab"),
            ("aB[c]d", 1, "a[c]D"),
            ("aB[c]", 1, "A[c]"),
            ("[ab]C", 2, "(aB)"),
            ("(A)b", 0, "B"),
        ] {
            let mut t = tabs(before);
            assert!(matches!(t.close(close), Some(Closed::Page(_))));
            assert_eq!(text(&t), after, "{before} without {close}");
        }
    }

    #[test]
    fn closing_the_only_tab_asks_for_the_window() {
        let mut t = Tabs::new('a');
        assert_eq!(t.close(1), None);
        assert_eq!(t.close(0), Some(Closed::Window));
        assert_eq!(text(&t), "A");
    }

    #[test]
    fn a_tab_moves_where_no_group_breaks() {
        for (before, index, to, into, after) in [
            ("aBc", 0, 3, None, Some("Bca")),
            ("abC", 2, 0, None, Some("Cab")),
            ("aBc", 1, 1, None, Some("aBc")),
            ("a(bc)D", 3, 2, None, None),
            ("a(bc)D", 3, 2, Some(1), Some("a(bDc)")),
            ("a(bc)D", 0, 1, Some(1), Some("(abc)D")),
            ("a(bc)D", 1, 1, None, Some("ab(c)D")),
            ("a(bc)D", 0, 4, Some(1), None),
            ("(a)B", 0, 2, Some(0), Some("B(a)")),
            ("(a)(bc)D", 0, 2, Some(0), None),
            ("A(b)", 1, 0, None, Some("bA")),
            ("A[b]", 0, 2, Some(1), Some("(bA)")),
            ("Ab", 2, 0, None, None),
            ("Ab", 0, 3, None, None),
        ] {
            let mut t = tabs(before);
            let group = into.map(|index| group(&t, index));
            let place = Place { before: to, group };
            let moved = t.move_tab(index, place);
            let context = format!("{before}, {index} to {to}");
            assert_eq!(moved, after.is_some(), "{context}");
            assert_eq!(text(&t), after.unwrap_or(before), "{context}");
        }
    }

    #[test]
    fn tabs_make_join_and_leave_groups() {
        let mut t = tabs("abCd");
        let id = t.new_group(1).unwrap();
        assert!(t.join(3, id));
        assert_eq!(text(&t), "a(bd)C");
        assert!(t.join(0, id));
        assert_eq!(text(&t), "(bda)C");
        assert!(t.leave(0));
        assert_eq!(text(&t), "(da)bC");
        t.new_group(0);
        assert_eq!(text(&t), "(a)(d)bC");
        assert!(!t.leave(2), "it is in none");
        assert!(t.ungroup(id));
        assert_eq!(text(&t), "a(d)bC");
        assert_eq!(t.new_group(4), None);
    }

    #[test]
    fn new_groups_take_a_color_that_no_other_has() {
        let mut t = tabs("Abc");
        for index in 0..3 {
            t.new_group(index);
        }
        let colors: Vec<_> = t.groups().iter().map(|group| group.look.color).collect();
        assert_eq!(colors, [Color::Blue, Color::Red, Color::Yellow]);
    }

    #[test]
    fn a_group_moves_whole_and_not_into_another() {
        let mut t = tabs("a(bc)D(ef)");
        let id = group(&t, 1);
        assert!(t.move_group(id, 0));
        assert_eq!(text(&t), "(bc)aD(ef)");
        assert!(!t.move_group(id, 5));
        assert!(t.move_group(id, 6));
        assert_eq!(text(&t), "aD(ef)(bc)");
        assert!(t.move_group(id, 5), "already there");
        assert!(!t.move_group(id, 7));
    }

    #[test]
    fn collapsing_shows_another_tab_or_does_nothing() {
        for (before, index, after) in [
            ("a(Bc)d", 1, Some("a[bc]D")),
            ("a(B)[c]", 1, Some("A[b][c]")),
            ("A(b)", 1, Some("A[b]")),
            ("A[b]", 1, Some("A(b)")),
            ("(Ab)[c]", 0, None),
        ] {
            let mut t = tabs(before);
            assert_eq!(t.toggle(group(&t, index)), after.is_some(), "{before}");
            assert_eq!(text(&t), after.unwrap_or(before));
        }
    }

    #[test]
    fn no_order_of_changes_breaks_what_the_list_promises() {
        let mut seed = 7_u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        let mut t = Tabs::new(0);
        let mut there = vec![0];
        for step in 1..50_000 {
            let index = random(t.len() + 1);
            let any = random(t.len() + 1);
            let id = GroupId(random(t.made as usize + 1) as u32);
            let id = t.group_of(any).unwrap_or(id);
            match random(12) {
                0 | 1 if t.len() < 12 => {
                    t.open(step, [Front, Behind, Last][random(3)]);
                    there.push(step);
                }
                2 => {
                    if let Some(Closed::Page(page)) = t.close(index) {
                        there.retain(|other| *other != page);
                    }
                }
                3 => drop(t.new_group(index)),
                4 => drop(t.join(index, id)),
                5 => drop(t.leave(index)),
                6 => drop(t.toggle(id)),
                7 => drop(t.move_group(id, any)),
                8 => drop(t.ungroup(id)),
                9 => drop(t.select(index)),
                10 => t.select_next(),
                _ => {
                    let group = (random(2) == 0).then_some(id);
                    t.move_tab(index, Place { before: any, group });
                }
            }
            let mut pages: Vec<_> = t.pages().copied().collect();
            pages.sort();
            assert_eq!(pages, there, "no tab is lost");
            assert!(t.active_index() < t.len());
            for Group { id, look } in t.groups() {
                let range = t.range(*id).expect("every group has a tab");
                let count = (0..t.len()).filter(|i| t.group_of(*i) == Some(*id)).count();
                assert_eq!(range.len(), count, "a group is in one place");
                assert!(!look.collapsed || !range.contains(&t.active_index()));
            }
            for index in 0..t.len() {
                assert!(t.group_of(index).is_none_or(|id| t.group(id).is_some()));
            }
        }
    }
}
