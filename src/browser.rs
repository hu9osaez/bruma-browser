//! The window: it owns the tabs, runs commands and answers to AppKit and WebKit.
//!
//! What an awake page is (title, address, whether it loads) is asked to its web view every time, never kept.
//! AppKit and WebKit call back into this object, so no borrow of `tabs` may be alive while calling them.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::mem;
use std::path::PathBuf;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::DynBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use crate::address::Address;
use crate::address_field::AddressField;
use crate::article::Change;
use crate::automation::{self, Config};
use crate::bar::{Bar, BarButton};
use crate::blocker::{self, Blocker, Source, Status};
use crate::bookmarking::Bookmarks;
use crate::certificate::{self, Certificates};
use crate::column::Column;
use crate::command::Command;
use crate::dialogs::Question;
use crate::dock::Dock;
use crate::download_list::DownloadList;
use crate::downloads::Downloads;
use crate::extensions::Extensions;
use crate::find::{Finder, Step};
use crate::held::Held;
use crate::lasting::{Lasting, Privacy};
use crate::manager::Manager;
use crate::package::Id;
use crate::page_actions::new_clipboard;
use crate::popup_notice::Notice;
use crate::popups::{Blocked, Popups};
use crate::print::Printing;
use crate::private::Private;
use crate::reader::Probe;
use crate::reader_panel::ReaderPanel;
use crate::reopen::Kept;
use crate::rows::Rows;
use crate::settings::Settings;
use crate::settings_window::SettingsWindow;
use crate::site_icon::{self, Icon, Taker};
use crate::site_panel::SitePanel;
use crate::sites::{Rule, Sites};
use crate::sleep::Clock;
use crate::strip::{Shown, Strip, Title};
use crate::suggestions::Suggestions;
use crate::switcher::Switcher;
use crate::tab::{self, Asleep, Awake, Document, EXTENSION_SCHEME, Page, State, Tab, extension_of};
use crate::tabs::{Closed, Group, GroupId, Placement, Tabs};
use crate::usage_window::UsageWindow;
use crate::visits::{Visit, Visits};
use crate::web_tab::{WebTab, WebWindow};
use crate::zooms::step;
use crate::{error_page, extensions, floating, inspector, menu, quirks, settings, sign_in, sleep};

/// What `sync` shows, and so what has to trigger it.
const OBSERVED: [&str; 6] = [
    "title",
    "URL",
    "loading",
    "estimatedProgress",
    "canGoBack",
    "canGoForward",
];

/// Symbol, label and command of the buttons next to the address, in their order. The tag of a button is its position here.
const BUTTONS: [(&str, &str, Command); 7] = [
    ("chevron.left", "Atrás", Command::Back),
    ("chevron.right", "Adelante", Command::Forward),
    ("arrow.clockwise", "Recargar", Command::Reload),
    (
        "shield.lefthalf.filled",
        "Bloqueo de anuncios activado",
        Command::ShowSite,
    ),
    // The ones below take the place of one above.
    ("xmark", "Detener", Command::Stop),
    (
        "shield.slash",
        "Bloqueo de anuncios desactivado",
        Command::ShowSite,
    ),
    (
        "shield",
        "Preparando el bloqueo de anuncios",
        Command::ShowSite,
    ),
];
const RELOAD: usize = 2;
const SHIELD: usize = 3;
const STOP: usize = 4;
const SHIELD_OFF: usize = 5;
const SHIELD_PREPARING: usize = 6;

const PROGRESS_HEIGHT: f64 = 2.0;
/// `WKNavigationAction.buttonNumber` for the middle button.
const MIDDLE_BUTTON: NSInteger = 4;
const CRASH_LOOP: Duration = Duration::from_secs(10);
/// How long a click may take to open a tab behind.
const CLICK: Duration = Duration::from_secs(1);
pub const NO_TAB: &str = "no such tab";
const NO_GROUP: &str = "no such group";

