//! What a click or a key of a person lets a page do outside itself. A script can ask for it without end, so each one is
//! good for one thing.

use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    /// When somebody pressed something in the page, until the page spends it.
    pressed: Option<Instant>,
    /// Whether the page may ask to open another app. It has no time: a page made for that asks once it has loaded.
    can_leave: bool,
    /// How many more places the page can go to as if the person went there.
    places: u8,
}

/// Enough for a login that goes through some pages, and too few to look like a page that somebody uses.
const PLACES: u8 = 5;

impl Default for Gesture {
    fn default() -> Self {
        Self {
            pressed: None,
            // Somebody opened the page.
            can_leave: true,
            places: PLACES,
        }
    }
}

impl Gesture {
    /// Somebody did something with the page, inside it or not.
    pub fn act(&mut self) {
        self.can_leave = true;
        self.places = PLACES;
    }

    /// Whether the person has something to do with the next place of the page.
    pub fn take_place(&mut self) -> bool {
        let can = self.places > 0;
        self.places = self.places.saturating_sub(1);
        can
    }

    pub fn press(&mut self, now: Instant) {
        self.pressed = Some(now);
    }

    /// A long click only counts when it ends.
    pub fn release(&mut self, now: Instant) {
        if self.pressed.is_some() {
            self.pressed = Some(now);
        }
    }

    /// Another document is in the page, and nobody pressed anything there.
    pub fn leave(&mut self) {
        self.pressed = None;
    }

    /// Whether somebody pressed something in the last `within`. It is spent after this.
    pub fn take(&mut self, now: Instant, within: Duration) -> bool {
        let pressed = self.pressed.take();
        pressed.is_some_and(|at| now.duration_since(at) <= within)
    }

    pub fn take_leaving(&mut self) -> bool {
        std::mem::take(&mut self.can_leave)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn each_press_is_good_for_one_thing_and_not_for_long() {
        let (mut gesture, now) = (Gesture::default(), Instant::now());
        assert!(!gesture.take(now, SECOND));
        gesture.press(now);
        assert!(gesture.take(now + SECOND, SECOND));
        assert!(!gesture.take(now + SECOND, SECOND));
        gesture.press(now);
        assert!(!gesture.take(now + 2 * SECOND, SECOND));
        gesture.press(now);
        gesture.leave();
        assert!(!gesture.take(now, SECOND));
    }

    #[test]
    fn the_end_of_a_long_click_counts_unless_it_was_spent() {
        let (mut gesture, now) = (Gesture::default(), Instant::now());
        gesture.press(now);
        gesture.release(now + 5 * SECOND);
        assert!(gesture.take(now + 5 * SECOND, SECOND));
        gesture.release(now + 5 * SECOND);
        assert!(!gesture.take(now + 5 * SECOND, SECOND));
    }

    #[test]
    fn a_page_goes_to_some_places_for_the_person_and_then_alone() {
        let mut gesture = Gesture::default();
        for _ in 0..2 {
            assert!((0..PLACES).all(|_| gesture.take_place()));
            assert!(!gesture.take_place());
            // The next document of the same page does not have more.
            gesture.leave();
            assert!(!gesture.take_place());
            gesture.act();
        }
    }

    #[test]
    fn a_page_asks_for_another_app_once_until_somebody_acts() {
        let mut gesture = Gesture::default();
        assert!(gesture.take_leaving());
        gesture.leave();
        assert!(!gesture.take_leaving());
        gesture.act();
        assert!(gesture.take_leaving());
    }
}
