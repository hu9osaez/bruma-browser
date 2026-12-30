//! What WebKit, and through it the extensions, knows of the window and its tabs.
//!
//! WebKit asks these objects, and they only pass it on: the tabs are in `Browser`, and which of them WebKit knows is in `Extensions`.

use std::cell::{Cell, LazyCell, OnceCell};
use std::ptr::{NonNull, null_mut};

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_app_kit::NSWindowStyleMask;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::tabs::Placement;

use crate::browser::Browser;
use crate::extensions::Ask;
use crate::extensions::bridge;

type Done = DynBlock<dyn Fn(*mut NSError)>;
pub type AnyTab = ProtocolObject<dyn WKWebExtensionTab>;
type AnyWindow = ProtocolObject<dyn WKWebExtensionWindow>;

/// What Chrome says.
const NOT_ALLOWED: &str = "Not allowed to load local resource.";
/// The versions of WebKit whose questions are known to come in the order that `Check` needs. A new one goes here only
/// after "every list has all the tabs" of `tests/extensions.test.mjs` passes with it here.
const TESTED: [&str; 1] = ["21624.5.1.11.3"];

/// What WebKit asked last.
#[derive(Clone, Copy, PartialEq)]
enum Question {
    Front,
    Tabs,
    Other,
}

/// Each time WebKit asks for the tab in front, it then asks for all of them, only to see that it is there. It does that
/// once per tab when an extension looks for the one in front, and with 500 tabs the window stops for a tenth of a second.
/// This tells that check, which needs no other tab, from a list that an extension will see.
struct Check {
    last: Cell<Question>,
    is_tested: LazyCell<bool>,
}

impl Check {
    fn new(is_tested: fn() -> bool) -> Self {
        Self {
            last: Cell::new(Question::Other),
            is_tested: LazyCell::new(is_tested),
        }
    }

    /// WebKit asks for the tab in front, which may be a private one that it cannot know.
    fn front(&self, is_there: bool) {
        // After a list WebKit checks that list with this, and does not ask for the tabs again. If the list had a tab that is
        // new to an extension, WebKit asked about it in between and this waits for a check that never comes: the next
        // question about a tab ends it.
        let is_first = self.last.get() != Question::Tabs;
        let opens = is_first && is_there && *self.is_tested;
        self.last.set(if opens {
            Question::Front
        } else {
            Question::Other
        });
    }

    /// WebKit asks for the tabs. If it is only a check, the one in front is enough.
    fn tabs(&self) -> bool {
        let is_check = self.last.get() == Question::Front;
        self.last.set(if is_check {
            Question::Other
        } else {
            Question::Tabs
        });
        is_check
    }

    /// WebKit asks something else.
    fn other(&self) {
        self.last.set(Question::Other);
    }
}

/// Of the WebKit that runs, which macOS can update without Bruma.
fn is_tested() -> bool {
    // SAFETY: the class is in WebKit, which is loaded.
    let webkit = unsafe { NSBundle::bundleForClass(WKWebView::class()) };
    let info = webkit.infoDictionary();
    let version = info.and_then(|info| info.objectForKey(ns_string!("CFBundleVersion")));
    let version = version.and_then(|version| version.downcast::<NSString>().ok());
    version.is_some_and(|version| TESTED.contains(&&*version.to_string()))
}

pub struct Ivars {
    /// Empty only while the browser opens.
    browser: OnceCell<Retained<Browser>>,
    check: Check,
}