pub struct Ivars {
    window: Retained<NSWindow>,
    rows: Rows,
    bar: Bar,
    column: Column,
    /// The first ones of `BUTTONS`.
    buttons: Vec<Retained<BarButton>>,
    capsule: Retained<NSView>,
    address: Retained<AddressField>,
    progress: Retained<NSBox>,
    /// This one, the panel and the list start with their first use.
    finder: OnceCell<Retained<Finder>>,
    strip: Retained<Strip>,
    /// Every page of the web starts from it, but the private ones. WebKit makes its own copy.
    configuration: Retained<WKWebViewConfiguration>,
    private: Private,
    settings: Rc<settings::Kept>,
    blocker: Rc<Blocker>,
    tabs: RefCell<Tabs<Tab>>,
    web: Retained<WebWindow>,
    /// Without them no page can have extensions.
    extensions: Option<Extensions>,
    manager: RefCell<Option<Retained<Manager>>>,
    site_panel: OnceCell<Retained<SitePanel>>,
    reader_panel: Retained<ReaderPanel>,
    settings_window: RefCell<Option<Retained<SettingsWindow>>>,
    usage: RefCell<Option<Retained<UsageWindow>>>,
    /// The questions that wait for an answer.
    alerts: RefCell<Vec<Retained<NSAlert>>>,
    /// The last question of a page.
    page_sheet: RefCell<Weak<NSWindow>>,
    clock: Clock,
    held: Held,
    popups: Popups,
    /// Only while the page in front has something in it.
    notice: RefCell<Option<Retained<Notice>>>,
    certificates: Certificates,
    last_crash: Cell<Option<(*const WKWebView, Instant)>>,
    kept: Kept,
    printing: Printing,
    visits: Visits,
    bookmarks: Bookmarks,
    suggestions: Suggestions,
    /// `None` while it is closed.
    switcher: RefCell<Option<Retained<Switcher>>>,
    downloads: Retained<Downloads>,
    download_list: OnceCell<Retained<DownloadList>>,
    clipboard: Retained<NSPasteboard>,
    dock: Dock,
    /// Such a run starts behind the other windows, and other apps do not close what it opens.
    is_automated: bool,
    in_sight: bool,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Browser` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Browser;

    unsafe impl NSObjectProtocol for Browser {}

    impl Browser {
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
                let on = match command {
                    Command::ToggleRule(Rule::ShowsAds) => self.blocking(&self.page()) == Status::On,
                    Command::ToggleRule(rule) => self.site_has(&self.page(), *rule),
                    Command::ToggleColumn => self.strip().is_column(),
                    Command::ToggleFloating => self.floating_tab().is_some(),
                    Command::ToggleInspector => inspector::is_open(&self.page()),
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

        /// "Download Image" and "Download Linked File" of the menu of a page. The name is private: without it they do nothing.
        #[unsafe(method(_webView:contextMenuDidCreateDownload:))]
        fn menu_downloads(&self, page: &WKWebView, download: &WKDownload) {
            self.person_downloads(page, download);
        }

        /// The button of a PDF. The name is private: without it the button does nothing.
        #[unsafe(method(_webView:saveDataToFile:suggestedFilename:mimeType:originatingURL:))]
        fn save_pdf(&self, page: &WKWebView, bytes: &NSData, name: &NSString, _kind: &NSString, _url: &NSURL) {
            if self.downloads().are_possible() {
                self.downloads().save(&name.to_string(), bytes, unsafe { page.URL() }, self.privacy_of(page));
            }
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn page_changed(&self, key: Option<&NSString>, page: Option<&WKWebView>, _change: *mut AnyObject, _context: *mut c_void) {
            if let (Some(key), Some(page)) = (key, page) {
                self.follow_visit(&key.to_string(), page);
            }
            self.sync();
        }
    }

    unsafe impl NSApplicationDelegate for Browser {
        /// Links from other apps.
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

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.place_column();
            self.close_suggestions();
            self.close_switcher();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.close_suggestions();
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
                self.ivars().address.abortEditing();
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
            decide.call((self.response_policy(page, response),));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn link_became_download(&self, page: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            self.navigation_ended(page);
            self.page_downloads(page, download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn answer_became_download(&self, page: &WKWebView, response: &WKNavigationResponse, download: &WKDownload) {
            self.navigation_ended(page);
            self.answer_downloads(page, response, download);
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn navigation_started(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
            self.awake(page, |awake| {
                awake.started = true;
                let is_own = |going: &mut Retained<WKNavigation>| navigation.is_some_and(|new| ptr::eq(new, &**going));
                awake.going.take_if(|going| !is_own(going))
            });
            self.sync();
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn page_arrived(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
            self.navigation_ended(page);
            // What the last document asked is about nothing now.
            self.refuse_held(page);
            let url = unsafe { page.URL() };
            let written_by_another = tab::is_written_by_another(url.as_deref());
            let has_password = tab::has_password(url.as_deref());
            self.awake(page, |awake| {
                awake.secret_in_history |= mem::take(&mut awake.form_on_its_way) || has_password;
                let can_return = !awake.sending_form && !written_by_another;
                awake.downloads.leave();
                awake.gesture.leave();
                awake.restarts = 0;
                let failure = awake.failure.take();
                let is_error = failure.is_some_and(|failure| navigation.is_some_and(|n| ptr::eq(n, &*failure)));
                if !is_error {
                    awake.refused = None;
                }
                if let Some(last) = &awake.document {
                    awake.left.leave(last.can_return, Instant::now());
                }
                awake.document = Some(Document { can_return, is_error, edited: Vec::new(), blocked: Blocked::default(), icon: 0 });
                awake.probe = Probe::default();
            });
            self.zoom_as_its_site(page);
            self.leave_reader(page);
            self.count_visit(page);
        }

        /// The usual answer to a login sends the browser somewhere else, and then the form is not in the history.
        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn page_redirected(&self, page: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.awake(page, |awake| awake.form_on_its_way &= awake.sending_form);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn load_failed(&self, page: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.navigation_ended(page);
            self.wait_for_download(page);
            self.page_failed(page, error);
        }

        /// WebKit would leave the tab blank. One that nobody sees waits asleep.
        /// One that dies again right after is not reloaded, or it could go on forever.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn page_crashed(&self, page: &WKWebView) {
            if *self.page() != *page {
                return self.put_to_sleep(page);
            }
            self.awake(page, |awake| awake.document = None);
            // The article does not need it, and the page comes back when the person leaves it.
            if self.is_reading() {
                return;
            }
            let crash = (ptr::from_ref(page), Instant::now());
            let last = self.ivars().last_crash.replace(Some(crash));
            if last.is_some_and(|(p, at)| p == crash.0 && at.elapsed() < CRASH_LOOP) {
                let item = unsafe { page.backForwardList().currentItem() };
                if let Some(item) = item {
                    let url = unsafe { item.URL() };
                    self.show_error(page, &url, "La página dejó de funcionar.");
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
            let tabs = self.tabs().0;
            let index = tabs.iter().position(|tab| tab.page().is_some_and(|p| **p == *page));
            // Only a person closes the window.
            if index.is_some() && tabs.len() == 1 {
                self.open_url(None, Placement::Last);
            }
            if index.is_some_and(|index| self.close(index).is_ok()) {
                self.sync();
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, page: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            let question = Question { title: String::new(), detail: message, accept: "Aceptar", can_refuse: false, field: None };
            self.ask_from(page, frame, question, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, page: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            let question = Question { title: String::new(), detail: message, accept: "Aceptar", can_refuse: true, field: None };
            self.ask_from(page, frame, question, move |answer| done.call((answer.is_some().into(),)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(&self, page: &WKWebView, message: &NSString, text: Option<&NSString>, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSString)>) {
            let done = done.copy();
            let field = Some(text.unwrap_or(ns_string!("")));
            let question = Question { title: String::new(), detail: message, accept: "Aceptar", can_refuse: true, field };
            self.ask_from(page, frame, question, move |answer| {
                done.call((answer.as_ref().map_or(ptr::null_mut(), |text| Retained::as_ptr(text).cast_mut()),));
            });
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(&self, page: &WKWebView, parameters: &WKOpenPanelParameters, _frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
            self.choose_files(page, parameters, done);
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
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn frame_edited(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let (page, frame, body) = unsafe { (message.webView(), message.frameInfo(), message.body()) };
            let is_leaving = body.downcast_ref::<NSNumber>().is_some_and(NSNumber::as_bool);
            let Some(page) = page else {
                return;
            };
            self.awake(&page, |awake| {
                if is_leaving {
                    awake.left.leave_text();
                } else if let Some(document) = &mut awake.document {
                    document.edited.push(frame);
                }
            });
        }
    }
);

impl Browser {
    /// Opens the window with the tabs of the last time and one per address, or with an empty one.
    /// With a `config` it only sees and leaves what is in the folders that it says.
    pub fn open(
        app: &NSApplication,
        addresses: impl IntoIterator<Item = Address>,
        config: Option<Config>,
    ) -> Retained<Self> {
        let mtm = app.mtm();
        let ephemeral = config.is_some();
        let in_sight = config.as_ref().is_some_and(|config| config.in_sight);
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
        let extensions = folder.map(|folder| {
            // Unlike the pages of an automated run, extensions keep their data. Such a run has a home of its own.
            let store = unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
            use_proxy(&store, proxy);
            Extensions::new(folder, &web, &configuration, &store, ephemeral)
        });
        let profile = profile(config.as_ref());
        let idle = config.as_ref().and_then(|config| config.idle);
        let downloads = match &config {
            Some(_) => profile.as_ref().map(|profile| profile.join("Downloads")),
            None => user_folder(NSSearchPathDirectory::DownloadsDirectory),
        };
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
        let source = match config {
            Some(config) => config.blocking,
            None => Some(Source::standard(&support_folder())),
        };
        let blocker = Blocker::new(source, mtm);
        let window = new_window(mtm);
        let column = Column::new(&window);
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
            finder: OnceCell::new(),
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
            })),
            web,
            extensions,
            manager: RefCell::default(),
            site_panel: OnceCell::new(),
            reader_panel: ReaderPanel::new(mtm),
            settings_window: RefCell::default(),
            usage: RefCell::default(),
            alerts: RefCell::default(),
            page_sheet: RefCell::default(),
            clock: Clock::new(idle),
            held: Held::default(),
            popups: Popups::default(),
            notice: RefCell::default(),
            certificates: Certificates::default(),
            printing: Printing::default(),
            last_crash: Cell::new(None),
            kept: Kept::default(),
            visits: Visits::open(profile.as_deref()),
            bookmarks: Bookmarks::open(profile.as_deref()),
            suggestions: Suggestions::default(),
            switcher: RefCell::default(),
            downloads: Downloads::new(downloads, mtm),
            download_list: OnceCell::new(),
            clipboard: new_clipboard(ephemeral),
            dock: Dock::default(),
            is_automated: ephemeral,
            in_sight,
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.connect(app);
        this.ivars().reader_panel.connect_browser(&this);
        this.ivars().strip.connect_browser(&this);
        this.column().connect_browser(&this);
        this.arrange();
        this.watch_actions();

        let urls = addresses
            .into_iter()
            .filter_map(|a| request(&a).ok()?.URL());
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
        this.say_when_bookmarks_broke();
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
        menu::install(app, self);
        app.setDelegate(Some(ProtocolObject::from_ref(self)));
        self.show_visits_in_menu(app);
        self.connect_bookmarks(app);
        for button in &iv.buttons {
            // SAFETY: `Browser` implements the action.
            unsafe { button.setTarget(Some(self)) };
        }
        self.place_buttons();
        // SAFETY: the browser outlives its window, which does not retain it.
        unsafe { iv.address.setDelegate(Some(ProtocolObject::from_ref(self))) };
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn web_configuration(&self) -> &WKWebViewConfiguration {
        &self.ivars().configuration
    }

    pub fn private(&self) -> &Private {
        &self.ivars().private
    }

    pub fn settings(&self) -> &settings::Kept {
        &self.ivars().settings
    }

    /// Whether the site of `page` has `rule`.
    pub fn site_has(&self, page: &WKWebView, rule: Rule) -> bool {
        let site = blocker::site(self.url_of(page).as_deref());
        site.is_some_and(|site| {
            let applies = |sites: &Sites| quirks::applies(sites, &site, rule);
            self.with_sites(self.privacy_of(page), applies)
        })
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

    pub fn page_sheet(&self) -> &RefCell<Weak<NSWindow>> {
        &self.ivars().page_sheet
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

    pub fn certificates(&self) -> &Certificates {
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

    pub fn is_automated(&self) -> bool {
        self.ivars().is_automated
    }

    pub fn finder(&self) -> &Finder {
        let new = || Finder::new(self.content());
        self.ivars().finder.get_or_init(new)
    }

    /// `None` while nobody has looked for anything.
    pub fn used_finder(&self) -> Option<&Finder> {
        self.ivars().finder.get().map(|finder| &**finder)
    }

    fn site_panel(&self) -> &SitePanel {
        let new = || SitePanel::new(self);
        self.ivars().site_panel.get_or_init(new)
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

    pub fn address_field(&self) -> &AddressField {
        &self.ivars().address
    }

    pub fn downloads(&self) -> &Downloads {
        &self.ivars().downloads
    }

    pub fn download_list(&self) -> &DownloadList {
        let new = || DownloadList::new(self);
        self.ivars().download_list.get_or_init(new)
    }

    /// Where the pages keep their data. In a person's run the extensions have theirs there too.
    pub fn store(&self) -> Retained<WKWebsiteDataStore> {
        unsafe { self.ivars().configuration.websiteDataStore() }
    }

    pub fn dock(&self) -> &Dock {
        &self.ivars().dock
    }

    pub fn clipboard(&self) -> &NSPasteboard {
        &self.ivars().clipboard
    }

    /// The row with the address, and after it the buttons of the extensions and the downloads.
    fn bar_views(&self) -> Vec<Retained<NSView>> {
        let iv = self.ivars();
        let view = |button: Retained<BarButton>| {
            Retained::into_super(Retained::into_super(Retained::into_super(button)))
        };
        let mut views: Vec<_> = iv.buttons.iter().cloned().map(view).collect();
        views.push(iv.capsule.clone());
        views.extend(self.notice_button());
        let extensions = self.installed_extensions().map(Extensions::buttons);
        let extensions = extensions.unwrap_or_default().into_iter();
        let downloads = iv.download_list.get().and_then(|list| list.button());
        views.extend(extensions.chain(downloads).map(view));
        views
    }

    /// What is at the end of the row with the address.
    pub fn last_in_bar(&self) -> Retained<NSView> {
        self.bar_views().pop().expect("the row is not empty")
    }

    pub fn place_buttons(&self) {
        self.ivars().bar.show(&self.bar_views());
    }

    /// All the tabs as they are now, and the position of the one in front.
    pub fn tabs(&self) -> (Vec<Tab>, usize) {
        let tabs = self.ivars().tabs.borrow();
        (tabs.pages().cloned().collect(), tabs.active_index())
    }

    /// The groups as they are now, and the one of each tab.
    pub fn groups(&self) -> (Vec<Group>, Vec<Option<GroupId>>) {
        let tabs = self.ivars().tabs.borrow();
        let own = (0..tabs.len()).map(|index| tabs.group_of(index));
        (tabs.groups().to_vec(), own.collect())
    }

    pub fn is_hidden(&self, index: usize) -> bool {
        self.ivars().tabs.borrow().is_hidden(index)
    }

    pub fn front_tab(&self) -> Retained<WebTab> {
        self.ivars().tabs.borrow().active().web.clone()
    }

    pub fn index_of(&self, web: &WebTab) -> Option<usize> {
        let tabs = self.ivars().tabs.borrow();
        tabs.pages().position(|tab| *tab.web == *web)
    }

    /// `None` when it is closed.
    pub fn tab(&self, web: &WebTab) -> Option<Tab> {
        let index = self.index_of(web)?;
        self.ivars().tabs.borrow().pages().nth(index).cloned()
    }

    /// The page in front, which wakes up if it was asleep.
    pub fn page(&self) -> Page {
        let front = self.ivars().tabs.borrow().active_index();
        self.wake(front)
    }

    /// The page of a tab that exists.
    pub fn wake(&self, index: usize) -> Page {
        let tab = self.ivars().tabs.borrow().pages().nth(index).cloned();
        let tab = tab.expect("the tab exists");
        let asleep = match tab.state {
            State::Awake(awake) => return awake.page,
            State::Asleep(asleep) => asleep,
        };
        let (page, extension) = self.make_page(asleep.url.as_deref(), tab.privacy);
        // Nobody may see it half restored, so it comes before `adopt`.
        asleep.restore(&page);
        self.adopt(&page);
        let mut awake = Box::new(Awake::new(page.clone(), extension));
        awake.secret_in_history = asleep.secret_in_history;
        awake.visit = Visit::before(&asleep);
        self.change_tabs(|tabs| tabs.page_mut(index).state = State::Awake(awake));
        page
    }

    /// A page that can load `url`: the ones of an extension only work with its own configuration, which no private tab has.
    pub fn make_page(&self, url: Option<&NSURL>, privacy: Privacy) -> (Page, Option<Id>) {
        let extension = extension_of(url).filter(|_| privacy == Privacy::Normal);
        let own = extension.and_then(|id| {
            let configuration = self.installed_extensions()?.configuration(&id)?;
            Some((configuration, id))
        });
        let (configuration, extension) = match own {
            Some((configuration, id)) => (configuration, Some(id)),
            None if privacy == Privacy::Private => (self.private_configuration(), None),
            None => (self.ivars().configuration.clone(), None),
        };
        let bounds = self.content().bounds();
        let page = new_page(&configuration, extension.as_ref(), bounds, self.mtm());
        (page, extension)
    }

    fn extension_of_page(&self, page: &WKWebView) -> Option<Id> {
        self.awake(page, |awake| awake.extension.clone()).flatten()
    }

    /// Every change of order or of the tab in front goes through here: the one in front was in use until now.
    pub fn change_tabs<T>(&self, change: impl FnOnce(&mut Tabs<Tab>) -> T) -> T {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let front = tabs.active_mut();
        front.seen = Some(Instant::now());
        if let State::Awake(awake) = &mut front.state {
            awake.used = Instant::now();
        }
        change(&mut tabs)
    }

    /// Changes what is known of a page. `None` when it is not in a tab any more.
    pub fn awake<T>(&self, page: &WKWebView, change: impl FnOnce(&mut Awake) -> T) -> Option<T> {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let mut awake = tabs.pages_mut().filter_map(|tab| match &mut tab.state {
            State::Awake(awake) => Some(&mut **awake),
            State::Asleep(_) => None,
        });
        awake.find(|awake| ptr::eq(&*awake.page, page)).map(change)
    }

    /// The address of what `page` shows, which is not yet the one where it is going.
    pub fn url_of(&self, page: &WKWebView) -> Option<Retained<NSURL>> {
        let own = self.awake(page, |awake| awake.url());
        own.unwrap_or_else(|| unsafe { page.URL() })
    }

    /// The person takes `page` somewhere, so its address can say it at once.
    fn go(&self, page: &WKWebView, going: Option<Retained<WKNavigation>>) {
        self.awake(page, |awake| awake.going = going);
    }

    /// Changes what the tab of `page` holds. Returns false when there is none.
    pub fn replace(&self, page: &WKWebView, state: State) -> bool {
        // Outlives the borrow, because letting a page go calls WebKit.
        let _old = {
            let mut tabs = self.ivars().tabs.borrow_mut();
            let place = tabs
                .pages_mut()
                .find(|tab| tab.page().is_some_and(|p| ptr::eq(&**p, page)));
            match place {
                Some(place) => mem::replace(&mut place.state, state),
                None => return false,
            }
        };
        true
    }

    pub fn change_icon(&self, page: &WKWebView, icon: Icon) {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let own = tabs
            .pages_mut()
            .find(|tab| tab.page().is_some_and(|p| ptr::eq(&**p, page)));
        if let Some(tab) = own {
            tab.icon = Some(icon);
        }
    }

    pub fn address_text(&self) -> String {
        self.ivars().address.stringValue().to_string()
    }

    pub fn blocking(&self, page: &WKWebView) -> Status {
        self.blocking_at(page, self.url_of(page).as_deref())
    }

    fn blocking_at(&self, page: &WKWebView, url: Option<&NSURL>) -> Status {
        let blocker = &self.ivars().blocker;
        self.with_sites(self.privacy_of(page), |sites| blocker.status(url, sites))
    }

    /// Makes `page` block what it has to while it shows `url`.
    fn block(&self, page: &WKWebView, url: Option<&NSURL>) {
        let status = self.blocking_at(page, url);
        self.ivars().blocker.apply(page, status);
    }

    /// Pages keep what they already loaded. The ones asleep get their rules when they load again.
    fn blocking_changed(&self) {
        for page in self.tabs().0.iter().filter_map(Tab::page) {
            self.block(page, unsafe { page.URL() }.as_deref());
        }
        self.sync();
    }

    /// Makes `page` load the next time with the rules of the site that it shows.
    pub fn treat(&self, page: &WKWebView) {
        self.treat_as(page, unsafe { page.URL() }.as_deref());
    }

    /// `page` can be the view of an article too.
    pub fn treat_as(&self, page: &WKWebView, url: Option<&NSURL>) {
        self.block(page, url);
        self.present(page, url);
    }

    pub fn run_from_window(&self, command: Command) {
        // An error is a tab that is not there or an address nobody can load. A person sees that nothing happened.
        if self.run(command).is_err() {
            NSBeep();
        }
    }

    pub fn can_run(&self, command: &Command) -> bool {
        let page = self.page();
        unsafe {
            match command {
                Command::Back => page.canGoBack() || self.can_step_in_article(&page, true),
                Command::Forward => page.canGoForward() || self.can_step_in_article(&page, false),
                Command::ToggleReader => self.can_read(&page),
                Command::ShowReaderLook => self.is_reading(),
                Command::Reload
                | Command::ReloadWithoutCache
                | Command::CopyAddress
                | Command::Share
                | Command::StopSound(None) => page.URL().is_some(),
                Command::ToggleFloating => page.URL().is_some() || self.floating_tab().is_some(),
                Command::PasteAndGo => self.has_copied_text(),
                Command::DuplicateTab(None) => self.can_duplicate(),
                Command::Stop => page.isLoading(),
                Command::Find
                | Command::FindNext
                | Command::FindPrevious
                | Command::Print
                | Command::ToggleInspector => page.URL().is_some(),
                Command::ReopenTab => self.can_reopen(),
                Command::SavePage | Command::ExportPdf => self.can_save_page(),
                Command::Bookmarks(action) => self.can_act_on_bookmarks(action),
                Command::ToggleRule(rule) => {
                    let waits =
                        *rule == Rule::ShowsAds && self.blocking(&page) == Status::Preparing;
                    !waits && self.site_of(&page).is_ok()
                }
                _ => true,
            }
        }
    }

    pub fn run(&self, command: Command) -> Result<(), &'static str> {
        self.dismiss_sheet();
        self.close_suggestions();
        if command != Command::SearchTabs {
            self.close_switcher();
        }
        let page = self.page();
        self.person_acted();
        let select = |index| {
            let exists = self.change_tabs(|tabs| tabs.select(index));
            exists.then_some(()).ok_or(NO_TAB)
        };
        let change = |change: &dyn Fn(&mut Tabs<Tab>) -> bool, error| {
            self.change_tabs(change).then_some(()).ok_or(error)
        };
        match command {
            Command::NewTab(None) => drop(self.open_url(None, Placement::Last)),
            Command::NewTab(Some(address)) => {
                let request = request(&address)?;
                self.load_in_new_page(&request, Placement::Last, Privacy::Normal)
            }
            Command::NewPrivateTab(address) => {
                let request = address.as_ref().map(request).transpose()?;
                self.open_private(request.as_deref())
            }
            Command::CloseTab(index) => self.close(index)?,
            Command::CloseActiveTab => self.close(self.tabs().1)?,
            Command::DuplicateTab(index) => self.duplicate_tab(index)?,
            Command::StopSound(index) => self.stop_sound(index)?,
            Command::ReopenTab => self.reopen_tab()?,
            Command::SelectTab(index) => select(index)?,
            Command::SelectLastTab => select(self.tabs().0.len() - 1)?,
            Command::NextTab => self.change_tabs(Tabs::select_next),
            Command::PreviousTab => self.change_tabs(Tabs::select_previous),
            Command::SearchTabs => self.toggle_switcher()?,
            Command::MoveTab(index, to) => change(
                &|tabs| tabs.move_tab(index, to),
                "the tab does not go there",
            )?,
            Command::GroupTab(index) => change(&|tabs| tabs.new_group(index).is_some(), NO_TAB)?,
            Command::JoinGroup(index, id) => change(&|tabs| tabs.join(index, id), NO_GROUP)?,
            Command::LeaveGroup(index) => change(&|tabs| tabs.leave(index), NO_GROUP)?,
            Command::NewTabInGroup(id) => {
                change(&|tabs| tabs.group(id).is_some(), NO_GROUP)?;
                self.open_url(None, Placement::Last);
                change(&|tabs| tabs.join(tabs.len() - 1, id), NO_GROUP)?
            }
            Command::MoveGroup(id, before) => {
                let there = "the group does not go there";
                change(&|tabs| tabs.move_group(id, before), there)?
            }
            Command::ToggleGroup(id) => {
                change(&|tabs| tabs.group(id).is_some(), NO_GROUP)?;
                if !self.change_tabs(|tabs| tabs.toggle(id)) {
                    self.open_url(None, Placement::Last);
                    change(&|tabs| tabs.toggle(id), NO_GROUP)?
                }
            }
            Command::NameGroup(id, name) => {
                change(&|tabs| tabs.rename(id, name.clone()), NO_GROUP)?
            }
            Command::PaintGroup(id, color) => change(&|tabs| tabs.paint(id, color), NO_GROUP)?,
            Command::EditGroup(id) => {
                change(&|tabs| tabs.group(id).is_some(), NO_GROUP)?;
                self.ivars().strip.edit_group(id)
            }
            Command::Ungroup(id) => change(&|tabs| tabs.ungroup(id), NO_GROUP)?,
            Command::CloseGroup(id) => self.close_group(id)?,
            Command::Go(address) => {
                let request = request(&address)?;
                let going = unsafe { page.loadRequest(&request) };
                self.go(&page, going);
                self.focus_page();
            }
            Command::EditAddress => self.ivars().address.edit(),
            Command::Back if self.step_in_article(true) => (),
            Command::Forward if self.step_in_article(false) => (),
            Command::CopyAddress => self.copy_address()?,
            Command::PasteAndGo => self.paste_and_go()?,
            Command::Share => self.share()?,
            Command::Back => self.go(&page, unsafe { page.goBack() }),
            Command::Forward => self.go(&page, unsafe { page.goForward() }),
            Command::Reload => drop(unsafe { page.reload() }),
            Command::ReloadWithoutCache => drop(unsafe { page.reloadFromOrigin() }),
            Command::Stop => {
                unsafe { page.stopLoading() };
                // Nothing says that it ended when it had not begun.
                self.navigation_ended(&page);
            }
            Command::ToggleRule(rule) => {
                if !self.can_run(&command) {
                    return Err("no site, or no lists to block with yet");
                }
                self.toggle_rule(self.privacy_of(&page), &self.site_of(&page)?, rule);
            }
            Command::ToggleRuleOf(site, rule) => self.toggle_rule(Privacy::Normal, &site, rule),
            Command::ForgetSite(site) => {
                self.forget_site(&site);
                if let Some(window) = self.settings_window() {
                    window.drop_site(&site);
                }
            }
            Command::OpenBlocked(index) => self.open_blocked(index)?,
            Command::AllowWindows => self.allow_windows()?,
            Command::AskToClearData(site) => self.ask_to_clear_data(site),
            Command::ClearData(site) => self.clear_data(site),
            Command::ShowSite => self.site_panel().toggle(&self.ivars().buttons[SHIELD]),
            Command::ShowSettings => self.show_settings(),
            Command::ToggleColumn => self.toggle_column(),
            Command::Print => self.print(&self.view_of(&page)),
            Command::ToggleFloating => self.toggle_floating(),
            Command::ToggleReader => self.toggle_reader()?,
            Command::ShowReaderLook => self.ivars().reader_panel.toggle()?,
            Command::ChangeReader(change) => self.change_reader(change),
            Command::ToggleInspector => inspector::toggle(&page)?,
            Command::Find => self.open_finder()?,
            Command::FindNext => self.find(Step::Next)?,
            Command::FindPrevious => self.find(Step::Previous)?,
            Command::ZoomIn if self.is_reading() => self.change_reader(Change::Larger),
            Command::ZoomOut if self.is_reading() => self.change_reader(Change::Smaller),
            Command::ActualSize if self.is_reading() => self.change_reader(Change::UsualSize),
            Command::ZoomIn => self.set_zoom(&page, step(unsafe { page.pageZoom() }, true)),
            Command::ZoomOut => self.set_zoom(&page, step(unsafe { page.pageZoom() }, false)),
            Command::ActualSize => self.set_zoom(&page, 1.0),
            Command::ChooseExtension => self.choose_extension(),
            Command::InstallExtension(file) => self.install_extension(file)?,
            Command::ManageExtensions => self.show_manager(),
            Command::ToggleExtension(id) => self.toggle_extension(&id)?,
            Command::RemoveExtension(id) => self.ask_to_remove_extension(&id)?,
            Command::PressExtension(id) => self.press_extension(&id)?,
            Command::ShowExtensionOptions(id) => self.show_extension_options(&id)?,
            Command::ShowHistory => self.show_history(),
            Command::AskToClearHistory => self.ask_to_clear_history(),
            Command::ClearHistory(span) => self.clear_history(span),
            Command::ForgetPages(addresses) => self.forget_pages(&addresses),
            Command::SavePage => self.save_page()?,
            Command::ExportPdf => self.export_pdf()?,
            Command::ShowDownloads => self.download_list().toggle(),
            Command::CancelDownload(id) => self.downloads().cancel(id)?,
            Command::ResumeDownload(id) => self.resume_download(id)?,
            Command::OpenDownload(id) => self.open_download(id)?,
            Command::RevealDownload(id) => self.reveal_download(id)?,
            Command::ClearDownloads => self.downloads().clear(),
            Command::ShowUsage => self.show_usage(),
            Command::SleepTab(index) => self.ask_to_sleep(index)?,
            Command::SleepAfter(idle) => self.sleep_after(idle),
            Command::Bookmarks(action) => self.act_on_bookmarks(action)?,
        }
        self.sync();
        Ok(())
    }

    fn open_finder(&self) -> Result<(), &'static str> {
        if !self.can_run(&Command::Find) {
            return Err("no page to look in");
        }
        self.finder().open(&self.view_of(&self.page()));
        Ok(())
    }

    /// With the bar closed it opens, with the text of the last time.
    fn find(&self, step: Step) -> Result<(), &'static str> {
        if !self.finder().is_open() {
            self.open_finder()?;
        }
        self.finder().search(step);
        Ok(())
    }

    fn close(&self, index: usize) -> Result<(), &'static str> {
        let (closed, group) = self.change_tabs(|tabs| {
            let group = tabs.group_of(index).and_then(|id| tabs.group(id)).cloned();
            (tabs.close(index), group)
        });
        let closed = closed.ok_or(NO_TAB)?;
        match closed {
            Closed::Window => self.close_when_allowed(|this| {
                this.end_session();
                this.window().close();
            }),
            Closed::Page(tab) => {
                self.keep_closed(&tab, group);
                if let State::Awake(awake) = &tab.state {
                    self.retire(&awake.page);
                }
            }
        }
        Ok(())
    }

    fn close_group(&self, id: GroupId) -> Result<(), &'static str> {
        let range = self.ivars().tabs.borrow().range(id).ok_or(NO_GROUP)?;
        // Whoever closes a group wants to go on. Without this the last tab would take the window with it.
        if range.len() == self.tabs().0.len() {
            self.open_url(None, Placement::Last);
        }
        for index in range.rev() {
            self.close(index)?;
        }
        Ok(())
    }

    /// For a tab that nobody would want back.
    pub fn drop_tab(&self, index: usize) {
        if let Some(Closed::Page(tab)) = self.change_tabs(|tabs| tabs.close(index))
            && let State::Awake(awake) = &tab.state
        {
            self.retire(&awake.page);
        }
        self.sync();
    }

    /// For what an extension closes: the last tab would take the browser with it.
    pub fn close_but_not_the_window(&self, web: &WebTab) {
        if self.tabs().0.len() == 1 {
            self.open_url(None, Placement::Last);
        }
        if let Some(index) = self.index_of(web) {
            let _ = self.close(index);
        }
        self.sync();
    }

    pub fn close_pages_of(&self, id: &Id) {
        for tab in self.tabs().0 {
            if tab.extension().as_ref() == Some(id) {
                self.close_but_not_the_window(&tab.web);
            }
        }
    }

    pub fn activate(&self, web: &WebTab) {
        if let Some(index) = self.index_of(web) {
            self.change_tabs(|tabs| tabs.select(index));
            self.sync();
        }
    }

    /// Lets go of a page that is not in a tab any more.
    pub fn retire(&self, page: &WKWebView) {
        self.refuse_held(page);
        for key in OBSERVED {
            // SAFETY: `adopt` added this observer.
            unsafe { page.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
        page.removeFromSuperview();
    }

    /// An empty tab without a `url`. It is never private.
    pub fn open_url(&self, url: Option<&NSURL>, placement: Placement) -> Retained<WebTab> {
        let (page, extension) = self.make_page(url, Privacy::Normal);
        let web = self.open_tab(&page, extension, placement);
        if let Some(url) = url {
            unsafe { page.loadRequest(&NSURLRequest::requestWithURL(url)) };
        }
        web
    }

    pub fn load_in_new_page(&self, request: &NSURLRequest, placement: Placement, privacy: Privacy) {
        let (page, extension) = self.make_page(request.URL().as_deref(), privacy);
        self.open_tab(&page, extension, placement);
        unsafe { page.loadRequest(request) };
    }

    fn open_page(
        &self,
        configuration: &WKWebViewConfiguration,
        extension: Option<Id>,
        placement: Placement,
    ) -> Page {
        let bounds = self.content().bounds();
        let page = new_page(configuration, extension.as_ref(), bounds, self.mtm());
        self.open_tab(&page, extension, placement);
        page
    }

    /// The tab is as private as `page`.
    pub fn open_tab(
        &self,
        page: &Page,
        extension: Option<Id>,
        placement: Placement,
    ) -> Retained<WebTab> {
        self.adopt(page);
        let state = State::Awake(Box::new(Awake::new(page.clone(), extension)));
        let tab = self.new_tab(state, self.privacy_of(page));
        let web = tab.web.clone();
        self.change_tabs(|tabs| tabs.open(tab, placement));
        web
    }

    /// Not in the window yet.
    pub fn new_tab(&self, state: State, privacy: Privacy) -> Tab {
        let web = WebTab::new(&self.ivars().web);
        let seen = matches!(state, State::Awake(_)).then(Instant::now);
        Tab {
            web,
            privacy,
            state,
            seen,
            icon: None,
        }
    }

    /// In the tab of `page`, which gets another page when this one cannot show it.
    pub fn load_in(&self, page: &WKWebView, request: &NSURLRequest) {
        let url = request.URL();
        if !self.needs_another_page(page, url.as_deref()) {
            unsafe { page.loadRequest(request) };
            return;
        }
        let (new, extension) = self.make_page(url.as_deref(), self.privacy_of(page));
        self.adopt(&new);
        if self.replace(
            page,
            State::Awake(Box::new(Awake::new(new.clone(), extension))),
        ) {
            self.retire(page);
            unsafe { new.loadRequest(request) };
        } else {
            self.retire(&new);
        }
    }

    /// Pages that others fill in, like `about:blank`, stay where they are.
    fn needs_another_page(&self, page: &WKWebView, url: Option<&NSURL>) -> bool {
        let extension = extension_of(url);
        let scheme = url.and_then(|url| url.scheme());
        let is_web =
            scheme.is_some_and(|scheme| ["http", "https"].contains(&scheme.to_string().as_str()));
        (is_web || extension.is_some()) && extension != self.extension_of_page(page)
    }

    fn adopt(&self, page: &WKWebView) {
        self.listen_to_edits(page);
        site_icon::listen(page, self);
        if self.ivars().in_sight {
            // SAFETY: it takes a boolean and returns nothing. Only a test gets here.
            unsafe { msg_send![page, _setWindowOcclusionDetectionEnabled: false] }
        }
        // SAFETY: the browser lives as long as the app, and `retire` removes the observer.
        unsafe {
            page.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            page.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            for key in OBSERVED {
                page.addObserver_forKeyPath_options_context(
                    self,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::empty(),
                    ptr::null_mut(),
                );
            }
        }
    }

    /// The pages of an extension can do whatever it can, so the web and the other extensions only open what it offers.
    /// A private tab opens none.
    fn can_open(&self, page: &WKWebView, url: &NSURL) -> bool {
        let Some(id) = extension_of(Some(url)) else {
            return true;
        };
        if self.privacy_of(page) == Privacy::Private {
            return false;
        }
        let path = url.path().unwrap_or_default().to_string();
        let extensions = self.installed_extensions();
        self.extension_of_page(page).as_ref() == Some(&id)
            || extensions.is_some_and(|extensions| extensions.offers(&id, &path))
    }

    fn window_for(
        &self,
        opener: &WKWebView,
        configuration: &WKWebViewConfiguration,
        action: &WKNavigationAction,
    ) -> Option<Page> {
        let url = unsafe { action.request() }.URL();
        if let Some(url) = url.filter(|url| self.is_for_another_app(url)) {
            self.ask_to_leave(opener, url);
            return None;
        }
        let page = self.open_window(opener, action, || {
            self.open_page(
                configuration,
                self.extension_of_page(opener),
                Placement::Front,
            )
        })?;
        self.awake(&page, |awake| {
            awake.opener = Weak::new(opener);
            awake.is_written_by_opener = is_written_by_opener(action);
        });
        // A pop-up that its opener fills in never navigates.
        let url = self.url_of(opener);
        self.block(&page, url.as_deref());
        self.present(&page, url.as_deref());
        self.sync();
        self.focus_page();
        Some(page)
    }

    fn is_for_another_app(&self, url: &NSURL) -> bool {
        let scheme = url.scheme().unwrap_or_default();
        let is_extension = scheme.to_string() == EXTENSION_SCHEME;
        !scheme.is_empty()
            && !is_extension
            && !unsafe { WKWebView::handlesURLScheme(&scheme, self.mtm()) }
    }

    pub fn policy(
        &self,
        page: &WKWebView,
        action: &WKNavigationAction,
    ) -> WKNavigationActionPolicy {
        let request = unsafe { action.request() };
        let Some(url) = request.URL() else {
            return WKNavigationActionPolicy::Allow;
        };
        if url
            .scheme()
            .is_some_and(|own| own.to_string() == certificate::ENTER)
        {
            self.enter_anyway(page, action);
            return WKNavigationActionPolicy::Cancel;
        }
        if self.is_for_another_app(&url) {
            self.ask_to_leave(page, url);
            return WKNavigationActionPolicy::Cancel;
        }
        if !self.can_open(page, &url) {
            return WKNavigationActionPolicy::Cancel;
        }
        if unsafe { action.shouldPerformDownload() } {
            return self.download_policy();
        }
        let (keys, button, kind) = unsafe {
            (
                action.modifierFlags(),
                action.buttonNumber(),
                action.navigationType(),
            )
        };
        let new_tab = keys.contains(NSEventModifierFlags::Command) || button == MIDDLE_BUTTON;
        if kind == WKNavigationType::LinkActivated
            && !new_tab
            && keys.contains(NSEventModifierFlags::Option)
        {
            return self.download_policy();
        }
        if kind != WKNavigationType::LinkActivated || !new_tab {
            let frame = unsafe { action.targetFrame() };
            let method = request.HTTPMethod();
            let sending_form = method.is_some_and(|method| method.to_string() != "GET");
            // Without a frame a new tab opens, which asks here on its own.
            let in_main_frame = frame.map(|frame| unsafe { frame.isMainFrame() });
            if in_main_frame == Some(true) {
                if self.needs_another_page(page, Some(&url)) {
                    self.load_in(page, &request);
                    self.sync();
                    return WKNavigationActionPolicy::Cancel;
                }
                self.block(page, Some(&url));
                if self.redirect_again(page, action) {
                    return WKNavigationActionPolicy::Cancel;
                }
                self.present(page, Some(&url));
                self.awake(page, |awake| {
                    awake.sending_form = sending_form;
                    awake.form_on_its_way |= sending_form;
                    awake.request = (!sending_form).then(|| request.clone());
                });
            } else if in_main_frame == Some(false) && sending_form {
                self.awake(page, |awake| awake.secret_in_history = true);
            }
            return WKNavigationActionPolicy::Allow;
        }
        // A page can press its own links with the keys of a real click.
        let pressed = self.awake(page, |awake| awake.gesture.take(Instant::now(), CLICK));
        if pressed != Some(true) {
            return WKNavigationActionPolicy::Cancel;
        }
        let in_front = keys.contains(NSEventModifierFlags::Shift);
        self.load_in_new_page(
            &request,
            if in_front {
                Placement::Front
            } else {
                Placement::Behind
            },
            self.privacy_of(page),
        );
        self.sync();
        WKNavigationActionPolicy::Cancel
    }

    /// The page is the answer to a form, and loading it means sending the form once more.
    fn ask_to_send_again(
        &self,
        page: &WKWebView,
        action: &WKNavigationAction,
        decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
    ) {
        let question = Question {
            title: "¿Enviar el formulario otra vez?".into(),
            detail: ns_string!(
                "Esta página es la respuesta a un formulario. Para mostrarla de nuevo hay que volver a enviarlo, y eso podría repetir una compra o cualquier otra acción."
            ),
            accept: "Enviar otra vez",
            can_refuse: true,
            field: None,
        };
        let (this, asking) = (self.retain(), page.retain());
        let (action, decide) = (action.retain(), decide.copy());
        self.ask(page, question, move |answer| {
            if answer.is_some() {
                return decide.call((this.policy(&asking, &action),));
            }
            decide.call((WKNavigationActionPolicy::Cancel,));
            // After a crash there is nothing behind the question.
            let is_blank = this.awake(&asking, |awake| awake.document.is_none());
            if is_blank == Some(true)
                && let Some(url) = unsafe { action.request() }.URL()
            {
                this.show_error(&asking, &url, "El formulario no se volvió a enviar.");
            }
        });
    }

    fn page_failed(&self, page: &WKWebView, error: &NSError) {
        let is = |domain: &str, code| error.code() == code && error.domain().to_string() == domain;
        // Not failures: the load was cancelled, or a policy stopped it.
        if is("NSURLErrorDomain", NSURLErrorCancelled) || is("WebKitErrorDomain", 102) {
            return;
        }
        // The failure can arrive after the next load began. Its error page would replace that load.
        if unsafe { page.isLoading() } {
            return;
        }
        let url = error
            .userInfo()
            .objectForKey(unsafe { NSURLErrorFailingURLErrorKey });
        if let Some(url) = url.and_then(|url| url.downcast::<NSURL>().ok()) {
            let reason = error.localizedDescription().to_string();
            let Some(refused) = self.refused_certificate(error, &url) else {
                self.awake(page, |awake| awake.refused = None);
                return self.show_error(page, &url, &reason);
            };
            let (this, own) = (self.retain(), page.retain());
            self.is_strict(page, refused.host.clone(), move |is_strict| {
                let refused = (!is_strict).then(|| Box::new(refused.clone()));
                let is_there = this.awake(&own, |awake| awake.refused = refused).is_some();
                if is_there && !unsafe { own.isLoading() } {
                    this.show_error(&own, &url, &reason);
                }
            });
        }
    }

    /// Makes the window show what the pages say. Safe to call at any time.
    pub fn sync(&self) {
        let iv = self.ivars();
        self.end_private();
        let page = &self.page();
        self.follow_article(page);
        self.show(page);
        self.ask_held();
        self.show_blocked();
        self.show_private_notice(page);

        let (tabs, active) = self.tabs();
        let titles: Vec<_> = tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| Title {
                key: Retained::as_ptr(&tab.web) as usize,
                text: tab.label().to_string(),
                asleep: tab.page().is_none(),
                asks: index != active && tab.page().is_some_and(|page| self.is_asking(page)),
                private: tab.is_private(),
                mark: tab.mark(),
            })
            .collect();
        iv.window
            .setTitle(&NSString::from_str(&titles[active].text));
        iv.address.set_private(titles[active].private);
        let (groups, own) = self.groups();
        iv.strip.show(Shown {
            tabs: titles,
            own,
            groups,
            active,
        });
        if iv.address.currentEditor().is_none() {
            self.show_address();
        }
        self.show_star();

        let loading = unsafe { page.isLoading() };
        dress(
            &iv.buttons[RELOAD],
            if loading { STOP } else { RELOAD },
            None,
        );
        let site = blocker::site(self.url_of(page).as_deref());
        let (shield, site) = match self.blocking(page) {
            Status::Preparing => (SHIELD_PREPARING, None),
            Status::On => (SHIELD, site),
            Status::Off => (SHIELD_OFF, site),
        };
        dress(&iv.buttons[SHIELD], shield, site.as_deref());
        for button in &iv.buttons {
            let (.., command) = &BUTTONS[button.tag() as usize];
            button.setEnabled(self.can_run(command));
        }
        let mut frame = self.content().bounds();
        frame.origin.y = frame.size.height - PROGRESS_HEIGHT;
        frame.size = NSSize::new(
            frame.size.width * unsafe { page.estimatedProgress() },
            PROGRESS_HEIGHT,
        );
        iv.progress.setFrame(frame);
        iv.progress.setHidden(!loading);
        if iv.extensions.as_ref().is_some_and(Extensions::has_any) {
            self.tell_extensions();
        }
        if let Some(panel) = iv.site_panel.get() {
            panel.refresh();
        }
        self.refresh_switcher();
        iv.reader_panel.show(self.has_article(), self.is_reading());
        self.save_soon();
        self.watch_unused();
    }

    /// Only the page in front is in the window: the others would keep their graphics memory.
    fn show(&self, page: &Page) {
        let content = self.content();
        let view = &self.view_of(page);
        let is_here =
            |page: &Page| unsafe { page.superview() }.is_some_and(|parent| *parent == *content);
        // In full screen WebKit has the page in a window of its own.
        if is_here(view) || unsafe { page.fullscreenState() } != WKFullscreenState::NotInFullscreen
        {
            return;
        }
        self.dismiss_sheet();
        if let Some(finder) = self.used_finder() {
            finder.close();
        }
        let tabs = self.tabs().0;
        for other in tabs.iter().flat_map(Tab::views).filter(|p| is_here(p)) {
            other.removeFromSuperview();
        }
        view.setFrame(content.bounds());
        content.addSubview_positioned_relativeTo(
            view,
            NSWindowOrderingMode::Below,
            Some(&self.ivars().progress),
        );
        if unsafe { page.URL() }.is_some() {
            self.focus_page();
        } else {
            self.show_address();
            self.ivars().address.edit();
        }
    }

    fn show_address(&self) {
        let (page, address) = (self.page(), &self.ivars().address);
        address.show(&tab::text(self.url_of(&page).as_deref()).to_string());
        let is_error = self.awake(&page, |awake| awake.refused.is_some());
        address.warn(is_error != Some(true) && self.is_unsafe(&page));
    }

    fn focus_page(&self) {
        let view = self.view_of(&self.page());
        self.window().makeFirstResponder(Some(&view));
    }

    pub fn page_on_screen(&self) -> NSRect {
        let area = self.content();
        let area = area.convertRect_toView(area.bounds(), None);
        self.window().convertRectToScreen(area)
    }

    pub fn page_size(&self) -> NSSize {
        self.content().bounds().size
    }

    fn manager(&self) -> Option<Retained<Manager>> {
        self.ivars().manager.borrow().clone()
    }

    pub fn usage_window(&self) -> &RefCell<Option<Retained<UsageWindow>>> {
        &self.ivars().usage
    }

    /// Any window of Bruma but the one with the tabs, when a person is using it. WebKit has its own for its inspector.
    pub fn other_window_in_use(&self) -> Option<Retained<NSWindow>> {
        let window = NSApplication::sharedApplication(self.mtm()).keyWindow()?;
        let can_close = window.styleMask().contains(NSWindowStyleMask::Closable);
        // In full screen WebKit takes the page to a window that can close too.
        let has_page = self.page().window().is_some_and(|own| own == window);
        (can_close && !has_page && *window != *self.window()).then_some(window)
    }

    fn show_manager(&self) {
        let manager = self.manager();
        let manager = manager.unwrap_or_else(|| {
            let manager = Manager::new(self);
            self.ivars().manager.replace(Some(manager.clone()));
            manager
        });
        manager.show();
    }

    pub fn settings_window(&self) -> Option<Retained<SettingsWindow>> {
        self.ivars().settings_window.borrow().clone()
    }

    fn show_settings(&self) {
        let window = self.settings_window().unwrap_or_else(|| {
            let window = SettingsWindow::new(self);
            let own = &self.ivars().settings_window;
            own.replace(Some(window.clone()));
            window
        });
        window.show();
    }

    /// What the window with the settings shows is not true any more.
    pub fn settings_changed(&self) {
        if let Some(window) = self.settings_window() {
            window.refresh();
        }
    }

    pub fn site_data_changed(&self) {
        if let Some(window) = self.settings_window() {
            window.find_data();
        }
    }

    /// What the window with the extensions shows is not true any more.
    pub fn extensions_changed(&self) {
        if let Some(manager) = self.manager() {
            manager.refresh();
        }
    }

    /// Where the page is, and everything that sits on it.
    fn content(&self) -> &NSView {
        self.column().page_area()
    }

    /// The tab keeps the address that failed, so reloading tries it again.
    fn show_error(&self, page: &WKWebView, url: &NSURL, reason: &str) {
        let shown = url.absoluteString().unwrap_or_default().to_string();
        let can_enter = self.awake(page, |awake| awake.refused.is_some()) == Some(true);
        let html = NSString::from_str(&error_page::html(&shown, reason, can_enter));
        let request = NSURLRequest::requestWithURL(url);
        let load = unsafe { page.loadSimulatedRequest_responseHTMLString(&request, &html) };
        self.awake(page, |awake| awake.failure = Some(load));
    }
}

/// A script can write in the window that it opens, but a link lets go of it.
fn is_written_by_opener(action: &WKNavigationAction) -> bool {
    if !action.respondsToSelector(sel!(_hasOpener)) {
        return true;
    }
    // SAFETY: the method takes nothing and returns a BOOL.
    unsafe { msg_send![action, _hasOpener] }
}

fn request(address: &Address) -> Result<Retained<NSURLRequest>, &'static str> {
    let url =
        NSURL::URLWithString(&NSString::from_str(address.as_str())).ok_or("not a valid address")?;
    Ok(NSURLRequest::requestWithURL(&url))
}

fn new_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1280.0, 800.0));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: `Ivars` owns the window, so closing it must not release it.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setContentMinSize(NSSize::new(480.0, 240.0));
    window.setRestorable(false);
    window.center();
    window
}

fn new_progress(content: &NSView, mtm: MainThreadMarker) -> Retained<NSBox> {
    let bar = NSBox::new(mtm);
    bar.setBoxType(NSBoxType::Custom);
    bar.setBorderWidth(0.0);
    bar.setFillColor(&NSColor::controlAccentColor());
    content.addSubview(&bar);
    bar
}

/// `site` is the one that the button is about.
fn dress(button: &BarButton, index: usize, site: Option<&str>) {
    let (symbol, label, _) = &BUTTONS[index];
    let label = match site {
        Some(site) => NSString::from_str(&format!("{label} en {site}")),
        None => NSString::from_str(label),
    };
    if button.toolTip().as_ref() == Some(&label) {
        return;
    }
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&label),
    );
    button.dress(image.as_deref(), &label);
    button.setTag(index as NSInteger);
}

pub fn new_configuration(mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        let agent = format!("Version/{} Safari/605.1.15", safari_version());
        configuration.setApplicationNameForUserAgent(Some(&NSString::from_str(&agent)));
        let preferences = configuration.preferences();
        // `open_window` decides. WebKit would block the ones that come late without a word.
        preferences.setJavaScriptCanOpenWindowsAutomatically(true);
        preferences.setElementFullscreenEnabled(true);
        configuration
    }
}

pub fn use_proxy(store: &WKWebsiteDataStore, port: Option<u16>) {
    if let Some(port) = port {
        let proxies = NSArray::from_retained_slice(&[automation::proxy(port)]);
        // SAFETY: the property takes an array of proxy configurations.
        let _: () = unsafe { msg_send![store, setProxyConfigurations: &*proxies] };
    }
}

/// Where what a run leaves for the next one is. `None` for one that leaves nothing.
pub fn profile(config: Option<&Config>) -> Option<PathBuf> {
    config.map_or_else(|| Some(support_folder()), |config| config.profile.clone())
}

/// Where the app keeps what is not a setting.
fn support_folder() -> PathBuf {
    let support = user_folder(NSSearchPathDirectory::ApplicationSupportDirectory)
        .expect("a user has an Application Support folder");
    support.join("app.bruma.Bruma")
}

/// The sites without blocking of the first versions, which kept them somewhere else.
fn old_sites() -> Sites {
    let key = ns_string!("sitesWithoutBlocking");
    let old = NSUserDefaults::standardUserDefaults().stringArrayForKey(key);
    let names = old.iter().flatten();
    Sites::new(
        names
            .map(|name| (name.to_string(), Rule::ShowsAds))
            .collect(),
    )
}

fn user_folder(kind: NSSearchPathDirectory) -> Option<PathBuf> {
    let user = NSSearchPathDomainMask::UserDomainMask;
    NSFileManager::defaultManager()
        .URLForDirectory_inDomain_appropriateForURL_create_error(kind, user, None, true)
        .ok()?
        .to_file_path()
}

/// Sites serve their Safari version to a browser that looks like the Safari of this system.
fn safari_version() -> String {
    NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))
        .and_then(|safari| {
            safari.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
        })
        .and_then(|version| version.downcast::<NSString>().ok())
        .map_or_else(|| "26.0".into(), |version| version.to_string())
}

/// `extension` is the one that the configuration comes from.
fn new_page(
    configuration: &WKWebViewConfiguration,
    extension: Option<&Id>,
    frame: NSRect,
    mtm: MainThreadMarker,
) -> Page {
    unsafe {
        // What a page blocks depends on its site. Pop-ups come with the controller of their opener.
        let controller = WKUserContentController::new(mtm);
        sleep::watch_edits(&controller);
        if extension.is_some() {
            extensions::add_what_chrome_has(&controller);
        }
        configuration.setUserContentController(&controller);
        inspector::allow(configuration);
        floating::allow(configuration);
        let page =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, configuration);
        page.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        page.setAllowsBackForwardNavigationGestures(true);
        page.setAllowsMagnification(true);
        page.setInspectable(true);
        page
    }
}
