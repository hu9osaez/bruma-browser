//! The reading mode: the article of a page in a view of its own, over the page.
//!
//! The page stays as it was, out of the window, where WebKit stops it like any tab behind. Its article goes through
//! `article.rs` to a view where scripts are off, that only loads images, and that never goes anywhere: what a person
//! presses there opens in the page, and that ends the mode.

pub mod panel;

use std::cell::Cell;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSBeep, NSEventModifierFlags, NSMenu};
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::article::{Article, Change, Style, time_script};
use bruma_core::tabs::Placement;

use crate::browser::{Browser, IS_ASLEEP};
use crate::page::sleep::{plays_sound, world};
use crate::page::tab::{Page, State, Tab};
use crate::page::view;

const PROBE: &str = concat!("Boolean(", include_str!("article_probe.js"), ")");
/// How long a page is in front before it is looked at, in seconds.
const DELAY: f64 = 0.5;
/// In UTF-16 units. `reader.js` takes fewer letters than this, and some of them are longer in JSON.
const LONGEST_ANSWER: usize = 40_000_000;
const EXTRACTOR: &str = concat!(
    include_str!("../../../../vendor/readability/Readability.js"),
    "\nconst article = ",
    include_str!("article_probe.js"),
    ";\n",
    include_str!("reader.js")
);

/// Whether a document has an article.
#[derive(Clone, Default)]
pub struct Probe {
    /// The address and the title that it had when it was looked at. Some sites change the article without another load.
    seen: Option<(Retained<NSURL>, Retained<NSString>)>,
    found: bool,
    /// It will be looked at in a moment.
    waits: bool,
}

pub struct Ivars {
    browser: Retained<Browser>,
    page: Page,
    url: Retained<NSURL>,
    view: Page,
    has_loaded: Cell<bool>,
    minutes: usize,
}

