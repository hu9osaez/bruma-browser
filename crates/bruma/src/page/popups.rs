//! The windows that pages open. One follows each click or key of a person. The others wait in a notice, unless the person
//! lets the site open them.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSURLRequest;
use objc2_web_kit::{WKNavigationAction, WKWebView};

use bruma_core::sites::Rule;
use bruma_core::tabs::Placement;

use crate::browser::Browser;
use crate::browser::pages::asking;
use crate::downloads::is_web;
use crate::page::tab::{Page, extension_of};
use crate::page::web_tab::WebTab;

/// A sign-in asks its server before it opens a window. WebKit gives this time to some of those requests and none to others.
const WAIT: Duration = Duration::from_secs(10);
/// How many windows without a click of their own can be open at once, for one page and for all of them.
const OF_A_PAGE: usize = 4;
const OF_ALL: usize = 16;
/// How many blocked ones can still open.
const KEPT: usize = 5;
/// A page can write an address of any size, and those wait in memory.
const LONGEST: usize = 8192;

/// The tabs that opened without a click, each after the one that opened it.
#[derive(Default)]
pub struct Popups(RefCell<Vec<(Retained<WebTab>, Retained<WebTab>)>>);

/// The windows that a document could not open.
#[derive(Clone, Default)]
pub struct Blocked {
    count: usize,
    /// The last ones that have an address.
    requests: Vec<(String, Retained<NSURLRequest>)>,
}

impl Blocked {
    fn add(&mut self, request: Option<(String, Retained<NSURLRequest>)>) {
        if let Some((address, _)) = &request
            && self.requests.iter().any(|(own, _)| own == address)
        {
            return;
        }
        self.count = self.count.saturating_add(1);
        self.requests.extend(request);
        if self.requests.len() > KEPT {
            self.requests.remove(0);
        }
    }

    fn take(&mut self, index: usize) -> Option<Retained<NSURLRequest>> {
        (index < self.requests.len()).then(|| {
            self.count -= 1;
            self.requests.remove(index).1
        })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn addresses(&self) -> impl Iterator<Item = &str> {
        self.requests.iter().map(|(address, _)| address.as_str())
    }
}

/// `openers` has the one of each window that is open.
fn has_room<T: PartialEq>(openers: &[T], opener: &T) -> bool {
    let own = openers.iter().filter(|one| *one == opener);
    openers.len() < OF_ALL && own.count() < OF_A_PAGE
}

/// Somebody who does not use a mouse or a keyboard: what they press reaches the page without any event.
pub fn is_assisted() -> bool {
    let workspace = NSWorkspace::sharedWorkspace();
    workspace.isVoiceOverEnabled() || workspace.isSwitchControlEnabled()
}

impl Browser {
    /// Opens the window that `opener` asks for with `open`, or keeps it for the notice.
    pub fn open_window(
        &self,
        opener: &WKWebView,
        action: &WKNavigationAction,
        open: impl FnOnce() -> Page,
    ) -> Option<Page> {
        // An extension can open tabs without asking a page. The sites that its page shows inside cannot.
        let own = self.extension_of_page(opener);
        if own.is_some() && own == extension_of(asking(action).as_deref()) {
            return Some(open());
        }
        // From behind it would cover what the person is looking at.
        let is_front = self.is_front_page(opener);
        let pressed =
            |awake: &mut crate::page::tab::Awake| awake.gesture.take(Instant::now(), WAIT);
        if is_front && self.awake(opener, pressed) == Some(true) {
            return Some(open());
        }
        let is_allowed = self.site_has(opener, Rule::OpensWindows) || is_assisted();
        let own = self.front_tab();
        if is_front && is_allowed && self.has_room_for_window(&own) {
            let page = open();
            let new = self.front_tab();
            self.popups().0.borrow_mut().push((own, new));
            return Some(page);
        }
        self.block_window(opener, unsafe { action.request() });
        None
    }

