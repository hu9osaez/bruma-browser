//! The questions of pages that nobody can see: they wait until the person goes to their tab. Without this the page would
//! get a no that nobody gave.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::Message;
use objc2_app_kit::NSAlert;
use objc2_foundation::NSTimer;
use objc2_web_kit::WKWebView;

use crate::browser::Browser;
use crate::page::tab::Page;

/// How many wait in a tab. The next ones get a no.
const MOST: usize = 5;
/// Seconds that the buttons of a question wait: a click or a key that was for the page would answer it.
const UNSEEN: f64 = 0.5;

/// Learns whether it can ask. When it cannot, the page has to get a no.
type Ask = Box<dyn FnOnce(&Browser, bool)>;

#[derive(Default)]
pub struct Held(RefCell<Vec<(Page, Ask)>>);

/// The dialogs of a page since somebody did something with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    shown: usize,
    is_stopped: bool,
}

impl Row {
    /// Somebody did something, so the next one may be the answer to that.
    pub fn end(&mut self) {
        *self = Self::default();
    }

    pub fn stop(&mut self) {
        self.is_stopped = true;
    }

    pub fn is_stopped(&self) -> bool {
        self.is_stopped
    }

    /// Whether the one that is about to be shown can stop the ones after it.
    pub fn next(&mut self) -> bool {
        self.shown = self.shown.saturating_add(1);
        self.shown > 1
    }
}

impl Browser {
    /// Runs `ask` when `page` is in front and nothing covers it, which can be now.
    pub fn when_in_front(&self, page: &WKWebView, ask: impl FnOnce(&Browser, bool) + 'static) {
        if self.can_ask(page) {
            return ask(self, true);
        }
        let own = self.awake(page, |awake| awake.page.clone());
        let waiting = self.held().0.borrow();
        let count = waiting.iter().filter(|(own, _)| **own == *page).count();
        drop(waiting);
        match own {
            Some(own) if count < MOST => {
                self.held().0.borrow_mut().push((own, Box::new(ask)));
                self.sync();
            }
            _ => ask(self, false),
        }
    }

    /// Whether `page` waits for the person.
    pub fn is_asking(&self, page: &WKWebView) -> bool {
        let held = self.held().0.borrow();
        held.iter().any(|(own, _)| **own == *page)
    }

    /// Makes the next question of the page in front.
    pub fn ask_held(&self) {
        if self.held().0.borrow().is_empty() {
            return;
        }
        let page = self.page();
        if !self.can_ask(&page) {
            return;
        }
        let next = {
            let mut held = self.held().0.borrow_mut();
            let index = held.iter().position(|(own, _)| *own == page);
            index.map(|index| held.remove(index))
        };
        if let Some((_, ask)) = next {
            ask(self, true);
        }
    }

    /// After a sheet, and not in the middle of what took it away.
    pub fn ask_held_soon(&self) {
        if self.held().0.borrow().is_empty() {
            return;
        }
        let this = self.retain();
        let ask = RcBlock::new(move |_| this.ask_held());
        // SAFETY: the main thread schedules the timer and runs it.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &ask) };
    }

    /// For a page that goes away, or that shows something else.
    pub fn refuse_held(&self, page: &WKWebView) {
        let gone: Vec<_> = {
            let mut held = self.held().0.borrow_mut();
            held.extract_if(.., |(own, _)| **own == *page).collect()
        };
        for (_, ask) in gone {
            ask(self, false);
        }
    }
}

/// The buttons of `alert` do nothing until somebody can have seen it.
pub fn wait_until_seen(alert: &NSAlert) {
    let buttons = alert.buttons();
    let enable = move |on| buttons.iter().for_each(|button| button.setEnabled(on));
    enable(false);
    let seen = RcBlock::new(move |_| enable(true));
    // SAFETY: the main thread schedules the timer and runs it.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(UNSEEN, false, &seen) };
}

#[cfg(test)]
mod tests {
    use super::Row;

    #[test]
    fn the_second_dialog_in_a_row_can_stop_the_rest() {
        let mut row = Row::default();
        assert!(!row.next());
        assert!(row.next());
        assert!(!row.is_stopped());
        row.stop();
        assert!(row.is_stopped());
        row.end();
        assert!(!row.is_stopped());
        assert!(!row.next());
    }
}
