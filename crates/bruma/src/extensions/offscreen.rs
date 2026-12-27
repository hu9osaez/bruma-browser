//! Pages of extensions that nobody sees. An extension opens one with `chrome.offscreen` for what its worker cannot do,
//! and Bruma opens one for a moment when it has something to say to an extension that runs.
//!
//! They run in the process of their extension, with its data.

use std::cell::{Cell, OnceCell, RefCell};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{
    NSDictionary, NSError, NSRect, NSString, NSTimer, NSURL, NSURLRequest, ns_string,
};
use objc2_web_kit::*;
use serde_json::{Value, json};

use bruma_extensions::package::Id;

use crate::browser::Browser;
use crate::extensions::bridge::{Answer, Reply};
use crate::page::tab::{EXTENSION_SCHEME, Page};

const ONLY_ONE: &str = "Only a single offscreen document may be created.";
const NONE: &str = "No current offscreen document.";
const NOT_OWN: &str = "The document has to be a page of the extension.";
/// What `offscreen_copy.js` calls to say what a document copied.
pub const COPIED: &str = "copied";
/// Every package has it, and it asks for nothing else.
const EMPTY_PAGE: &str = "manifest.json";
/// Enough for what a page sent to arrive.
const LAST_WORDS: f64 = 2.0;
/// How much waits for a page that is loading. The older ones go.
const MOST_WAITING: usize = 20;

/// The documents that the extensions opened, and the pages with something to say. An extension has one of each at most.
#[derive(Default)]
pub struct Hidden {
    documents: RefCell<Vec<Document>>,
    saying: RefCell<Vec<Retained<Watcher>>>,
}

type Loaded = Box<dyn FnOnce(&Watcher, Answer)>;

struct Document {
    extension: Id,
    watcher: Retained<Watcher>,
}

pub struct Ivars {
    browser: Retained<Browser>,
    /// The start of every address that it can go to.
    own: String,
    page: OnceCell<Page>,
    /// Hears once how the first load ended.
    loaded: RefCell<Option<Loaded>>,
    /// The code that waits for the page to load.
    waiting: RefCell<Vec<String>>,
    /// Whether it said something since somebody last looked.
    has_spoken: Cell<bool>,
}