define_class!(
    /// The only window, which also answers for the browser.
    // SAFETY: NSObject has no subclassing requirements, and `WebWindow` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct WebWindow;

    unsafe impl NSObjectProtocol for WebWindow {}

    unsafe impl WKWebExtensionWindow for WebWindow {
        #[unsafe(method_id(tabsForWebExtensionContext:))]
        fn tabs(&self, _context: &WKWebExtensionContext) -> Retained<NSArray<AnyTab>> {
            let browser = self.browser();
            let tabs = if self.check().tabs() { browser.known_front().into_iter().collect() } else { browser.known_tabs() };
            tabs.into_iter().map(ProtocolObject::from_retained).collect()
        }

        #[unsafe(method_id(activeTabForWebExtensionContext:))]
        fn active_tab(&self, _context: &WKWebExtensionContext) -> Option<Retained<AnyTab>> {
            let front = self.browser().known_front();
            self.check().front(front.is_some());
            front.map(ProtocolObject::from_retained)
        }

        #[unsafe(method(windowTypeForWebExtensionContext:))]
        fn window_type(&self, _context: &WKWebExtensionContext) -> WKWebExtensionWindowType {
            self.check().other();
            WKWebExtensionWindowType::Normal
        }

        #[unsafe(method(windowStateForWebExtensionContext:))]
        fn window_state(&self, _context: &WKWebExtensionContext) -> WKWebExtensionWindowState {
            self.check().other();
            let window = self.browser().window();
            if window.isMiniaturized() {
                WKWebExtensionWindowState::Minimized
            } else if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
                WKWebExtensionWindowState::Fullscreen
            } else {
                WKWebExtensionWindowState::Normal
            }
        }

        #[unsafe(method(frameForWebExtensionContext:))]
        fn frame(&self, _context: &WKWebExtensionContext) -> NSRect {
            self.check().other();
            self.browser().window().frame()
        }

        #[unsafe(method(screenFrameForWebExtensionContext:))]
        fn screen_frame(&self, _context: &WKWebExtensionContext) -> NSRect {
            self.check().other();
            self.browser().window().screen().map_or(NSRect::ZERO, |screen| screen.frame())
        }

        #[unsafe(method(focusForWebExtensionContext:completionHandler:))]
        fn focus(&self, _context: &WKWebExtensionContext, done: &Done) {
            self.browser().window().makeKeyAndOrderFront(None);
            done.call((null_mut(),));
        }
    }

    unsafe impl WKWebExtensionControllerDelegate for WebWindow {
        #[unsafe(method_id(webExtensionController:openWindowsForExtensionContext:))]
        fn open_windows(&self, _controller: &WKWebExtensionController, _context: &WKWebExtensionContext) -> Retained<NSArray<AnyWindow>> {
            self.check().other();
            NSArray::from_retained_slice(&[self.any()])
        }

        #[unsafe(method_id(webExtensionController:focusedWindowForExtensionContext:))]
        fn focused_window(&self, _controller: &WKWebExtensionController, _context: &WKWebExtensionContext) -> Option<Retained<AnyWindow>> {
            self.check().other();
            Some(self.any())
        }

        #[unsafe(method(webExtensionController:openNewTabUsingConfiguration:forExtensionContext:completionHandler:))]
        fn open_tab(&self, _controller: &WKWebExtensionController, wanted: &WKWebExtensionTabConfiguration, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut AnyTab, *mut NSError)>) {
            let (url, in_front) = unsafe { (wanted.url(), wanted.shouldBeActive()) };
            if url.as_deref().is_some_and(|url| !self.browser().extension_can_open(context, url)) {
                return done.call((null_mut(), Retained::as_ptr(&refusal(NOT_ALLOWED)).cast_mut()));
            }
            let placement = if in_front { Placement::Front } else { Placement::Behind };
            let tab = ProtocolObject::from_retained(self.open(url.as_deref(), placement));
            done.call((Retained::as_ptr(&tab).cast_mut(), null_mut()));
        }

        /// There is only one window, so what would be in another one goes in tabs.
        #[unsafe(method(webExtensionController:openNewWindowUsingConfiguration:forExtensionContext:completionHandler:))]
        fn open_window(&self, _controller: &WKWebExtensionController, wanted: &WKWebExtensionWindowConfiguration, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut AnyWindow, *mut NSError)>) {
            let urls = unsafe { wanted.tabURLs() };
            if urls.iter().any(|url| !self.browser().extension_can_open(context, &url)) {
                return done.call((null_mut(), Retained::as_ptr(&refusal(NOT_ALLOWED)).cast_mut()));
            }
            for url in urls.iter() {
                self.open(Some(&url), Placement::Front);
            }
            if urls.is_empty() {
                self.open(None, Placement::Front);
            }
            done.call((Retained::as_ptr(&self.any()).cast_mut(), null_mut()));
        }

        #[unsafe(method(webExtensionController:openOptionsPageForExtensionContext:completionHandler:))]
        fn open_options(&self, _controller: &WKWebExtensionController, context: &WKWebExtensionContext, done: &Done) {
            self.open(unsafe { context.optionsPageURL() }.as_deref(), Placement::Front);
            done.call((null_mut(),));
        }

        #[unsafe(method(webExtensionController:promptForPermissions:inTab:forExtensionContext:completionHandler:))]
        fn ask_for_permissions(&self, _controller: &WKWebExtensionController, wanted: &NSSet<WKWebExtensionPermission>, _tab: Option<&AnyTab>, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(NonNull<NSSet<WKWebExtensionPermission>>, *mut NSDate)>) {
            let (done, granted) = (done.copy(), wanted.retain());
            let names = wanted.iter().map(|name| name.to_string()).collect();
            self.browser().ask_for_extension(context, Ask::Permissions(names), move |yes| {
                let granted = if yes { granted.clone() } else { NSSet::new() };
                done.call(((&*granted).into(), null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:promptForPermissionToAccessURLs:inTab:forExtensionContext:completionHandler:))]
        fn ask_for_urls(&self, _controller: &WKWebExtensionController, wanted: &NSSet<NSURL>, _tab: Option<&AnyTab>, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(NonNull<NSSet<NSURL>>, *mut NSDate)>) {
            let (done, granted) = (done.copy(), wanted.retain());
            let names = wanted.iter().filter_map(|url| url.absoluteString()).map(|url| url.to_string()).collect();
            self.browser().ask_for_extension(context, Ask::Sites(names), move |yes| {
                let granted = if yes { granted.clone() } else { NSSet::new() };
                done.call(((&*granted).into(), null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:promptForPermissionMatchPatterns:inTab:forExtensionContext:completionHandler:))]
        fn ask_for_sites(&self, _controller: &WKWebExtensionController, wanted: &NSSet<WKWebExtensionMatchPattern>, _tab: Option<&AnyTab>, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(NonNull<NSSet<WKWebExtensionMatchPattern>>, *mut NSDate)>) {
            let (done, granted) = (done.copy(), wanted.retain());
            let names = wanted.iter().map(|pattern| unsafe { pattern.string() }.to_string()).collect();
            self.browser().ask_for_extension(context, Ask::Sites(names), move |yes| {
                let granted = if yes { granted.clone() } else { NSSet::new() };
                done.call(((&*granted).into(), null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:didUpdateAction:forExtensionContext:))]
        fn action_changed(&self, _controller: &WKWebExtensionController, _action: &WKWebExtensionAction, _context: &WKWebExtensionContext) {
            self.browser().show_buttons();
        }

        #[unsafe(method(webExtensionController:presentPopupForAction:forExtensionContext:completionHandler:))]
        fn present_popup(&self, _controller: &WKWebExtensionController, action: &WKWebExtensionAction, context: &WKWebExtensionContext, done: &Done) {
            self.browser().show_popup(context, action);
            done.call((null_mut(),));
        }

        /// No other app is there. Without this an extension would wait for it.
        #[unsafe(method(webExtensionController:connectUsingMessagePort:forExtensionContext:completionHandler:))]
        fn connect_app(&self, _controller: &WKWebExtensionController, _port: &WKWebExtensionMessagePort, _context: &WKWebExtensionContext, done: &Done) {
            done.call((Retained::as_ptr(&refusal(bridge::NO_APP)).cast_mut(),));
        }

        /// What `bridge.js` asks for, which is always a text.
        #[unsafe(method(webExtensionController:sendMessage:toApplicationWithIdentifier:forExtensionContext:replyHandler:))]
        fn message(&self, _controller: &WKWebExtensionController, message: &AnyObject, app: Option<&NSString>, context: &WKWebExtensionContext, reply: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>) {
            let text = message.downcast_ref::<NSString>().map_or_else(String::new, |text| text.to_string());
            let done = reply.copy();
            let answer = Box::new(move |answer| {
                let text = NSString::from_str(&bridge::write(answer));
                done.call((Retained::as_ptr(&text).cast_mut().cast(), null_mut()));
            });
            if let Err(why) = self.browser().answer_extension(context, app.map(|app| app.to_string()), &text, answer) {
                reply.call((null_mut(), Retained::as_ptr(&refusal(why)).cast_mut()));
            }
        }
    }

    impl WebWindow {
        #[unsafe(method(grantsChanged:))]
        fn grants_changed(&self, notification: &NSNotification) {
            let context = notification.object().and_then(|object| object.downcast::<WKWebExtensionContext>().ok());
            if let Some(context) = context {
                self.browser().keep_grants(&context);
            }
        }
    }
);

fn refusal(why: &str) -> Retained<NSError> {
    let why = NSString::from_str(why);
    let why: &AnyObject = &why;
    // SAFETY: the description is a string, as the key wants.
    unsafe {
        let info = NSDictionary::from_slices(&[NSLocalizedDescriptionKey], &[why]);
        NSError::errorWithDomain_code_userInfo(ns_string!("app.bruma"), 1, Some(&info))
    }
}

impl WebWindow {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: OnceCell::new(),
            check: Check::new(is_tested),
        });
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    /// Nobody asks anything before this.
    pub fn connect(&self, browser: &Browser) {
        let _ = self.ivars().browser.set(browser.retain());
    }

    fn browser(&self) -> &Browser {
        self.ivars().browser.get().expect("the browser is open")
    }

    fn check(&self) -> &Check {
        &self.ivars().check
    }

    fn open(&self, url: Option<&NSURL>, placement: Placement) -> Retained<WebTab> {
        let tab = self.browser().open_url(url, placement);
        self.browser().sync();
        tab
    }

    fn any(&self) -> Retained<AnyWindow> {
        ProtocolObject::from_retained(self.retain())
    }
}

define_class!(
    /// A tab. It is the same object while the tab sleeps, wakes up or changes its page.
    // SAFETY: NSObject has no subclassing requirements, and `WebTab` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<WebWindow>]
    #[derive(PartialEq)]
    pub struct WebTab;

    unsafe impl NSObjectProtocol for WebTab {}

    unsafe impl WKWebExtensionTab for WebTab {
        #[unsafe(method_id(windowForWebExtensionContext:))]
        fn window(&self, _context: &WKWebExtensionContext) -> Option<Retained<AnyWindow>> {
            self.ivars().check().other();
            Some(self.ivars().any())
        }

        #[unsafe(method(indexInWindowForWebExtensionContext:))]
        fn index_in_window(&self, _context: &WKWebExtensionContext) -> usize {
            self.ivars().check().other();
            let known = self.browser().known_tabs();
            known.iter().position(|tab| **tab == *self).unwrap_or(NSNotFound as usize)
        }

        /// None while the tab is asleep.
        #[unsafe(method_id(webViewForWebExtensionContext:))]
        fn page(&self, _context: &WKWebExtensionContext) -> Option<Retained<WKWebView>> {
            self.ivars().check().other();
            self.browser().tab(self).and_then(|tab| tab.page().cloned())
        }

        #[unsafe(method_id(titleForWebExtensionContext:))]
        fn title(&self, _context: &WKWebExtensionContext) -> Option<Retained<NSString>> {
            self.ivars().check().other();
            self.browser().tab(self).map(|tab| tab.title())
        }

        #[unsafe(method_id(urlForWebExtensionContext:))]
        fn url(&self, _context: &WKWebExtensionContext) -> Option<Retained<NSURL>> {
            self.ivars().check().other();
            self.browser().tab(self).and_then(|tab| NSURL::URLWithString(&tab.url()))
        }

        #[unsafe(method(isLoadingCompleteForWebExtensionContext:))]
        fn is_loaded(&self, _context: &WKWebExtensionContext) -> bool {
            self.ivars().check().other();
            self.browser().tab(self).is_none_or(|tab| !tab.is_loading())
        }

        #[unsafe(method(isSelectedForWebExtensionContext:))]
        fn is_selected(&self, _context: &WKWebExtensionContext) -> bool {
            self.ivars().check().other();
            self.browser().known_front().is_some_and(|front| *front == *self)
        }

        #[unsafe(method(zoomFactorForWebExtensionContext:))]
        fn zoom(&self, _context: &WKWebExtensionContext) -> f64 {
            self.ivars().check().other();
            let Some(tab) = self.browser().tab(self) else {
                return 1.0;
            };
            if let Some(page) = tab.page() {
                return unsafe { page.pageZoom() };
            }
            tab.zoom().unwrap_or(1.0)
        }

        #[unsafe(method(sizeForWebExtensionContext:))]
        fn size(&self, _context: &WKWebExtensionContext) -> NSSize {
            self.ivars().check().other();
            self.browser().content().bounds().size
        }

        #[unsafe(method(setZoomFactor:forWebExtensionContext:completionHandler:))]
        fn set_zoom(&self, factor: f64, _context: &WKWebExtensionContext, done: &Done) {
            let browser = self.browser();
            self.with_page(done, |page| browser.set_zoom(page, factor));
        }

        #[unsafe(method(loadURL:forWebExtensionContext:completionHandler:))]
        fn load(&self, url: &NSURL, context: &WKWebExtensionContext, done: &Done) {
            let browser = self.browser();
            if !browser.extension_can_open(context, url) {
                return done.call((Retained::as_ptr(&refusal(NOT_ALLOWED)).cast_mut(),));
            }
            self.with_page(done, |page| browser.load_in(page, &NSURLRequest::requestWithURL(url)));
        }

        #[unsafe(method(reloadFromOrigin:forWebExtensionContext:completionHandler:))]
        fn reload(&self, from_origin: bool, _context: &WKWebExtensionContext, done: &Done) {
            self.with_page(done, |page| unsafe {
                if from_origin {
                    page.reloadFromOrigin();
                } else {
                    page.reload();
                }
            });
        }

        #[unsafe(method(goBackForWebExtensionContext:completionHandler:))]
        fn go_back(&self, _context: &WKWebExtensionContext, done: &Done) {
            self.with_page(done, |page| drop(unsafe { page.goBack() }));
        }

        #[unsafe(method(goForwardForWebExtensionContext:completionHandler:))]
        fn go_forward(&self, _context: &WKWebExtensionContext, done: &Done) {
            self.with_page(done, |page| drop(unsafe { page.goForward() }));
        }

        #[unsafe(method(activateForWebExtensionContext:completionHandler:))]
        fn activate(&self, _context: &WKWebExtensionContext, done: &Done) {
            self.browser().activate(self);
            done.call((null_mut(),));
        }

        #[unsafe(method(setSelected:forWebExtensionContext:completionHandler:))]
        fn select(&self, selected: bool, _context: &WKWebExtensionContext, done: &Done) {
            if selected {
                self.browser().activate(self);
            }
            done.call((null_mut(),));
        }

        #[unsafe(method(closeForWebExtensionContext:completionHandler:))]
        fn close(&self, _context: &WKWebExtensionContext, done: &Done) {
            self.browser().close_but_not_the_window(self);
            done.call((null_mut(),));
        }
    }
);

impl WebTab {
    pub fn new(window: &Retained<WebWindow>) -> Retained<Self> {
        let this = Self::alloc(window.mtm()).set_ivars(window.clone());
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    pub fn any(&self) -> &AnyTab {
        ProtocolObject::from_ref(self)
    }

    fn browser(&self) -> &Browser {
        self.ivars().browser()
    }

    fn with_page(&self, done: &Done, act: impl FnOnce(&WKWebView)) {
        let browser = self.browser();
        if let Some(index) = browser.index_of(self) {
            act(&browser.wake(index));
            browser.sync();
        }
        done.call((null_mut(),));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check() -> Check {
        Check::new(|| true)
    }

    #[test]
    fn a_check_of_the_tab_in_front_needs_no_other() {
        let check = check();
        for _ in 0..3 {
            check.front(true);
            assert!(check.tabs());
        }
        assert!(!check.tabs(), "a check comes once");
    }

    #[test]
    fn a_list_is_whole_after_the_check_of_another() {
        let check = check();
        for _ in 0..3 {
            assert!(!check.tabs());
            check.front(true);
        }
    }

    #[test]
    fn a_list_is_whole_after_any_other_question() {
        let check = check();
        check.front(true);
        check.other();
        assert!(!check.tabs());
    }

    #[test]
    fn a_list_is_whole_without_a_tab_in_front() {
        let check = check();
        check.front(false);
        assert!(!check.tabs());
    }

    #[test]
    fn a_list_is_whole_for_a_webkit_that_nobody_tested() {
        let check = Check::new(|| false);
        for _ in 0..3 {
            check.front(true);
            assert!(!check.tabs());
            check.other();
        }
    }
}
