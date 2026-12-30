//! Where everything in the strip of tabs goes, and where what a person drags would land.
//!
//! It only knows one direction, so that a row and a column follow the same rules: a start and a length in points.

use crate::tabs::{GroupId, Place};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// The name of a group, before its tabs.
    Chip(GroupId),
    Tab(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    /// Before the first item.
    pub margin: f64,
    /// Before all the others.
    pub gap: f64,
    /// The least and the most that a regular tab measures.
    pub tab: (f64, f64),
    pub pinned: f64,
    pub plus: f64,
    /// What stays free after that button when the tabs fill the strip.
    pub free: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    pub id: GroupId,
    pub len: f64,
    pub collapsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub item: Item,
    pub start: f64,
    pub len: f64,
    pub group: Option<GroupId>,
}

/// What is in sight is `scroll..scroll + seen` of the items. The button is out of that part, so it never scrolls.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub placed: Vec<Placed>,
    pub end: f64,
    pub seen: f64,
    pub plus: f64,
    gap: f64,
    margin: f64,
    tabs: usize,
    pinned: usize,
    /// The groups whose tabs are hidden, and the first tab of each group.
    collapsed: Vec<GroupId>,
    first: Vec<(GroupId, usize)>,
    /// The tabs that no group takes.
    pub loners: Vec<usize>,
}

/// What a drag would do if it ended now.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub place: Place,
    /// All the items, with room for the ones that move.
    pub placed: Vec<Placed>,
    pub start: f64,
}

impl Placed {
    pub fn end(&self) -> f64 {
        self.start + self.len
    }
}

impl Layout {
    /// `own` has the group of each tab, `pinned` counts the leading tabs, and `room` is the length of the strip.
    pub fn new(
        own: &[Option<GroupId>],
        chips: &[Chip],
        pinned: usize,
        room: f64,
        measures: Measures,
    ) -> Self {
        let Measures {
            margin,
            gap,
            tab,
            pinned: compact,
            plus,
            free,
        } = measures;
        let mut placed = Vec::new();
        let mut first = Vec::new();
        for (index, group) in own.iter().enumerate() {
            let chip = group.and_then(|id| chips.iter().find(|chip| chip.id == id));
            let mut add = |item, len| {
                placed.push(Placed {
                    item,
                    start: 0.0,
                    len,
                    group: *group,
                });
            };
            if let Some(chip) = chip
                && (index == 0 || own[index - 1] != *group)
            {
                first.push((chip.id, index));
                add(Item::Chip(chip.id), chip.len);
            }
            if chip.is_none_or(|chip| !chip.collapsed) {
                add(Item::Tab(index), if index < pinned { compact } else { 0.0 });
            }
        }
        let is_regular = |one: &Placed| matches!(one.item, Item::Tab(index) if index >= pinned);
        let seen = (room - gap - plus - free).max(0.0);
        let count = placed.iter().filter(|one| is_regular(one)).count();
        let taken: f64 = placed.iter().map(|one| one.len + gap).sum();
        let len = (seen - margin + gap - taken) / count.max(1) as f64;
        let len = len.clamp(tab.0, tab.1);
        for one in placed.iter_mut().filter(|one| is_regular(one)) {
            one.len = len;
        }
        let end = line_up(&mut placed, margin, gap);
        Self {
            placed,
            end,
            seen,
            plus: end.min(seen) + gap,
            gap,
            margin,
            tabs: own.len(),
            pinned,
            collapsed: chips.iter().filter(|c| c.collapsed).map(|c| c.id).collect(),
            first,
            loners: Vec::new(),
        }
    }

    pub fn find(&self, item: Item) -> Option<&Placed> {
        self.placed.iter().find(|one| one.item == item)
    }

    /// The item at a point of the strip. The gap before an item is part of it.
    pub fn at(&self, point: f64, scroll: f64) -> Option<&Placed> {
        let here = point + scroll;
        let mut placed = self.placed.iter();
        let found = placed.find(|one| (one.start - self.gap..one.end()).contains(&here));
        found.filter(|_| (0.0..self.seen).contains(&point))
    }

