//! The window: it owns the tabs, runs commands and answers to AppKit and WebKit.
//!
//! What an awake page is (title, address, whether it loads) is asked to its web view every time, never kept.
//! AppKit and WebKit call back into this object, so no borrow of `tabs` may be alive while calling them.

pub mod command;
pub mod dock;
pub mod menu;
pub mod pages;
mod run;
mod setup;
mod shown;
mod side_buttons;
mod tabs;
mod zoom;

pub use setup::{new_configuration, profile, use_proxy, user_agent};

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::mem;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::language::Language;
use bruma_core::lasting::{Lasting, Privacy};
use bruma_core::settings;
use bruma_core::settings::Settings;
use bruma_core::sites::{Rule, Sites};
use bruma_core::tabs::Tabs;
use bruma_core::tabs::mute::{Mute, MutedHosts};
use bruma_extensions::package::Id;

use self::setup::{
    dress, new_line, new_progress, new_window, old_sites, support_folder, user_folder,
};
use self::zoom::ZoomIndicator;
use crate::ask::{self, Asker};
use crate::automation::{self, Config};
use crate::bookmarks::Bookmarks;
use crate::browser::command::Command;
use crate::browser::dock::Dock;
use crate::downloads::list::DownloadList;
use crate::downloads::{Downloads, is_web};
use crate::extensions::{Extensions, bridge};
use crate::history::visits::Visits;
use crate::language;
use crate::page::actions::new_clipboard;
use crate::page::certificate::AcceptedServers;
use crate::page::dialogs::Question;
use crate::page::find::Finder;
use crate::page::held::Held;
use crate::page::popup_notice::Notice;
use crate::page::popups::{Blocked, Popups, is_assisted};
use crate::page::print::Printing;
use crate::page::relief::Relief;
use crate::page::reopen::Kept;
use crate::page::site_icon::Taker;
use crate::page::sleep::Clock;
use crate::page::tab::{self, Asleep, Awake, Document, MOST_EDITED, Page, State, Tab};
use crate::page::veil::{SOMETHING_TO_SEE, Veil};
use crate::page::web_tab::{WebTab, WebWindow};
use crate::page::{context_menu, inspector, sign_in, sleep};
use crate::private::Private;
use crate::reader::Probe;
use crate::reader::panel::ReaderPanel;
use crate::settings::SettingsWindow;
use crate::sites::blocker::{self, Blocker, Source, Status};
use crate::sites::panel::SitePanel;
use crate::start::Start;
use crate::strip::Strip;
use crate::ui::spoken::Spoken;
use crate::ui::theme;
use crate::usage::window::UsageWindow;
use crate::welcome::is_for_somebody_new;
use crate::window::address_field::AddressField;
use crate::window::bar::{Bar, BarButton};
use crate::window::column::Column;
use crate::window::link_preview::LinkPreview;
use crate::window::rows::Rows;
use crate::window::suggestions::Suggestions;
use crate::window::switcher::Switcher;

/// What `sync` shows, and so what has to trigger it.
const OBSERVED: [&str; 6] = [
    "title",
    "URL",
    "loading",
    "estimatedProgress",
    "canGoBack",
    "canGoForward",
];

/// Symbol, name of the text and command of the buttons next to the address, in their order. The tag of a button is its position here.
const BUTTONS: [(&str, &str, Command); 8] = [
    ("chevron.left", "bar.back", Command::Back),
    ("chevron.right", "bar.forward", Command::Forward),
    ("arrow.clockwise", "bar.reload", Command::Reload),
    ("house", "bar.home", Command::GoHome),
    (
        "shield.lefthalf.filled",
        "bar.blocking_on",
        Command::ShowSite,
    ),
    ("xmark", "bar.stop", Command::Stop),
    ("shield.slash", "bar.blocking_off", Command::ShowSite),
    ("shield", "bar.blocking_waits", Command::ShowSite),
];
const RELOAD: usize = 2;
const HOME: usize = 3;
const SHIELD: usize = 4;
const STOP: usize = 5;
const SHIELD_OFF: usize = 6;
const SHIELD_PREPARING: usize = 7;

const PROGRESS_HEIGHT: f64 = 2.0;
/// `WKNavigationAction.buttonNumber` for the middle button.
const MIDDLE_BUTTON: NSInteger = 4;
const CRASH_LOOP: Duration = Duration::from_secs(10);
/// How long a click may take to open a tab behind.
const CLICK: Duration = Duration::from_secs(1);
pub const NO_TAB: &str = "no such tab";
const NO_GROUP: &str = "no such group";
pub const IS_ASLEEP: &str = "the tab is asleep";