impl Drop for Ivars {
    fn drop(&mut self) {
        self.view.removeFromSuperview();
        rest(&self.page, false);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Reader` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Reader;

    unsafe impl NSObjectProtocol for Reader {}

    unsafe impl WKNavigationDelegate for Reader {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(&self, _view: &WKWebView, action: &WKNavigationAction, decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            decide.call((self.policy(action),));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn link_became_download(&self, _view: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            self.ivars().browser.person_downloads(&self.ivars().page, download);
        }

        /// The article cannot be painted any more, but its page is still there.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, _view: &WKWebView) {
            self.ivars().browser.leave_reader(&self.ivars().page);
        }
    }

    unsafe impl WKUIDelegate for Reader {
        /// "Open Link in New Window" of the menu of a page.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_page(&self, _view: &WKWebView, _configuration: &WKWebViewConfiguration, action: &WKNavigationAction, _features: &WKWindowFeatures) -> Option<Page> {
            if let Some(url) = unsafe { action.request() }.URL().filter(|url| is_web(url)) {
                let browser = &self.ivars().browser;
                let privacy = browser.privacy_of(&self.ivars().page);
                let request = NSURLRequest::requestWithURL(&url);
                browser.load_in_new_page(&request, Placement::Front, privacy);
                browser.sync();
            }
            None
        }
    }

    impl Reader {
        /// The same as in the pages.
        #[unsafe(method(_webView:getContextMenuFromProposedMenu:forElement:userInfo:completionHandler:))]
        fn page_menu(&self, _view: &WKWebView, menu: &NSMenu, _element: &AnyObject, _info: Option<&AnyObject>, done: &DynBlock<dyn Fn(*mut NSMenu)>) {
            self.ivars().browser.show_page_menu(menu, done);
        }

        /// The same as in the pages.
        #[unsafe(method(_webView:contextMenuDidCreateDownload:))]
        fn menu_downloads(&self, _view: &WKWebView, download: &WKDownload) {
            self.ivars().browser.person_downloads(&self.ivars().page, download);
        }

        /// The same as in the pages.
        #[unsafe(method(_webView:mouseDidMoveOverElement:withFlags:userInfo:))]
        fn pointer_over(&self, view: &WKWebView, element: &AnyObject, _keys: NSEventModifierFlags, _info: Option<&AnyObject>) {
            self.ivars().browser.pointer_moved(view, element);
        }
    }
);

impl Reader {
    fn new(
        browser: &Browser,
        page: &Page,
        url: Retained<NSURL>,
        article: &Article,
    ) -> Retained<Self> {
        let mtm = browser.mtm();
        let view = new_view(page, mtm);
        browser.treat_as(&view, Some(&url));
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            page: page.clone(),
            url,
            view,
            has_loaded: Cell::default(),
            minutes: article.minutes,
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let iv = this.ivars();
        let html = article.html(&browser.settings().now().reader);
        // With the address of the page its images come from where they already are, and nobody refuses them.
        let request = NSURLRequest::requestWithURL(&iv.url);
        unsafe {
            iv.view
                .setNavigationDelegate(Some(ProtocolObject::from_ref(&*this)));
            iv.view
                .setUIDelegate(Some(ProtocolObject::from_ref(&*this)));
            iv.view
                .loadSimulatedRequest_responseHTMLString(&request, &NSString::from_str(&html));
        }
        this
    }

    pub fn view(&self) -> &Page {
        &self.ivars().view
    }

    /// The first load is the article. The links inside of it stay, and all the others are for the page.
    fn policy(&self, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let iv = self.ivars();
        if !iv.has_loaded.replace(true) {
            return WKNavigationActionPolicy::Allow;
        }
        let request = unsafe { action.request() };
        let Some(url) = request.URL() else {
            return WKNavigationActionPolicy::Cancel;
        };
        if url.fragment().is_some() && without_fragment(&url) == without_fragment(&iv.url) {
            return WKNavigationActionPolicy::Allow;
        }
        let policy = iv.browser.policy(&iv.page, action);
        if policy != WKNavigationActionPolicy::Allow {
            return policy;
        }
        // It waits for the answer to WebKit, because the end of the mode takes this view away.
        let (browser, page) = (iv.browser.clone(), iv.page.clone());
        let follow = RcBlock::new(move || browser.load_in(&page, &request));
        // SAFETY: the block runs in this thread, once.
        unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&follow) };
        WKNavigationActionPolicy::Cancel
    }

    fn restyle(&self, style: &Style) {
        self.run(&style.script());
    }

    fn run(&self, code: &str) {
        let code = NSString::from_str(code);
        unsafe {
            self.view()
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &code,
                    None,
                    &world(self.mtm()),
                    None,
                );
        }
    }
}

impl Browser {
    fn reader(&self, page: &WKWebView) -> Option<Retained<Reader>> {
        self.awake(page, |awake| awake.reader.clone()).flatten()
    }

    /// The articles that are open say how long they are in the language of now.
    pub fn say_reading_times(&self) {
        for reader in self
            .tabs()
            .0
            .iter()
            .filter_map(|tab| self.reader(tab.page()?))
        {
            reader.run(&time_script(reader.ivars().minutes));
        }
    }

    pub fn is_reading(&self) -> bool {
        self.front().reader().is_some()
    }

    /// Whether the page in front has something to read.
    pub fn has_article(&self) -> bool {
        let front = self.front();
        front.as_awake().is_some_and(|awake| awake.probe.found)
    }

    /// What the window shows of `page`: its article, or itself.
    pub fn view_of(&self, page: &Page) -> Page {
        let reader = self.reader(page);
        reader.map_or_else(|| page.clone(), |reader| reader.view().clone())
    }

    fn can_read(&self, page: &WKWebView) -> bool {
        self.url_of(page).is_some_and(|url| is_web(&url))
    }

    pub fn toggle_reader(&self) -> Result<(), &'static str> {
        let page = self.front_page().ok_or(IS_ASLEEP)?;
        if self.leave_reader(&page) {
            return Ok(());
        }
        let url = self.url_of(&page).filter(|url| is_web(url));
        let url = url.ok_or("no page to read")?;
        let (this, from) = (self.retain(), page.clone());
        let done = RcBlock::new(move |answer: *mut AnyObject, _error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            let answer =
                unsafe { answer.as_ref() }.and_then(|answer| answer.downcast_ref::<NSString>());
            let answer = answer.filter(|json| json.length() <= LONGEST_ANSWER);
            let article = answer.and_then(|json| Article::read(&json.to_string()));
            // The person may have gone somewhere else, or asked twice.
            let is_here = this.is_front_page(&from) && this.url_of(&from).as_ref() == Some(&url);
            match article {
                Some(article) if is_here && !this.is_reading() => {
                    let reader = Reader::new(&this, &from, url.clone(), &article);
                    // What somebody listens to goes on, as in any tab behind.
                    if !plays_sound(&from) {
                        rest(&from, true);
                    }
                    this.awake(&from, |awake| awake.reader = Some(reader));
                    this.sync();
                }
                None if is_here => NSBeep(),
                _ => (),
            }
        });
        unsafe {
            page.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(EXTRACTOR),
                None,
                None,
                &world(self.mtm()),
                Some(&done),
            );
        }
        Ok(())
    }

    /// Gives back the page. Returns false when nobody was reading it.
    pub fn leave_reader(&self, page: &WKWebView) -> bool {
        // It goes away after the borrow, because its view leaves the window with it.
        let reader = self.awake(page, |awake| awake.reader.take()).flatten();
        if reader.is_none() {
            return false;
        }
        // It died behind the article.
        if self.awake(page, |awake| awake.document.is_none()) == Some(true) {
            unsafe { page.reload() };
        }
        drop(reader);
        self.sync();
        true
    }

    /// A page can go somewhere else without a load.
    pub fn follow_article(&self, page: &Page) {
        let Some(url) = self.url_of(page) else {
            return;
        };
        if unsafe { page.isLoading() } {
            return;
        }
        match self.reader(page) {
            Some(reader) if reader.ivars().url != url => drop(self.leave_reader(page)),
            Some(_) => (),
            None => self.look_for_article(page, url),
        }
    }

    /// Not at once: WebKit keeps the memory of a page that leaves the window while a script starts in it, 17 MB in some.
    fn look_for_article(&self, page: &Page, url: Retained<NSURL>) {
        let seen = Some((url, unsafe { page.title() }.unwrap_or_default()));
        let starts = self.awake(page, |awake| {
            let starts = awake.document.is_some() && !awake.probe.waits && awake.probe.seen != seen;
            awake.probe.waits |= starts;
            starts
        });
        if starts != Some(true) {
            return;
        }
        let (this, page) = (self.retain(), page.clone());
        let look = RcBlock::new(move |_| {
            this.awake(&page, |awake| awake.probe.waits = false);
            let url = this.url_of(&page).filter(|_| unsafe { !page.isLoading() });
            // A person who comes back to it makes it wait again.
            if let Some(url) = url.filter(|_| this.is_front_page(&page) && !this.is_reading()) {
                this.ask_for_article(&page, url);
            }
        });
        // SAFETY: the main thread schedules the timer and runs it.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(DELAY, false, &look) };
        timer.setTolerance(DELAY / 5.0);
    }

    /// Only in the page that somebody is looking at, once it has everything.
    fn ask_for_article(&self, page: &Page, url: Retained<NSURL>) {
        let seen = Some((url, unsafe { page.title() }.unwrap_or_default()));
        let is_new = self.awake(page, |awake| {
            let is_new = awake.document.is_some() && awake.probe.seen != seen;
            if is_new {
                awake.probe.seen = seen.clone();
            }
            is_new
        });
        if is_new != Some(true) {
            return;
        }
        if !self.can_read(page) {
            self.awake(page, |awake| awake.probe.found = false);
            return;
        }
        let (this, asked) = (self.retain(), page.clone());
        let done = RcBlock::new(move |answer: *mut AnyObject, _error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            let answer =
                unsafe { answer.as_ref() }.and_then(|answer| answer.downcast_ref::<NSNumber>());
            let found = answer.is_some_and(NSNumber::as_bool);
            let changed = this.awake(&asked, |awake| {
                let is_last = awake.probe.seen == seen;
                is_last && std::mem::replace(&mut awake.probe.found, found) != found
            });
            if changed == Some(true) {
                this.sync();
            }
        });
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(PROBE),
                None,
                &world(self.mtm()),
                Some(&done),
            );
        }
    }

    /// In every article that is open, and for the next ones.
    pub fn change_reader(&self, change: Change) {
        self.settings().change(|now| now.reader.change(change));
        let style = self.settings().now().reader;
        for reader in self.tabs().0.iter().filter_map(Tab::reader) {
            reader.restyle(&style);
        }
    }

    /// Goes one step in the article, where its own links lead. Returns false when there is none.
    pub fn step_in_article(&self, back: bool) -> bool {
        let front = self.front();
        front.reader().is_some_and(|reader| {
            let view = reader.view();
            let navigation = unsafe {
                if back {
                    view.goBack()
                } else {
                    view.goForward()
                }
            };
            navigation.is_some()
        })
    }

    pub fn can_step_in_article(&self, page: &WKWebView, back: bool) -> bool {
        self.reader(page).is_some_and(|reader| unsafe {
            if back {
                reader.view().canGoBack()
            } else {
                reader.view().canGoForward()
            }
        })
    }
}

impl Tab {
    pub fn reader(&self) -> Option<&Retained<Reader>> {
        match &self.state {
            State::Awake(awake) => awake.reader.as_ref(),
            State::Asleep(_) => None,
        }
    }

    /// The page and what is over it.
    pub fn views(&self) -> impl Iterator<Item = &Page> {
        self.page()
            .into_iter()
            .chain(self.reader().map(|reader| reader.view()))
    }
}

/// Stops the videos of a page, which would keep it awake where nobody sees them, or lets them go on.
fn rest(page: &WKWebView, stop: bool) {
    // SAFETY: nothing waits for the end.
    unsafe { page.setAllMediaPlaybackSuspended_completionHandler(stop, None) };
}

fn is_web(url: &NSURL) -> bool {
    let scheme = url.scheme().map(|scheme| scheme.to_string());
    scheme.is_some_and(|scheme| scheme == "https" || scheme == "http")
}

fn without_fragment(url: &NSURL) -> String {
    let text = url.absoluteString().unwrap_or_default().to_string();
    text.split('#').next().unwrap_or_default().into()
}

/// It shares with the page what was downloaded, and nothing else: no script runs there, and neither do the extensions.
fn new_view(page: &Page, mtm: MainThreadMarker) -> Page {
    unsafe {
        let of_page = page.configuration();
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration.setWebsiteDataStore(&of_page.websiteDataStore());
        let preferences = WKWebpagePreferences::new(mtm);
        preferences.setAllowsContentJavaScript(false);
        configuration.setDefaultWebpagePreferences(Some(&preferences));
        let view = view::new(page.frame(), &configuration, mtm);
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view.setAllowsMagnification(true);
        view
    }
}