    pub fn furthest_scroll(&self) -> f64 {
        (self.end - self.seen).max(0.0)
    }

    /// The nearest scroll that shows an item whole, with some of its neighbour so that a person sees that there are more.
    pub fn scroll_to(&self, item: Item, scroll: f64) -> f64 {
        let Some(one) = self.find(item) else {
            return scroll.clamp(0.0, self.furthest_scroll());
        };
        let more = (self.seen - one.len).max(0.0).min(self.margin * 3.0) / 2.0;
        let least = one.end() + more - self.seen;
        let most = (one.start - more).max(least);
        scroll.clamp(least, most).clamp(0.0, self.furthest_scroll())
    }

    pub fn is_in_sight(&self, item: Item, scroll: f64) -> bool {
        self.find(item)
            .is_some_and(|one| one.start >= scroll && one.end() <= scroll + self.seen)
    }

    /// `at` is where the first of the items that move would start, were it exactly under the pointer.
    ///
    /// They land in the place nearest to that point, so a neighbour makes room when half of the way over it is done.
    /// A group only lands where it does not break another. A tab between the chip of an open group and its last tab
    /// lands in that group, and one next to a collapsed group never does.
    ///
    /// The end of a group is one place with two meanings, and there the rule is like the one of Chrome: a tab is in
    /// the group while it still covers the last of its tabs. It has to do so by a quarter of its length to come in, and
    /// to be away by a quarter to leave, or the least movement would change its group.
    ///
    /// A tab that no group takes lands like a group.
    ///
    /// `None` for an item that is not here.
    pub fn drag(&self, item: Item, at: f64) -> Option<Drag> {
        let own = self.find(item)?.group;
        let is_moved = |one: &Placed| match item {
            Item::Chip(id) => one.group == Some(id),
            Item::Tab(_) => one.item == item,
        };
        let (mut moved, mut rest): (Vec<Placed>, Vec<Placed>) =
            self.placed.iter().partition(|one| is_moved(one));
        let is_pinned = matches!(item, Item::Tab(index) if index < self.pinned);
        let is_tab =
            matches!(item, Item::Tab(index) if !is_pinned && !self.loners.contains(&index));
        let len = moved.last()?.end() - moved[0].start;
        let end = line_up(&mut rest, self.margin, self.gap);

        let start_of = |slot: usize| match rest.get(slot) {
            Some(next) => next.start,
            None if rest.is_empty() => self.margin,
            None => end + self.gap,
        };
        // The open group that a tab would be in at the end of, or inside.
        let left_of = |slot: usize| {
            let group = rest[..slot].last()?.group?;
            (!self.collapsed.contains(&group)).then_some(group)
        };
        let is_inside = |slot: usize| {
            let (left, next) = (left_of(slot), rest.get(slot));
            left.is_some()
                && next.is_some_and(|next| matches!(next.item, Item::Tab(_)) && next.group == left)
        };
        let boundary = self.pinned - usize::from(is_pinned);
        let (first, last) = if is_pinned {
            (0, boundary)
        } else {
            (boundary, rest.len())
        };
        let slots = (first..=last).filter(|slot| is_tab || !is_inside(*slot));
        let far = |slot: &usize| (start_of(*slot) - at).abs();
        let slot = slots.min_by(|a, b| far(a).total_cmp(&far(b)))?;

        let away = at - start_of(slot);
        let group = left_of(slot).filter(|group| {
            let stays = if own == Some(*group) { 0.25 } else { -0.25 };
            is_tab && (is_inside(slot) || away <= stays * len)
        });
        let before = match rest.get(slot).map(|next| next.item) {
            Some(Item::Tab(index)) => index,
            Some(Item::Chip(id)) => self.first.iter().find(|(own, _)| *own == id)?.1,
            None => self.tabs,
        };

        let can_leave = is_tab && left_of(rest.len()).is_some();
        let most = start_of(last) + if can_leave { len / 2.0 } else { 0.0 };
        let start = at.clamp(start_of(first), most);
        if is_tab {
            moved[0].group = group;
        }
        rest.splice(slot..slot, moved);
        line_up(&mut rest, self.margin, self.gap);
        Some(Drag {
            place: Place { before, group },
            placed: rest,
            start,
        })
    }
}