pub struct Ivars {
    window: Retained<NSWindow>,
    rows: Rows,
    bar: Bar,
    column: Column,
    buttons: Vec<Retained<BarButton>>,
    capsule: Retained<NSView>,
    address: Retained<AddressField>,
    progress: Retained<NSBox>,
    line: Retained<NSBox>,
    finder: Spoken<Retained<Finder>>,
    strip: Retained<Strip>,
    configuration: Retained<WKWebViewConfiguration>,
    private: Private,
    settings: Rc<settings::Kept>,
    blocker: Rc<Blocker>,
    tabs: RefCell<Tabs<Tab>>,
    /// The sites muted in this run for the normal tabs. It is never written.
    muted: RefCell<MutedHosts>,
    web: Retained<WebWindow>,
    extensions: Option<Extensions>,
    site_panel: Spoken<Retained<SitePanel>>,
    reader_panel: Retained<ReaderPanel>,
    zoom_indicator: Retained<ZoomIndicator>,
    settings_window: RefCell<Option<Retained<SettingsWindow>>>,
    usage: RefCell<Option<Retained<UsageWindow>>>,
    alerts: RefCell<Vec<Retained<NSAlert>>>,
    page_sheet: RefCell<Weak<NSWindow>>,
    /// The texts of the last menu of a page, which an automated run does not open.
    last_page_menu: RefCell<Vec<String>>,
    clock: Clock,
    relief: Relief,
    held: Held,
    popups: Popups,
    notice: RefCell<Option<Retained<Notice>>>,
    certificates: AcceptedServers,
    late_titles: RefCell<Vec<Page>>,
    last_crash: Cell<Option<(*const WKWebView, Instant)>>,
    kept: Kept,
    printing: Printing,
    visits: Visits,
    bookmarks: Bookmarks,
    suggestions: Suggestions,
    switcher: RefCell<Option<Retained<Switcher>>>,
    /// In the place of the page in front, while its tab sleeps.
    veil: RefCell<Option<Retained<Veil>>>,
    link_preview: OnceCell<Retained<LinkPreview>>,
    downloads: Retained<Downloads>,
    download_list: Spoken<Retained<DownloadList>>,
    clipboard: Retained<NSPasteboard>,
    asker: Asker,
    start: Start,
    dock: Dock,
    is_automated: bool,
    in_sight: bool,
    /// Whether this run begins with the welcome, when nobody asks for something else.
    takes_welcome: bool,
    system_language: Option<Language>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Browser` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Browser;

    unsafe impl NSObjectProtocol for Browser {}

    impl Browser {
        /// What the person asks of macOS for the eyes does not always change the look of the windows.
        #[unsafe(method(sightChanged:))]
        fn sight_changed(&self, _notification: &NSNotification) {
            for window in NSApplication::sharedApplication(self.mtm()).windows() {
                // The bar and the strip are beside the content, in the view around it.
                // SAFETY: the window keeps it, and nothing takes it away meanwhile.
                let all = window.contentView().and_then(|content| unsafe { content.superview() });
                if let Some(all) = all {
                    theme::draw_again(&all);
                }
            }
            self.sync();
        }

        #[unsafe(method(runMenuItem:))]
        fn run_menu_item(&self, item: &NSMenuItem) {
            let Some(command) = menu::command(item.tag()) else { return };
            // The keys that close a tab close any other window of Bruma when it is the one in use.
            match self.other_window_in_use() {
                Some(window) if *command == Command::CloseActiveTab => window.close(),
                _ => self.run_from_window(command.clone()),
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            menu::command(item.tag()).is_none_or(|command| {
                let front = self.front();
                let url = front.address();
                let on = match command {
                    Command::ToggleRule(Rule::ShowsAds) => self.blocking_at(url.as_deref(), front.privacy) == Status::On,
                    Command::ToggleRule(rule) => self.rule_at(url.as_deref(), front.privacy, *rule),
                    Command::ToggleColumn => self.strip().is_column(),
                    Command::ToggleFloating => self.floating_tab().is_some(),
                    Command::ToggleInspector => front.page().is_some_and(|page| inspector::is_open(page)),
                    Command::Bookmarks(action) => self.is_on_in_bookmarks(action),
                    Command::ToggleReader => self.is_reading(),
                    _ => false,
                };
                item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
                self.can_run(command)
            })
        }

        #[unsafe(method(pressButton:))]
        fn press_button(&self, button: &NSButton) {
            let (.., command) = &BUTTONS[button.tag() as usize];
            self.run_from_window(command.clone());
        }

        #[unsafe(method(pressExtension:))]
        fn press_extension_button(&self, button: &NSButton) {
            if let Some(id) = button.identifier().and_then(|id| Id::parse(&id.to_string())) {
                self.run_from_window(Command::PressExtension(id));
            }
        }

        #[unsafe(method(installShownExtension:))]
        fn press_store_button(&self, _button: &NSButton) {
            self.run_from_window(Command::InstallShownExtension);
        }

        /// "Download Image" and "Download Linked File" of the menu of a page. The name is private: without it they do nothing.
        #[unsafe(method(_webView:contextMenuDidCreateDownload:))]
        fn menu_downloads(&self, page: &WKWebView, download: &WKDownload) {
            self.person_downloads(page, download);
        }

        /// The name is private: without it the menu is in the language of the system.
        #[unsafe(method(_webView:getContextMenuFromProposedMenu:forElement:userInfo:completionHandler:))]
        fn page_menu(&self, _page: &WKWebView, menu: &NSMenu, _element: &AnyObject, _info: Option<&AnyObject>, done: &DynBlock<dyn Fn(*mut NSMenu)>) {
            self.show_page_menu(menu, done);
        }

        /// The name is private: without it nobody sees where a link goes.
        #[unsafe(method(_webView:mouseDidMoveOverElement:withFlags:userInfo:))]
        fn pointer_over(&self, page: &WKWebView, element: &AnyObject, _keys: NSEventModifierFlags, _info: Option<&AnyObject>) {
            self.pointer_moved(page, element);
        }

        /// The button of a PDF. The name is private: without it the button does nothing.
        #[unsafe(method(_webView:saveDataToFile:suggestedFilename:mimeType:originatingURL:))]
        fn save_pdf(&self, page: &WKWebView, bytes: &NSData, name: &NSString, _kind: &NSString, _url: &NSURL) {
            // The process of the page can say it too, with no button.
            let was_pressed = self.awake(page, |awake| awake.downloads.use_act()) != Some(false);
            if self.downloads().are_possible() && (was_pressed || is_assisted()) {
                self.downloads().save(&name.to_string(), bytes, tab::url_on_screen(page), self.privacy_of(page));
            }
        }

        /// The name is private: without it a page believes that its window is 0 wide and 0 high.
        #[unsafe(method(_webView:getWindowFrameWithCompletionHandler:))]
        fn window_of_page(&self, page: &WKWebView, done: &DynBlock<dyn Fn(NSRect)>) {
            let frame = page.window().map_or_else(|| self.window().frame(), |window| window.frame());
            done.call((frame,));
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn page_changed(&self, key: Option<&NSString>, page: Option<&WKWebView>, _change: *mut AnyObject, _context: *mut c_void) {
            if let (Some(key), Some(page)) = (key, page) {
                let key = key.to_string();
                if key == "title" && self.title_waits(page) {
                    return;
                }
                self.follow_visit(&key, page);
            }
            self.sync();
        }
    }

    unsafe impl NSApplicationDelegate for Browser {
        /// The links that opened Bruma come before this.
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_launch(&self, _notification: &NSNotification) {
            self.say_when_bookmarks_broke();
            self.welcome();
        }

        #[unsafe(method(application:openURLs:))]
        fn open_links(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            self.open_from_outside(urls.to_vec());
            // It may be minimized.
            self.window().makeKeyAndOrderFront(None);
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, app: &NSApplication) -> NSApplicationTerminateReply {
            self.dismiss_sheet();
            let app = app.retain();
            self.ask_before_leaving(move |_, yes| app.replyToApplicationShouldTerminate(yes))
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            self.downloads().discard_unfinished();
            if let Some(extensions) = self.installed_extensions() {
                extensions.notices().end();
            }
        }
    }

    unsafe impl NSWindowDelegate for Browser {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }

        /// The person may have moved a file with the Finder, and the page of the downloads is still in front.
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            self.inner_changed(Inner::Downloads);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.place_column();
            self.close_suggestions();
            self.close_switcher();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.close_suggestions();
            // WebKit does not look at the pointer in a window behind.
            self.hide_link();
        }

        /// Minimized, behind other windows, or in sight again.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_sight_changed(&self, _notification: &NSNotification) {
            self.strip().refresh_grid();
        }

        #[unsafe(method(windowDidEndSheet:))]
        fn sheet_ended(&self, _notification: &NSNotification) {
            self.ask_held_soon();
        }

        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _window: &NSWindow) -> bool {
            self.close_when_allowed(|this| this.window().close());
            false
        }
    }

    unsafe impl NSControlTextEditingDelegate for Browser {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn address_key(&self, _control: &NSControl, editor: &NSTextView, action: Sel) -> bool {
            if self.press_in_suggestions(editor, action) {
                true
            } else if action == sel!(insertNewline:) {
                if let Some(address) = Address::from_typed(&editor.string().to_string()) {
                    self.run_from_window(Command::Go(address));
                }
                true
            } else if action == sel!(cancelOperation:) {
                // Nobody says that the editing ended, and an answer may still be on its way.
                self.close_suggestions();
                self.ivars().address.stop_editing();
                self.show_address();
                self.focus_page();
                true
            } else {
                false
            }
        }

        #[unsafe(method(controlTextDidChange:))]
        fn address_changed(&self, _notification: &NSNotification) {
            self.address_typed();
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn address_left(&self, _notification: &NSNotification) {
            self.close_suggestions();
            self.show_address();
        }
    }

    unsafe impl NSTextFieldDelegate for Browser {}

    unsafe impl WKNavigationDelegate for Browser {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(&self, page: &WKWebView, action: &WKNavigationAction, decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            if unsafe { action.navigationType() } == WKNavigationType::FormResubmitted {
                self.ask_to_send_again(page, action, decide);
            } else {
                decide.call((self.policy(page, action),));
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response_policy(&self, page: &WKWebView, response: &WKNavigationResponse, decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            let policy = self.response_policy(page, response);
            if policy == WKNavigationResponsePolicy::Allow && unsafe { response.isForMainFrame() } {
                let url = unsafe { response.response().URL() };
                self.block_there(page, url.as_deref());
                self.set_coming(page, blocker::host(url.as_deref()));
            }
            decide.call((policy,));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn link_became_download(&self, page: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            self.navigation_ended(page, None);
            self.page_downloads(page, download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn answer_became_download(&self, page: &WKWebView, response: &WKNavigationResponse, download: &WKDownload) {
            self.navigation_ended(page, None);
            self.answer_downloads(page, response, download);
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn navigation_started(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
            self.awake(page, |awake| {
                awake.leaving = 1;
                match &mut awake.going {
                    Some(going) if going.is(navigation) => going.has_begun = true,
                    Some(going) if going.has_begun => awake.going = None,
                    _ => (),
                }
            });
            self.sync();
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn page_arrived(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
            if self.is_front_page(page) {
                self.ivars().zoom_indicator.close();
            }
            let is_error = self.awake(page, |awake| navigation.is_some_and(|new| awake.is_failure(new))) == Some(true);
            // The page of an error takes nobody away from what they asked for after it.
            self.navigation_ended(page, navigation.filter(|_| is_error));
            // What the last document asked is about nothing now.
            self.refuse_held(page);
            let url = unsafe { page.URL() };
            let written_by_another = tab::is_written_by_another(url.as_deref());
            let has_password = tab::has_password(url.as_deref());
            let forgotten = self.awake(page, |awake| {
                awake.secret_in_history |= mem::take(&mut awake.form_on_its_way) || has_password;
                let can_return = !awake.sending_form && !written_by_another;
                awake.downloads.leave();
                awake.leaving = 0;
                awake.gesture.leave();
                awake.failure = None;
                awake.is_own = is_error;
                if !is_error {
                    awake.refused = None;
                }
                if let Some(last) = &awake.document {
                    awake.left.leave(last.can_return, Instant::now());
                }
                awake.document = Some(Document { can_return, is_error, since: Instant::now(), edited: Vec::new(), has_files: false, blocked: Blocked::default(), icon: 0 });
                awake.probe = Probe::default();
                awake.runs = None;
                awake.going.as_ref()?.request.clone()
            });
            if self.is_front_page(page) {
                self.dismiss_sheet();
                self.hide_link();
                if let Some(finder) = self.used_finder() {
                    finder.forget();
                }
            }
            // What comes from memory has no answer of a server.
            if url.as_deref().is_some_and(is_web) {
                self.block_there(page, url.as_deref());
            }
            self.hush_arrival(page);
            self.leave_inner(page);
            self.zoom_as_its_site(page);
            self.leave_reader(page);
            self.count_visit(page);
            // WebKit forgets what was asked for while the page of the error was on its way.
            if let Some(request) = forgotten.flatten() {
                self.go(page, unsafe { page.loadRequest(&request) }, Some(request));
            }
            // Before this the address said who wrote the last page.
            self.sync();
        }

        /// The usual answer to a login sends the browser somewhere else, and then the form is not in the history.
        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn page_redirected(&self, page: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.awake(page, |awake| awake.form_on_its_way &= awake.sending_form);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn load_failed(&self, page: &WKWebView, navigation: Option<&WKNavigation>, error: &NSError) {
            self.navigation_ended(page, navigation);
            self.stays_where_it_was(page);
            self.wait_for_download(page);
            self.page_failed(page, error);
        }

        /// WebKit would leave the tab blank. One that nobody sees waits asleep.
        /// One that dies again right after is not reloaded, or it could go on forever.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn page_crashed(&self, page: &WKWebView) {
            if !self.is_front_page(page) {
                return self.put_to_sleep(page, None);
            }
            self.awake(page, |awake| awake.document = None);
            // The article does not need it, and the page comes back when the person leaves it.
            if self.is_reading() {
                return;
            }
            self.hide_link();
            let crash = (ptr::from_ref(page), Instant::now());
            let last = self.ivars().last_crash.replace(Some(crash));
            if last.is_some_and(|(p, at)| p == crash.0 && at.elapsed() < CRASH_LOOP) {
                let item = unsafe { page.backForwardList().currentItem() };
                if let Some(item) = item {
                    let url = unsafe { item.URL() };
                    self.show_error(page, &url, &t!("error.stopped"));
                }
            } else {
                unsafe { page.reload() };
            }
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn challenged(&self, page: &WKWebView, challenge: &NSURLAuthenticationChallenge, answer: &sign_in::Answer) {
            self.answer_challenge(page, challenge, answer);
        }
    }

    /// `WKNavigationDelegatePrivate`, which is not public. A WebKit without it calls nobody.
    impl Browser {
        #[unsafe(method(_webView:contentRuleListWithIdentifier:performedAction:forURL:))]
        fn rule_acted(&self, page: &WKWebView, list: &NSString, action: &AnyObject, _url: &NSURL) {
            // SAFETY: `_WKContentRuleListAction` has it.
            if unsafe { msg_send![action, blockedLoad] } && self.ivars().blocker.has(list) {
                self.count_blocked(page);
            }
        }

        /// Only the page of a tab that wakes up asks for this, for the first time that there is something to see. WebKit also
        /// tells of other events, like the layout of a page that is still empty.
        #[unsafe(method(_webView:renderingProgressDidChange:))]
        fn page_painted(&self, page: &WKWebView, events: NSUInteger) {
            if events & SOMETHING_TO_SEE != 0 && self.is_front_page(page) {
                self.uncover();
            }
        }
    }

    /// `_WKIconLoadingDelegate`, which is not public.
    impl Browser {
        #[unsafe(method(webView:shouldLoadIconWithParameters:completionHandler:))]
        fn icon_offered(&self, page: &WKWebView, icon: &AnyObject, taker: &Taker) {
            self.icon_found(page, icon, taker);
        }
    }

    unsafe impl WKUIDelegate for Browser {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_page(&self, opener: &WKWebView, configuration: &WKWebViewConfiguration, action: &WKNavigationAction, _features: &WKWindowFeatures) -> Option<Page> {
            self.window_for(opener, configuration, action)
        }

        #[unsafe(method(webViewDidClose:))]
        fn page_closed(&self, page: &WKWebView) {
            let mut tabs = self.tabs().0.into_iter();
            // Only a person closes the window.
            if let Some(tab) = tabs.find(|tab| tab.page().is_some_and(|p| **p == *page)) {
                self.close_but_not_the_window(&tab.web);
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, page: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            let question = Question { title: String::new(), detail: message, accept: &t!("common.accept"), can_refuse: false, field: None };
            self.ask_from(page, frame, question, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, page: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            let question = Question { title: String::new(), detail: message, accept: &t!("common.accept"), can_refuse: true, field: None };
            self.ask_from(page, frame, question, move |answer| done.call((answer.is_some().into(),)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(&self, page: &WKWebView, message: &NSString, text: Option<&NSString>, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSString)>) {
            let done = done.copy();
            let field = Some(text.unwrap_or(ns_string!("")));
            let question = Question { title: String::new(), detail: message, accept: &t!("common.accept"), can_refuse: true, field };
            self.ask_from(page, frame, question, move |answer| {
                done.call((answer.as_ref().map_or(ptr::null_mut(), |text| Retained::as_ptr(text).cast_mut()),));
            });
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(&self, page: &WKWebView, parameters: &WKOpenPanelParameters, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
            self.choose_files(page, parameters, frame, done);
        }
    }

    // Not public. Without them `window.print()` does nothing.
    impl Browser {
        #[unsafe(method(_webView:printFrame:pdfFirstPageSize:completionHandler:))]
        fn asked_to_print(&self, page: &WKWebView, frame: &AnyObject, _size: NSSize, done: &DynBlock<dyn Fn()>) {
            self.print_frame(page, frame, done);
        }

        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn print_ended(&self, _operation: &NSPrintOperation, _success: bool, _context: *mut std::ffi::c_void) {
            self.printed();
        }
    }

    unsafe impl WKScriptMessageHandler for Browser {
        /// `unsent.js` sends `false` when something is edited for the first time in a document, and `true` when somebody leaves one with text.
        /// The hidden document of an extension sends what it copied.
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn frame_edited(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            if unsafe { message.name() }.to_string() == crate::extensions::offscreen::COPIED {
                return self.copy_from_document(message);
            }
            let (page, frame, body) = unsafe { (message.webView(), message.frameInfo(), message.body()) };
            let is_leaving = body.downcast_ref::<NSNumber>().is_some_and(NSNumber::as_bool);
            let Some(page) = page else {
                return;
            };
            if body.downcast_ref::<NSString>().is_some_and(|body| *body == *ns_string!("files")) {
                return self.got_files(&page);
            }
            self.awake(&page, |awake| {
                if is_leaving {
                    awake.left.leave_text();
                } else if let Some(document) = &mut awake.document
                    && document.edited.len() < MOST_EDITED
                {
                    document.edited.push(frame);
                }
            });
        }
    }

    unsafe impl WKScriptMessageHandlerWithReply for Browser {
        #[unsafe(method(userContentController:didReceiveScriptMessage:replyHandler:))]
        fn store_asked(&self, _controller: &WKUserContentController, message: &WKScriptMessage, reply: &DynBlock<dyn Fn(*mut AnyObject, *mut NSString)>) {
            let reply = reply.copy();
            self.answer_store_page(message, Box::new(move |answer| {
                let answer = NSString::from_str(&bridge::write(answer));
                reply.call((Retained::as_ptr(&answer).cast_mut().cast(), ptr::null_mut()));
            }));
        }
    }
);

impl Browser {
    /// Whether `page` had too many titles in this second. The last one is shown at the end of it, because each one writes
    /// in the history and paints the window, and a page can have a thousand.
    fn title_waits(&self, page: &WKWebView) -> bool {
        if self.awake(page, |awake| awake.titles.next(Instant::now())) != Some(false) {
            return false;
        }
        let mut late = self.ivars().late_titles.borrow_mut();
        if late.is_empty() {
            let this = self.retain();
            let show = RcBlock::new(move |_| {
                for page in this.ivars().late_titles.take() {
                    this.follow_visit("title", &page);
                }
                this.sync();
            });
            // SAFETY: the main thread schedules the timer and runs it.
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, false, &show) };
        }
        if !late.iter().any(|own| **own == *page) {
            late.push(page.retain());
        }
        true
    }

    /// Opens the window with the tabs of the last time and one per address, or with an empty one.
    /// With a `config` it only sees and leaves what is in the folders that it says.
    pub fn open(
        app: &NSApplication,
        addresses: impl IntoIterator<Item = Address>,
        mut config: Option<Config>,
    ) -> Retained<Self> {
        let mtm = app.mtm();
        let ephemeral = config.is_some();
        let own_clipboard = config.as_ref().is_some_and(|config| !config.clipboard);
        let in_sight = config.as_ref().is_some_and(|config| !config.front);
        let profile = profile(config.as_ref());
        // Before anything is made in that folder.
        let wants_welcome = config.as_ref().is_none_or(|config| config.welcome);
        let takes_welcome = wants_welcome
            && profile.as_deref().is_some_and(is_for_somebody_new)
            && (ephemeral || old_sites() == Sites::default());
        let settings = profile.as_deref().and_then(settings::Kept::read);
        let settings = settings.unwrap_or_else(|| {
            let old = if ephemeral {
                Sites::default()
            } else {
                old_sites()
            };
            let first = Settings {
                sites: Lasting::was_kept(old),
                ..Settings::default()
            };
            settings::Kept::new(profile.as_deref(), first)
        });
        let settings = Rc::new(settings);
        // Before the first text, and before WebKit starts.
        let system_language = config.as_ref().map(|config| config.language);
        language::start(settings.now().language, system_language);
        sleep::suspend_early(config.as_ref().and_then(|config| config.suspends));
        let configuration = new_configuration(mtm);
        let proxy = config.as_ref().and_then(|config| config.proxy);
        if let Some(config) = &config {
            let store = unsafe {
                if config.keeps_data {
                    WKWebsiteDataStore::defaultDataStore(mtm)
                } else {
                    WKWebsiteDataStore::nonPersistentDataStore(mtm)
                }
            };
            use_proxy(&store, proxy);
            unsafe { configuration.setWebsiteDataStore(&store) };
            automation::mock_devices(&configuration);
        }
        let web = WebWindow::new(mtm);
        let folder = match &config {
            Some(config) => config.extensions.clone(),
            None => Some(support_folder().join("extensions")),
        };
        let own_store = config.as_mut().and_then(|config| config.store.take());
        let extensions = folder.map(|folder| {
            // Unlike the pages of an automated run, extensions keep their data. Such a run has a home of its own.
            let data = unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
            use_proxy(&data, proxy);
            let store = own_store.unwrap_or_default();
            Extensions::new(folder, &web, &configuration, &data, store, ephemeral)
        });
        let idle = config.as_ref().and_then(|config| config.idle);
        let downloads = match &config {
            Some(_) => profile.as_ref().map(|profile| profile.join("Downloads")),
            None => user_folder(NSSearchPathDirectory::DownloadsDirectory),
        };
        let stays = config.as_ref().and_then(|config| config.stays);
        let stays = stays.unwrap_or(crate::downloads::STAYS);
        let shows = match &config {
            Some(config) => config.shows,
            None => Some(crate::downloads::SHOWS),
        };
        let answers = match config.as_ref().map(|config| config.answers) {
            Some(Some(port)) => ask::From::Port(port),
            Some(None) => ask::From::Nobody,
            None => ask::From::Web,
        };
        let place = config.as_ref().and_then(|config| config.place);
        let source = match config {
            Some(config) => config.blocking,
            None => Some(Source::standard(&support_folder())),
        };
        let blocker = Blocker::new(source, mtm);
        let window = new_window(mtm);
        let column = Column::new(&window);
        let line = new_line(column.page_area(), mtm);
        let progress = new_progress(column.page_area(), mtm);
        let address = AddressField::new(mtm);
        let strip = Strip::new(mtm);
        let bar = Bar::new(mtm);
        let button = |index| {
            let button = BarButton::new(None, sel!(pressButton:), mtm);
            dress(&button, index, None);
            button
        };

        let this = Self::alloc(mtm).set_ivars(Ivars {
            rows: Rows::new(&window),
            bar,
            column,
            buttons: (0..=SHIELD).map(button).collect(),
            capsule: address.capsule(),
            window,
            address,
            progress,
            line,
            finder: Spoken::default(),
            strip,
            configuration,
            private: Private::new(proxy),
            settings,
            blocker,
            tabs: RefCell::new(Tabs::new(Tab {
                web: WebTab::new(&web),
                privacy: Privacy::Normal,
                state: State::Asleep(Asleep::at(None)),
                seen: None,
                icon: None,
                mute: Mute::default(),
            })),
            muted: RefCell::default(),
            web,
            extensions,
            site_panel: Spoken::default(),
            reader_panel: ReaderPanel::new(mtm),
            zoom_indicator: ZoomIndicator::new(mtm),
            settings_window: RefCell::default(),
            usage: RefCell::default(),
            alerts: RefCell::default(),
            page_sheet: RefCell::default(),
            last_page_menu: RefCell::default(),
            clock: Clock::new(idle),
            relief: Relief::default(),
            held: Held::default(),
            popups: Popups::default(),
            notice: RefCell::default(),
            certificates: AcceptedServers::default(),
            printing: Printing::default(),
            late_titles: RefCell::default(),
            last_crash: Cell::new(None),
            kept: Kept::default(),
            visits: Visits::open(profile.as_deref()),
            bookmarks: Bookmarks::open(profile.as_deref()),
            suggestions: Suggestions::default(),
            switcher: RefCell::default(),
            veil: RefCell::default(),
            link_preview: OnceCell::new(),
            downloads: Downloads::new(downloads, profile.clone(), stays, shows, mtm),
            download_list: Spoken::default(),
            clipboard: new_clipboard(own_clipboard),
            asker: Asker::new(answers),
            start: Start::new(profile.as_deref(), place),
            dock: Dock::default(),
            is_automated: ephemeral,
            in_sight,
            takes_welcome,
            system_language,
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.connect(app);
        this.ivars().reader_panel.connect_browser(&this);
        this.ivars().zoom_indicator.connect_browser(&this);
        this.ivars().strip.connect_browser(&this);
        this.column().connect_browser(&this);
        this.arrange();
        this.watch_actions();

        let urls = addresses
            .into_iter()
            .filter_map(|address| this.request(&address).ok()?.URL());
        this.open_from_outside(urls.collect());
        let browser = this.clone();
        // The window does not wait for the extensions, but the first pages do, or they could not act on them.
        this.start_extensions(move || browser.open_first_tabs(profile.as_deref()));
        if !ephemeral {
            let name = ns_string!("Bruma");
            this.window().setFrameUsingName(name);
            this.window().setFrameAutosaveName(name);
        }
        this.sync();
        this.window().makeKeyAndOrderFront(None);
        this.place_column();
        this.focus_page();
        let browser = this.clone();
        this.ivars()
            .blocker
            .keep_updated(move || browser.blocking_changed());
        this.watch_memory();
        this
    }

    fn connect(&self, app: &NSApplication) {
        let iv = self.ivars();
        iv.web.connect(self);
        iv.downloads.connect(self);
        self.fill_menu_bar(app);
        app.setDelegate(Some(ProtocolObject::from_ref(self)));
        for button in &iv.buttons {
            // SAFETY: `Browser` implements the action.
            unsafe { button.setTarget(Some(self)) };
        }
        self.place_buttons();
        // SAFETY: the browser outlives its window, which does not retain it.
        unsafe { iv.address.setDelegate(Some(ProtocolObject::from_ref(self))) };
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        // SAFETY: `Browser` implements the method, and the center forgets it when it goes away.
        unsafe {
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    self,
                    sel!(sightChanged:),
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                );
        }
    }

    pub fn fill_menu_bar(&self, app: &NSApplication) {
        menu::install(app, self);
        self.show_visits_in_menu(app);
        self.connect_bookmarks(app);
    }

    pub fn close_panels(&self) {
        let iv = self.ivars();
        self.close_suggestions();
        self.close_switcher();
        if let Some(finder) = self.used_finder() {
            finder.close();
        }
        if let Some(panel) = iv.site_panel.get() {
            panel.close();
        }
        if let Some(list) = iv.download_list.get().filter(|it| it.open_view().is_some()) {
            list.close();
        }
        if let Some(extensions) = self.installed_extensions() {
            extensions.close_popup();
            if let Some(menu) = extensions.menu() {
                menu.close_at_once();
            }
        }
        iv.reader_panel.close();
        iv.zoom_indicator.close();
        iv.strip.close_editor();
        if let Some(editor) = iv.bookmarks.editor.take() {
            editor.close();
        }
    }

    pub fn dress_buttons(&self) {
        for (index, button) in self.ivars().buttons.iter().enumerate() {
            dress(button, index, None);
        }
        if let Some(star) = self.bookmarks().star.get() {
            star.dress(star.is_full());
        }
        // The next look at the page makes it again, if there is still something in it.
        self.notice().take();
        // It only has a button once it is made.
        if self.downloads().are_recent() {
            self.download_list().refresh();
        }
        self.place_buttons();
    }

    pub fn reload_errors(&self) {
        for tab in self.tabs().0 {
            let is_error = |awake: &mut Awake| {
                let document = awake.document.as_ref();
                document.is_some_and(|document| document.is_error)
            };
            if let Some(page) = tab
                .page()
                .filter(|page| self.awake(page, is_error) == Some(true))
            {
                unsafe { page.reload() };
            }
        }
    }

    pub fn system_language(&self) -> Option<Language> {
        self.ivars().system_language
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn private(&self) -> &Private {
        &self.ivars().private
    }

    pub fn settings(&self) -> &settings::Kept {
        &self.ivars().settings
    }

    pub fn installed_extensions(&self) -> Option<&Extensions> {
        self.ivars().extensions.as_ref()
    }

    pub fn alerts(&self) -> &RefCell<Vec<Retained<NSAlert>>> {
        &self.ivars().alerts
    }

    pub fn clock(&self) -> &Clock {
        &self.ivars().clock
    }

    pub fn relief(&self) -> &Relief {
        &self.ivars().relief
    }

    pub fn page_sheet(&self) -> &RefCell<Weak<NSWindow>> {
        &self.ivars().page_sheet
    }

    pub fn last_page_menu(&self) -> &RefCell<Vec<String>> {
        &self.ivars().last_page_menu
    }

    pub fn show_page_menu(&self, menu: &NSMenu, done: &DynBlock<dyn Fn(*mut NSMenu)>) {
        context_menu::translate(menu);
        if self.is_automated() {
            let mut texts = Vec::new();
            automation::texts::read_menu(menu, &mut texts);
            self.last_page_menu().replace(texts);
            return done.call((std::ptr::null_mut(),));
        }
        done.call((Retained::as_ptr(&menu.retain()).cast_mut(),));
    }

    pub fn muted(&self) -> &RefCell<MutedHosts> {
        &self.ivars().muted
    }

    pub fn held(&self) -> &Held {
        &self.ivars().held
    }

    pub fn popups(&self) -> &Popups {
        &self.ivars().popups
    }

    pub fn notice(&self) -> &RefCell<Option<Retained<Notice>>> {
        &self.ivars().notice
    }

    pub fn certificates(&self) -> &AcceptedServers {
        &self.ivars().certificates
    }

    pub fn printing(&self) -> &Printing {
        &self.ivars().printing
    }

    pub fn strip(&self) -> &Strip {
        &self.ivars().strip
    }

    pub fn rows(&self) -> &Rows {
        &self.ivars().rows
    }

    pub fn bar(&self) -> &Bar {
        &self.ivars().bar
    }

    pub fn column(&self) -> &Column {
        &self.ivars().column
    }

    pub fn takes_welcome(&self) -> bool {
        self.ivars().takes_welcome
    }

    pub fn is_automated(&self) -> bool {
        self.ivars().is_automated
    }

    pub fn finder(&self) -> Retained<Finder> {
        let new = || Finder::new(self.content());
        self.ivars().finder.get_or_make(new)
    }

    pub fn used_finder(&self) -> Option<Retained<Finder>> {
        self.ivars().finder.get()
    }

    fn site_panel(&self) -> Retained<SitePanel> {
        let new = || SitePanel::new(self);
        self.ivars().site_panel.get_or_make(new)
    }

    pub fn kept(&self) -> &Kept {
        &self.ivars().kept
    }

    pub fn visits(&self) -> &Visits {
        &self.ivars().visits
    }

    pub fn bookmarks(&self) -> &Bookmarks {
        &self.ivars().bookmarks
    }

    pub fn suggestions(&self) -> &Suggestions {
        &self.ivars().suggestions
    }

    pub fn switcher(&self) -> &RefCell<Option<Retained<Switcher>>> {
        &self.ivars().switcher
    }

    pub fn veil(&self) -> &RefCell<Option<Retained<Veil>>> {
        &self.ivars().veil
    }

    pub fn link_preview(&self) -> &OnceCell<Retained<LinkPreview>> {
        &self.ivars().link_preview
    }

    pub fn address_field(&self) -> &AddressField {
        &self.ivars().address
    }

    pub fn downloads(&self) -> &Downloads {
        &self.ivars().downloads
    }

    pub fn download_list(&self) -> Retained<DownloadList> {
        let new = || DownloadList::new(self);
        self.ivars().download_list.get_or_make(new)
    }

    /// Where the pages keep their data. In a person's run the extensions have theirs there too.
    pub fn store(&self) -> Retained<WKWebsiteDataStore> {
        unsafe { self.ivars().configuration.websiteDataStore() }
    }

    pub fn dock(&self) -> &Dock {
        &self.ivars().dock
    }

    pub fn start(&self) -> &Start {
        &self.ivars().start
    }

    pub fn asker(&self) -> &Asker {
        &self.ivars().asker
    }

    pub fn clipboard(&self) -> &NSPasteboard {
        &self.ivars().clipboard
    }
}

/// The event of a mouse with a click, for an automated run.
pub fn mouse_event(
    window: &NSWindow,
    kind: NSEventType,
    place: NSPoint,
    keys: NSEventModifierFlags,
) -> Retained<NSEvent> {
    let now = NSProcessInfo::processInfo().systemUptime();
    let window = window.windowNumber();
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind, place, keys, now, window, None, 0, 1, 1.0,
    )
    .expect("a mouse event")
}
