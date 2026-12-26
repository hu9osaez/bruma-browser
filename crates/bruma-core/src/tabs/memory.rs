//! Which tabs have been unused for long enough to give back their memory.
//!
//! Time is the only rule. The tab in front never sleeps, and the others do however few they are.

use std::time::{Duration, Instant};

/// How long a tab stays awake after its last use, unless the person says something else.
pub const IDLE: Duration = Duration::from_secs(5 * 60);

/// What a person can choose, in seconds.
pub const CHOICES: [u64; 4] = [60, 5 * 60, 15 * 60, 60 * 60];

/// How many of the pages that somebody left in a tab WebKit keeps whole, each with its process.
const KEPT: u8 = 2;

/// The pages that somebody left in a tab, for as long as WebKit may keep them for the way back.
#[derive(Clone, Copy, Default)]
pub struct Left {
    since: Option<Instant>,
    /// How many more pages have to come before WebKit forgets the last one that was the answer to a form.
    answer: u8,
    unsent_text: u8,
}

impl Left {
    /// Another page came. `can_return` is whether the address of the one before is enough to load it again.
    pub fn leave(&mut self, can_return: bool, now: Instant) {
        self.since = Some(now);
        self.unsent_text = self.unsent_text.saturating_sub(1);
        self.answer = if can_return {
            self.answer.saturating_sub(1)
        } else {
            KEPT
        };
    }

    /// The page that somebody is leaving has text that was not sent. It is known a moment before the other page comes, or after.
    pub fn leave_text(&mut self) {
        self.unsent_text = KEPT + 1;
    }

    pub fn has_text(self) -> bool {
        self.unsent_text > 0
    }

    /// When somebody left the last of them. `None` when there are none, or when one of them has to stay.
    pub fn since(self) -> Option<Instant> {
        self.since
            .filter(|_| self.answer == 0 && self.unsent_text == 0)
    }

    pub fn forget(&mut self) {
        self.since = None;
    }
}

/// The ones over their time and their last use, least recent first. `behind` has what nobody is using: the awake tabs that
/// are not in front, or the pages that somebody left.
pub fn unused<T>(mut behind: Vec<(T, Instant)>, idle: Duration, now: Instant) -> Vec<(T, Instant)> {
    behind.sort_by_key(|(_, used)| *used);
    behind.retain(|(_, used)| now.duration_since(*used) >= idle);
    behind
}

/// How long to wait before looking again, for things with these last uses. Nothing has to run when there are none.
///
/// A tab that could not sleep is over its time, and asking it again at once would not end.
pub fn wait(
    behind: impl Iterator<Item = Instant>,
    idle: Duration,
    now: Instant,
) -> Option<Duration> {
    let first = behind.min()?;
    Some(idle.saturating_sub(now.duration_since(first)).max(idle / 5))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    /// The tabs are named by their letter and were last used that many seconds ago.
    fn asleep(idle: u64, behind: &[(char, u64)]) -> String {
        let now = Instant::now() + seconds(10_000);
        let behind = behind.iter().map(|(tab, ago)| (*tab, now - seconds(*ago)));
        let unused = unused(behind.collect(), seconds(idle), now);
        unused.into_iter().map(|(tab, _)| tab).collect()
    }

    fn next(idle: u64, behind: &[u64]) -> Option<Duration> {
        let now = Instant::now() + seconds(10_000);
        let behind = behind.iter().map(|ago| now - seconds(*ago));
        wait(behind, seconds(idle), now)
    }

    #[test]
    fn the_least_recent_go_first() {
        assert_eq!(asleep(10, &[('a', 30), ('b', 50), ('c', 20)]), "bac");
        assert_eq!(asleep(0, &[]), "");
    }

    #[test]
    fn a_tab_waits_its_time() {
        assert_eq!(asleep(300, &[('a', 299), ('b', 300), ('c', 301)]), "cb");
    }

    #[test]
    fn with_fifteen_tabs_unused_only_the_one_in_front_stays() {
        let behind: Vec<_> = ('a'..='n').zip(300..).collect();
        assert_eq!(asleep(IDLE.as_secs(), &behind).len(), 14);
    }

    #[test]
    fn it_looks_again_when_the_first_one_is_due() {
        assert_eq!(next(300, &[10, 100, 40]), Some(seconds(200)));
        assert_eq!(next(300, &[]), None);
        // One that is late, and one that almost is.
        assert_eq!(next(300, &[4000]), Some(seconds(60)));
        assert_eq!(next(300, &[299]), Some(seconds(60)));
    }
}