fn line_up(placed: &mut [Placed], margin: f64, gap: f64) -> f64 {
    let mut start = margin;
    for one in placed.iter_mut() {
        one.start = start;
        start = one.end() + gap;
    }
    placed.last().map_or(margin, Placed::end)
}

/// The groups with tabs in sight, from the start of the chip or of the first tab to the end of the last tab.
pub fn lines(placed: &[Placed], with_chip: bool) -> Vec<(GroupId, f64, f64)> {
    let mut lines: Vec<(GroupId, f64, f64)> = Vec::new();
    for one in placed {
        let (Item::Tab(_), Some(id)) = (one.item, one.group) else {
            continue;
        };
        match lines.last_mut().filter(|(last, ..)| *last == id) {
            Some((.., end)) => *end = one.end(),
            None => {
                let chip = placed.iter().find(|p| p.item == Item::Chip(id));
                let first = chip.filter(|_| with_chip).unwrap_or(one);
                lines.push((id, first.start, one.end()));
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::{Placement, Tabs};

    const ROW: Measures = Measures {
        margin: 8.0,
        gap: 4.0,
        tab: (76.0, 220.0),
        pinned: 36.0,
        plus: 28.0,
        free: 40.0,
    };
    const CHIP: f64 = 50.0;

    /// Tabs called 0, 1, 2… `groups` has the first and the last of each group, and whether it is collapsed.
    fn some(count: usize, groups: &[(usize, usize, bool)]) -> Tabs<usize> {
        let mut tabs = Tabs::new(0);
        for page in 1..count {
            tabs.open(page, Placement::Last);
        }
        for (first, last, collapsed) in groups {
            let id = tabs.new_group(*first).unwrap();
            for index in first + 1..=*last {
                assert!(tabs.join(index, id));
            }
            if *collapsed {
                assert!(tabs.toggle(id));
            }
        }
        tabs
    }

    fn lay(tabs: &Tabs<usize>, room: f64) -> Layout {
        let own: Vec<_> = (0..tabs.len()).map(|index| tabs.group_of(index)).collect();
        let chips = tabs.groups().iter().map(|group| Chip {
            id: group.id,
            len: CHIP,
            collapsed: group.look.collapsed,
        });
        Layout::new(
            &own,
            &chips.collect::<Vec<_>>(),
            tabs.pinned_count(),
            room,
            ROW,
        )
    }

    #[test]
    fn pinned_tabs_are_compact_and_drag_stays_in_the_same_section() {
        let mut tabs = some(4, &[(2, 3, false)]);
        assert!(tabs.set_pinned(0, true));
        assert!(tabs.set_pinned(1, true));
        let layout = lay(&tabs, 800.0);
        let pinned = Item::Tab(0);
        let group = Item::Chip(tabs.group_of(2).unwrap());
        assert!(layout.find(pinned).unwrap().len < layout.find(Item::Tab(2)).unwrap().len);
        let dragged = layout.drag(pinned, 600.0).unwrap();
        assert_eq!(
            dragged.place,
            Place {
                before: 2,
                group: None
            }
        );
        assert_eq!(dragged.placed[1].item, pinned);
        let dragged = layout.drag(group, 0.0).unwrap();
        assert_eq!(
            dragged.place,
            Place {
                before: 4,
                group: None
            }
        );
        assert_eq!(dragged.placed[2].item, group);
    }

    #[test]
    fn tabs_have_a_most_and_shrink_alike() {
        let few = lay(&some(3, &[]), 1200.0);
        assert!(few.placed.iter().all(|one| one.len == 220.0));
        assert_eq!(few.plus, few.end + ROW.gap);

        let more = lay(&some(9, &[(1, 2, false)]), 1200.0);
        let len = more.find(Item::Tab(0)).unwrap().len;
        assert!((76.0..220.0).contains(&len));
        let tabs = more.placed.iter();
        let mut tabs = tabs.filter(|one| matches!(one.item, Item::Tab(_)));
        assert!(tabs.all(|one| one.len == len));
        assert!((more.end - more.seen).abs() < 0.001);
        assert!((more.plus + ROW.plus + ROW.free - 1200.0).abs() < 0.001);
        assert_eq!(more.furthest_scroll(), 0.0);
    }

    #[test]
    fn a_full_strip_scrolls_to_any_tab_and_keeps_the_button() {
        let full = lay(&some(30, &[]), 1000.0);
        assert_eq!(full.placed[0].len, 76.0);
        assert!(full.furthest_scroll() > 0.0);
        assert!(full.plus + ROW.plus + ROW.free <= 1000.0);
        let mut scroll = 0.0;
        for index in [29, 3, 4, 0, 17] {
            scroll = full.scroll_to(Item::Tab(index), scroll);
            assert!(full.is_in_sight(Item::Tab(index), scroll), "{index}");
            assert!((0.0..=full.furthest_scroll()).contains(&scroll));
        }
        let still = full.scroll_to(Item::Tab(17), scroll);
        assert_eq!(still, scroll);
    }

    #[test]
    fn a_tiny_strip_still_has_places() {
        let tiny = lay(&some(3, &[(0, 1, false)]), 10.0);
        assert_eq!(tiny.seen, 0.0);
        assert!(tiny.at(5.0, 0.0).is_none());
        let scroll = tiny.scroll_to(Item::Tab(2), 0.0);
        assert!((0.0..=tiny.furthest_scroll()).contains(&scroll));
    }

    #[test]
    fn the_tabs_of_a_collapsed_group_are_not_here() {
        let tabs = some(4, &[(1, 2, true)]);
        let id = tabs.group_of(1).unwrap();
        let items = lay(&tabs, 1200.0).placed.into_iter().map(|one| one.item);
        let wanted = [Item::Tab(0), Item::Chip(id), Item::Tab(3)];
        assert_eq!(items.collect::<Vec<_>>(), wanted);
        assert!(lines(&lay(&tabs, 1200.0).placed, true).is_empty());
    }

    #[test]
    fn the_item_under_a_point() {
        let layout = lay(&some(30, &[]), 1000.0);
        assert_eq!(layout.at(9.0, 0.0).unwrap().item, Item::Tab(0));
        assert_eq!(layout.at(9.0, 80.0).unwrap().item, Item::Tab(1));
        assert!(layout.at(1.0, 0.0).is_none());
        assert!(layout.at(layout.plus, 0.0).is_none());
    }

    #[test]
    fn a_neighbour_makes_room_when_half_of_it_is_covered() {
        let layout = lay(&some(3, &[]), 1200.0);
        let first = layout.placed[0];
        let step = first.len + ROW.gap;
        let before = |moved: f64| {
            let drag = layout.drag(first.item, first.start + moved).unwrap();
            drag.place.before
        };
        // The places before and after itself are the same.
        assert!(before(step * 0.4) <= 1);
        assert_eq!(before(step * 0.6), 2);
        assert_eq!(before(step * 1.6), 3);
        assert_eq!(before(9999.0), 3);
        assert!(before(-9999.0) <= 1);
    }

    #[test]
    fn the_end_of_a_group_holds_its_tabs_and_waits_for_the_others() {
        let tabs = some(4, &[(1, 2, false)]);
        let id = tabs.group_of(1);
        let layout = lay(&tabs, 1200.0);
        let group = |index: usize, moved: f64| {
            let one = layout.find(Item::Tab(index)).unwrap();
            let at = one.start + moved * one.len;
            layout.drag(one.item, at).unwrap().place.group
        };
        assert_eq!(group(2, 0.0), id);
        assert_eq!(group(2, 0.2), id);
        assert_eq!(group(2, 0.3), None);
        assert_eq!(group(3, 0.0), None);
        assert_eq!(group(3, -0.2), None);
        assert_eq!(group(3, -0.3), id);
        // Past its chip.
        assert_eq!(group(0, 0.1), None);
        assert_eq!(group(0, 0.2), id);
        assert_eq!(group(1, -0.2), None);
    }

    #[test]
    fn the_only_tab_of_the_last_group_can_leave() {
        let tabs = some(2, &[(1, 1, false)]);
        let layout = lay(&tabs, 1200.0);
        let one = *layout.find(Item::Tab(1)).unwrap();
        let drag = layout.drag(one.item, one.start + 100.0).unwrap();
        assert_eq!(drag.place.group, None);
        assert_eq!(drag.start, one.start + 100.0);
        assert!(layout.drag(Item::Tab(7), 0.0).is_none());
    }

    #[test]
    fn a_line_goes_from_the_chip_to_the_last_tab() {
        let layout = lay(&some(5, &[(1, 2, false), (3, 3, false)]), 1200.0);
        let [first, second] = lines(&layout.placed, true)[..] else {
            panic!("two groups")
        };
        assert_eq!(first.1, layout.placed[1].start);
        assert_eq!(first.2, layout.find(Item::Tab(2)).unwrap().end());
        assert_eq!(second.2, layout.find(Item::Tab(3)).unwrap().end());
        let alone = lines(&layout.placed, false)[0];
        assert_eq!(alone.1, layout.find(Item::Tab(1)).unwrap().start);
    }

    #[test]
    fn a_tab_that_no_group_takes_lands_around_the_groups() {
        let layout = Layout {
            loners: vec![3],
            ..lay(&some(4, &[(1, 2, false)]), 1200.0)
        };
        for at in (-100..1400).step_by(7) {
            let Place { before, group } = layout.drag(Item::Tab(3), at.into()).unwrap().place;
            assert_eq!((group, before == 2), (None, false), "{at}");
        }
    }

    /// Whatever a person does, the tabs take the place, and it is the one that they saw.
    #[test]
    fn every_landing_is_possible_and_true() {
        let cases: [&[(usize, usize, bool)]; 7] = [
            &[],
            &[(0, 0, false)],
            &[(0, 2, false), (3, 5, false)],
            &[(1, 2, true), (3, 3, false), (5, 6, false)],
            &[(4, 6, true)],
            &[(0, 1, true), (2, 3, true)],
            &[(0, 6, false)],
        ];
        for (case, room) in cases.iter().flat_map(|c| [(c, 1400.0), (c, 400.0)]) {
            let layout = lay(&some(7, case), room);
            for moved in &layout.placed {
                let mut at = -100.0;
                while at < layout.end + 300.0 {
                    let mut tabs = some(7, case);
                    let drag = layout.drag(moved.item, at).unwrap();
                    let done = match moved.item {
                        Item::Tab(index) => tabs.move_tab(index, drag.place),
                        Item::Chip(id) => tabs.move_group(id, drag.place.before),
                    };
                    let what = format!("{case:?} {:?} at {at} to {:?}", moved.item, drag.place);
                    assert!(done, "{what}");
                    let pages: Vec<_> = tabs.pages().copied().collect();
                    // The preview still has the chip of a group that lost its only tab.
                    let is_there = |one: &&Placed| match one.item {
                        Item::Tab(_) => true,
                        Item::Chip(id) => tabs.group(id).is_some(),
                    };
                    let seen = drag.placed.iter().filter(is_there);
                    let seen = seen.map(|one| (one.item, one.group));
                    let after = lay(&tabs, room)
                        .placed
                        .into_iter()
                        .map(|one| match one.item {
                            Item::Tab(index) => (Item::Tab(pages[index]), one.group),
                            chip => (chip, one.group),
                        });
                    assert_eq!(
                        seen.collect::<Vec<_>>(),
                        after.collect::<Vec<_>>(),
                        "{what}"
                    );
                    at += 7.0;
                }
            }
        }
    }
}