define_class!(
    /// A hidden page and what happens to it.
    // SAFETY: NSObject has no subclassing requirements, and `Watcher` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl WKNavigationDelegate for Watcher {
        /// It has the powers of the extension, so it never leaves it. The frames in it are pages of the web.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _page: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let (frame, url) = unsafe { (action.targetFrame(), action.request().URL()) };
            let is_frame = frame.is_some_and(|frame| !unsafe { frame.isMainFrame() });
            let url = url.and_then(|url| url.absoluteString());
            let is_own = url.is_some_and(|url| url.to_string().starts_with(&self.ivars().own));
            decide.call((if is_frame || is_own {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _page: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.tell(Ok(Value::Null));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_not_start(
            &self,
            _page: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.fail(error.localizedDescription().to_string());
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed(&self, _page: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.fail(error.localizedDescription().to_string());
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn died(&self, _page: &WKWebView) {
            self.fail("The page stopped working.".into());
        }
    }
);

impl Watcher {
    fn new(
        browser: &Browser,
        id: &Id,
        configuration: &WKWebViewConfiguration,
        url: &NSURL,
        loaded: impl FnOnce(&Self, Answer) + 'static,
    ) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            own: own(id),
            page: OnceCell::new(),
            loaded: RefCell::new(Some(Box::new(loaded))),
            waiting: RefCell::default(),
            has_spoken: Cell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        unsafe {
            // Nobody can press anything in it.
            configuration
                .setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::None);
            // WebKit stops the pages that are in no window.
            let preferences = configuration.preferences();
            preferences.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
            let page = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                NSRect::ZERO,
                configuration,
            );
            page.setInspectable(true);
            page.setNavigationDelegate(Some(ProtocolObject::from_ref(&*this)));
            page.loadRequest(&NSURLRequest::requestWithURL(url));
            let _ = this.ivars().page.set(page);
        }
        this
    }

    fn page(&self) -> &Page {
        self.ivars().page.get().expect("a watcher has its page")
    }

    fn tell(&self, how: Answer) {
        let loaded = self.ivars().loaded.take();
        if let Some(loaded) = loaded {
            loaded(self, how);
        }
    }

    /// Runs `code`, as soon as the page is there.
    fn say(&self, code: String) {
        let iv = self.ivars();
        let mut waiting = iv.waiting.borrow_mut();
        if waiting.len() == MOST_WAITING {
            waiting.remove(0);
        }
        waiting.push(code);
        drop(waiting);
        if iv.loaded.borrow().is_none() {
            self.say_all();
        }
    }

    fn say_all(&self) {
        self.ivars().has_spoken.set(true);
        for code in self.ivars().waiting.take() {
            let code = NSString::from_str(&code);
            unsafe {
                self.page()
                    .evaluateJavaScript_completionHandler(&code, None)
            };
        }
    }

    /// Lets go of the page when it said nothing for a while.
    fn end_in_silence(&self) {
        self.ivars().has_spoken.set(false);
        let this = self.retain();
        let end = RcBlock::new(move |_| {
            if this.ivars().has_spoken.get() {
                this.end_in_silence();
            } else {
                this.ivars().browser.let_go_of(&this);
            }
        });
        // SAFETY: the block runs on this thread, the one of the timer.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(LAST_WORDS, false, &end) };
    }

    fn fail(&self, why: String) {
        self.tell(Err(why));
        self.ivars().browser.let_go_of(self);
    }
}

fn own(id: &Id) -> String {
    format!("{EXTENSION_SCHEME}://{}/", id.as_str())
}

impl Browser {
    fn hidden(&self) -> Option<&Hidden> {
        Some(self.installed_extensions()?.hidden())
    }

    /// The document that the extension opened.
    pub fn document_of(&self, id: &Id) -> Option<Page> {
        let documents = self.hidden()?.documents.borrow();
        let own = documents.iter().find(|one| one.extension == *id)?;
        Some(own.watcher.page().clone())
    }

    /// Answers when it has loaded.
    pub fn open_document(&self, id: &Id, url: &str, reply: Reply) {
        if self.document_of(id).is_some() {
            return reply(Err(ONLY_ONE.into()));
        }
        let is_own = url.starts_with(&own(id));
        let url = NSURL::URLWithString(&NSString::from_str(url)).filter(|_| is_own);
        let configuration = self
            .installed_extensions()
            .and_then(|extensions| extensions.configuration(id));
        let (Some(url), Some(configuration), Some(hidden)) = (url, configuration, self.hidden())
        else {
            return reply(Err(NOT_OWN.into()));
        };
        // The extension's other pages share the original controller. Only this document copies through Bruma.
        let mtm = self.mtm();
        unsafe {
            let controller = WKUserContentController::new(mtm);
            super::add_what_chrome_has(&controller);
            let world = crate::page::sleep::world(mtm);
            controller.addUserScript(
                &WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(include_str!("offscreen_copy.js")),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    true,
                    &world,
                ),
            );
            controller.addScriptMessageHandler_contentWorld_name(
                ProtocolObject::from_ref(self),
                &world,
                &NSString::from_str(COPIED),
            );
            configuration.setUserContentController(&controller);
        }
        let watcher = Watcher::new(self, id, &configuration, &url, move |_, how| reply(how));
        hidden.documents.borrow_mut().push(Document {
            extension: id.clone(),
            watcher,
        });
    }

    /// Puts in the clipboard what the document of an extension copied, as the extension gave it.
    /// `offscreen_copy.js` says why WebKit does not.
    pub fn copy_from_document(&self, message: &WKScriptMessage) {
        let (page, frame, body) =
            unsafe { (message.webView(), message.frameInfo(), message.body()) };
        let extension = self.hidden().zip(page).and_then(|(hidden, page)| {
            let documents = hidden.documents.borrow();
            let mut documents = documents.iter();
            let own = documents.find(|one| **one.watcher.page() == *page)?;
            Some(own.extension.clone())
        });
        let can_copy = extension.is_some_and(|id| {
            let extensions = self.installed_extensions();
            extensions.is_some_and(|extensions| extensions.can_copy(&id))
        });
        // The frames in it are pages of the web.
        if !can_copy || !unsafe { frame.isMainFrame() } {
            return;
        }
        let Some(copied) = body.downcast_ref::<NSDictionary>() else {
            return;
        };
        let part = |name| {
            let part = copied.objectForKey(name)?.downcast::<NSString>().ok()?;
            Some(part).filter(|part| part.length() > 0)
        };
        if let Some(html) = part(ns_string!("html")) {
            self.copy_html(&html, part(ns_string!("text")).as_deref());
        }
    }

    pub fn close_document(&self, id: &Id) -> Answer {
        let hidden = self.hidden().ok_or(NONE)?;
        // It outlives the borrow, because letting go of a page calls WebKit.
        let closed = {
            let mut documents = hidden.documents.borrow_mut();
            let place = documents.iter().position(|one| one.extension == *id);
            documents.remove(place.ok_or(NONE)?)
        };
        closed.watcher.tell(Err("The document was closed.".into()));
        Ok(Value::Null)
    }

    /// The page of `watcher` ends. Calling WebKit with something borrowed would be a panic.
    fn let_go_of(&self, watcher: &Watcher) {
        let Some(hidden) = self.hidden() else { return };
        let is_it = |other: &Watcher| std::ptr::eq(other, watcher);
        let documents = hidden.documents.take().into_iter();
        let (gone, stay): (Vec<_>, _) = documents.partition(|one| is_it(&one.watcher));
        hidden.documents.replace(stay);
        let saying = hidden.saying.take().into_iter();
        let (said, waiting): (Vec<_>, _) = saying.partition(|one| is_it(one));
        hidden.saying.replace(waiting);
        drop((gone, said));
    }

    /// Runs `code` once in a page of the extension that lasts for a moment. What comes meanwhile runs there too.
    pub fn run_in_extension(&self, id: &Id, code: String) {
        let Some(hidden) = self.hidden() else { return };
        let own_pages = own(id);
        let open = {
            let saying = hidden.saying.borrow();
            let mut open = saying.iter();
            open.find(|one| one.ivars().own == own_pages).cloned()
        };
        if let Some(open) = open {
            return open.say(code);
        }
        let configuration = self
            .installed_extensions()
            .and_then(|extensions| extensions.configuration(id));
        let url = NSURL::URLWithString(&NSString::from_str(&(own_pages + EMPTY_PAGE)));
        let (Some(configuration), Some(url)) = (configuration, url) else {
            return;
        };
        let watcher = Watcher::new(self, id, &configuration, &url, move |watcher, how| {
            if how.is_ok() {
                watcher.say_all();
                watcher.end_in_silence();
            }
        });
        watcher.say(code);
        hidden.saying.borrow_mut().push(watcher);
    }

    /// Ends what the extension does out of sight.
    pub fn close_hidden_pages(&self, id: &Id) {
        let _ = self.close_document(id);
    }

    /// What `runtime.getContexts` says of the pages that WebKit does not call tabs.
    pub fn contexts_of(&self, id: &Id) -> Value {
        let page = |kind: &str, page: Option<Page>| {
            let url = page.and_then(|page| unsafe { page.URL() }?.absoluteString())?;
            Some(json!({ "contextType": kind, "documentUrl": url.to_string() }))
        };
        // It asks from a page or from the background, so the background can be resting.
        let is_awake = self.running_extensions().iter().any(|(own, ..)| own == id);
        let background = is_awake.then(|| json!({ "contextType": "BACKGROUND" }));
        let document = page("OFFSCREEN_DOCUMENT", self.document_of(id));
        let popup = page("POPUP", self.popup_of(id));
        let all = background.into_iter().chain(document).chain(popup);
        all.collect()
    }
}
