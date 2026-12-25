//! Which of the open tabs somebody looks for, and in what order.

use std::cmp::Reverse;
use std::time::Instant;

use crate::history::{searchable, words};

/// What a person can know a tab by.
pub struct OpenTab {
    pub title: String,
    pub address: String,
    /// When it was last in front, or opened. `None` for one of the last time that nobody has seen yet.
    pub seen: Option<Instant>,
    pub is_front: bool,
}

/// Positions of the tabs with every word of `text`, the last one in use first. The one in front is the last: nobody has to
/// look for it, but it would seem closed if it was not there.
pub fn find(tabs: &[OpenTab], text: &str) -> Vec<usize> {
    let words = words(text);
    let has_all = |tab: &OpenTab| {
        let own = searchable(&tab.address, &tab.title);
        words.iter().all(|word| own.contains(word))
    };
    let mut found: Vec<_> = (0..tabs.len()).filter(|i| has_all(&tabs[*i])).collect();
    found.sort_by_key(|index| (tabs[*index].is_front, Reverse(tabs[*index].seen)));
    found
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// `seen` is in seconds.
    fn tab(title: &str, address: &str, seen: Option<u64>, start: Instant) -> OpenTab {
        OpenTab {
            title: title.into(),
            address: address.into(),
            seen: seen.map(|seconds| start + Duration::from_secs(seconds)),
            is_front: false,
        }
    }

    #[test]
    fn the_last_one_in_use_goes_first_and_the_one_in_front_goes_last() {
        let start = Instant::now();
        let mut tabs = [None, Some(1), Some(9), None, Some(5)].map(|s| tab("", "", s, start));
        assert_eq!(find(&tabs, ""), [2, 4, 1, 0, 3]);
        tabs[2].is_front = true;
        assert_eq!(find(&tabs, " "), [4, 1, 0, 3, 2]);
    }

    #[test]
    fn looks_for_every_word_in_the_title_and_the_address_without_accents_or_case() {
        let start = Instant::now();
        let tabs = [
            tab(
                "Canción de cuna",
                "https://www.musica.test/ni%C3%B1os",
                None,
                start,
            ),
            tab("Correo", "https://mail.test/Bandeja", None, start),
        ];
        for (text, found) in [
            ("CANCION", vec![0]),
            ("cuna musica", vec![0]),
            ("ninos", vec![0]),
            ("bandéja corr", vec![1]),
            (".test", vec![0, 1]),
            ("cuna correo", vec![]),
            // Nobody types it, and every address would have it.
            ("https", vec![]),
        ] {
            assert_eq!(find(&tabs, text), found, "{text}");
        }
    }
}
