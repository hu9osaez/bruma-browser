//! Which browser a page believes it is in.
//!
//! What WebKit does with `customUserAgent`, measured on macOS 26.6 with a server that keeps what each request says:
//! - A value set while the policy of a navigation is decided is the one of its request and of the document that arrives.
//!   That covers links, forms, scripts, history that loads again, pages that wake up, new tabs and pop-ups.
//! - A redirect asks for the policy again before its request goes out, but that request keeps the value of the first one.
//!   So `redirect_again` loads it from the start. A form that is sent on, and a redirect of a page that comes back from
//!   the history or loads again, cannot start over: their first request says the old value and the next ones are right.
//! - The value goes to the page that is leaving, not to one that comes back from memory. So `navigation_ended` repeats it
//!   when the page arrives, and also when the page did not leave after all.
//! - Frames say the same as the page that they are in, whatever their own site has.

use objc2::rc::Retained;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::sites::Rule;
use bruma_core::sites::quirks;

use crate::browser::Browser;
use crate::page::tab::{Going, is_written_by_another};
use crate::sites::blocker;

/// The one of Chrome 159, which only says its major version and always the same system. Move it with the stable version:
/// https://versionhistory.googleapis.com/v1/chrome/platforms/mac/channels/stable/versions
const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
const HEADER: &str = "User-Agent";
/// WebKit gives up after 20 redirects, but counts from zero each time that one starts over.
const MAX_RESTARTS: u8 = 20;

impl Browser {
    /// Makes `page` say what it has to while it shows `url`.
    pub fn present(&self, page: &WKWebView, url: Option<&NSURL>) {
        let chrome = self.sees_chrome(page, url);
        if chrome {
            self.awake(page, |awake| awake.was_chrome = true);
        }
        set(page, chrome);
    }

    /// `None` is any of them. The page that is there now, the new one or the one that stayed, may not have the last value.
    pub fn navigation_ended(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
        let was_going = self.awake(page, |awake| {
            awake.started = false;
            let is_own = |going: &mut Going| navigation.is_none() || going.is(navigation);
            awake.going.take_if(is_own).is_some()
        });
        if was_going == Some(true) {
            self.sync();
        }
        let url = unsafe { page.URL() };
        // A pop-up that its opener fills in keeps what it got from it.
        if self.awake(page, |awake| awake.was_chrome) == Some(true)
            && !is_written_by_another(url.as_deref())
        {
            let chrome = self.sees_chrome(page, url.as_deref());
            // WebKit does nothing with the value that it already has.
            set(page, !chrome);
            set(page, chrome);
        }
    }

    /// Starts over a redirect to a site that has to see another browser. Returns false when there is no need, or no way.
    pub fn redirect_again(&self, page: &WKWebView, action: &WKNavigationAction) -> bool {
        let (request, kind) = unsafe { (action.request(), action.navigationType()) };
        let header = NSString::from_str(HEADER);
        let says = request.valueForHTTPHeaderField(&header);
        let is_right = says.is_none_or(|says| {
            (says.to_string() == CHROME) == self.sees_chrome(page, request.URL().as_deref())
        });
        let is_get = request.HTTPMethod().is_none_or(|m| m.to_string() == "GET");
        // From the history it would become a new entry.
        let is_new = kind != WKNavigationType::BackForward && kind != WKNavigationType::Reload;
        let can_restart = self.awake(page, |awake| awake.started && awake.restarts < MAX_RESTARTS);
        if is_right || !is_get || !is_new || can_restart != Some(true) {
            return false;
        }
        // The rest of the request stays, with who asked for it, and WebKit fills in the header.
        let again = request.mutableCopy();
        again.setValue_forHTTPHeaderField(None, &header);
        // The same as for any redirect of a form.
        self.awake(page, |awake| {
            awake.form_on_its_way = false;
            awake.restarts += 1;
        });
        let navigation = unsafe { page.loadRequest(&again) };
        // It still goes where the person said.
        let going = self.awake(page, |awake| awake.going.take()).flatten();
        if let Some(going) = going {
            self.go(page, navigation, going.request);
        }
        true
    }

    /// For what `page` asks for without going there.
    pub fn with_agent(&self, page: &WKWebView, request: &NSURLRequest) -> Retained<NSURLRequest> {
        let request = request.mutableCopy();
        if self.sees_chrome(page, request.URL().as_deref()) {
            let agent = NSString::from_str(CHROME);
            request.setValue_forHTTPHeaderField(Some(&agent), &NSString::from_str(HEADER));
        }
        Retained::into_super(request)
    }

    fn sees_chrome(&self, page: &WKWebView, url: Option<&NSURL>) -> bool {
        let applies = |site: String| {
            let privacy = self.privacy_of(page);
            self.with_sites(privacy, |sites| {
                quirks::applies(sites, &site, Rule::SeesChrome)
            })
        };
        blocker::site(url).is_some_and(applies)
    }
}

fn set(page: &WKWebView, chrome: bool) {
    let agent = chrome.then(|| NSString::from_str(CHROME));
    unsafe { page.setCustomUserAgent(agent.as_deref()) };
}
