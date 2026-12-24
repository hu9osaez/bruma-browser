//! Which tabs have been unused for long enough to give back their memory.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    /// How many of the last used tabs never go to sleep, the one in front included.
    pub awake: usize,
    /// How long any other tab stays awake after its last use.
    pub idle: Duration,
}

impl Policy {
    pub const STANDARD: Self = Self {
        awake: 10,
        idle: Duration::from_secs(5 * 60),
    };
    /// The system runs out of memory. A sign-in pop-up and the page that opened it must both survive.
    pub const PRESSURE: Self = Self {
        awake: 3,
        idle: Duration::ZERO,
    };

    /// Takes the awake tabs behind the one in front with their last use, and returns the ones to put to sleep, least recent first.
    pub fn unused<T>(&self, mut behind: Vec<(T, Instant)>, now: Instant) -> Vec<(T, Instant)> {
        behind.sort_by_key(|(_, used)| *used);
        behind.truncate((behind.len() + 1).saturating_sub(self.awake));
        behind.retain(|(_, used)| now.duration_since(*used) >= self.idle);
        behind
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tabs are named by their letter and were last used that many seconds ago.
    fn unused(policy: Policy, behind: &[(char, u64)]) -> String {
        let start = Instant::now();
        let now = start + Duration::from_secs(10_000);
        let behind = behind
            .iter()
            .map(|(tab, ago)| (*tab, now - Duration::from_secs(*ago)))
            .collect();
        let unused = policy.unused(behind, now);
        unused.into_iter().map(|(tab, _)| tab).collect()
    }

    fn policy(awake: usize, idle: u64) -> Policy {
        Policy {
            awake,
            idle: Duration::from_secs(idle),
        }
    }

    #[test]
    fn the_least_recent_go_first() {
        let behind = [('a', 30), ('b', 50), ('c', 20), ('d', 40)];
        assert_eq!(unused(policy(1, 10), &behind), "bdac");
        assert_eq!(unused(policy(3, 10), &behind), "bd");
    }

    #[test]
    fn the_tab_in_front_takes_one_of_the_places() {
        assert_eq!(unused(policy(2, 0), &[('a', 1), ('b', 2)]), "b");
        assert_eq!(unused(policy(3, 0), &[('a', 1), ('b', 2)]), "");
        assert_eq!(unused(policy(1, 0), &[]), "");
    }

    #[test]
    fn a_tab_waits_its_time() {
        let behind = [('a', 299), ('b', 300), ('c', 301)];
        assert_eq!(unused(policy(1, 300), &behind), "cb");
    }

    #[test]
    fn the_standard_keeps_ten_and_waits_five_minutes() {
        let behind: Vec<_> = ('a'..='l').zip((290..).step_by(1)).collect();
        assert_eq!(unused(Policy::STANDARD, &behind), "lk");
        let behind: Vec<_> = ('a'..='l').zip(280..).collect();
        assert_eq!(unused(Policy::STANDARD, &behind), "");
        assert_eq!(unused(Policy::PRESSURE, &behind), "lkjihgfedc");
    }
}