    fn has_room_for_window(&self, opener: &Retained<WebTab>) -> bool {
        let mut open = self.popups().0.borrow_mut();
        open.retain(|(_, own)| self.index_of(own).is_some());
        let openers: Vec<_> = open.iter().map(|(opener, _)| opener.clone()).collect();
        has_room(&openers, opener)
    }

    fn block_window(&self, opener: &WKWebView, request: Retained<NSURLRequest>) {
        let url = request.URL().filter(|url| is_web(url));
        let address = url.and_then(|url| url.absoluteString());
        let address = address.map(|address| address.to_string());
        let request = address
            .filter(|address| address.len() <= LONGEST)
            .map(|address| (address, request));
        self.awake(opener, |awake| {
            if let Some(document) = &mut awake.document {
                document.blocked.add(request);
            }
        });
        self.show_blocked();
    }

    /// What the page in front could not open.
    pub fn blocked_windows(&self) -> Blocked {
        let blocked = self.front_page().and_then(|page| {
            self.awake(&page, |awake| {
                Some(awake.document.as_ref()?.blocked.clone())
            })
        });
        blocked.flatten().unwrap_or_default()
    }

    fn change_blocked<T>(&self, change: impl FnOnce(&mut Blocked) -> T) -> Option<T> {
        let page = self.front_page()?;
        self.awake(&page, |awake| {
            awake.document.as_mut().map(|d| change(&mut d.blocked))
        })?
    }

    pub fn open_blocked(&self, index: usize) -> Result<(), &'static str> {
        let request = self.change_blocked(|blocked| blocked.take(index)).flatten();
        let request = request.ok_or("no such window")?;
        let privacy = self.front().privacy;
        self.load_in_new_page(&request, Placement::Front, privacy);
        Ok(())
    }

    /// For the site in front from now on, and for the last one that it asked for.
    pub fn allow_windows(&self) -> Result<(), &'static str> {
        let front = self.front();
        let site = front.site()?;
        if !self.rule_at(
            front.address().as_deref(),
            front.privacy,
            Rule::OpensWindows,
        ) {
            self.toggle_rule(front.privacy, &site, Rule::OpensWindows);
        }
        let last = self.change_blocked(|blocked| {
            std::mem::take(blocked)
                .requests
                .pop()
                .map(|(_, request)| request)
        });
        if let Some(request) = last.flatten() {
            self.load_in_new_page(&request, Placement::Front, front.privacy);
        }
        Ok(())
    }

    /// Whether a page may ask to open another app now.
    pub fn may_leave(&self, page: &WKWebView) -> bool {
        let may = self.awake(page, |awake| awake.gesture.take_leaving());
        may != Some(false) || is_assisted()
    }
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSString, NSURL};

    use super::*;

    fn request(address: &str) -> Option<(String, Retained<NSURLRequest>)> {
        let url = NSURL::URLWithString(&NSString::from_str(address)).unwrap();
        Some((address.into(), NSURLRequest::requestWithURL(&url)))
    }

    #[test]
    fn a_page_and_all_of_them_have_a_limit() {
        assert!(has_room(&[1, 1, 1], &1));
        assert!(!has_room(&[1, 1, 1, 1], &1));
        assert!(has_room(&[1, 1, 1, 1], &2));
        let full: Vec<_> = (0..OF_ALL).collect();
        assert!(!has_room(&full, &99));
    }

    #[test]
    fn only_the_last_blocked_ones_wait_and_each_address_once() {
        let mut blocked = Blocked::default();
        for index in 0..KEPT + 2 {
            blocked.add(request(&format!("https://a.test/{index}")));
            blocked.add(request(&format!("https://a.test/{index}")));
        }
        blocked.add(None);
        assert_eq!(blocked.count(), KEPT + 3);
        assert_eq!(blocked.addresses().next(), Some("https://a.test/2"));
        assert_eq!(blocked.addresses().count(), KEPT);
        assert!(blocked.take(KEPT).is_none());
        assert!(blocked.take(0).is_some());
        assert_eq!(blocked.addresses().next(), Some("https://a.test/3"));
        assert_eq!(blocked.count(), KEPT + 2);
    }
}
