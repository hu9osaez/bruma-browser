//! The window: it owns the tabs, runs commands and answers to AppKit and WebKit.
//!
//! What an awake page is (title, address, whether it loads) is asked to its web view every time, never kept.
//! AppKit and WebKit call back into this object, so no borrow of `tabs` may be alive while calling them.

use std::cell::{Cell, RefCell};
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
use crate::automation::{self, Config};
use crate::blocker::{self, Blocker, Source, Status};
use crate::command::Command;
use crate::dialogs::{Question, site};
use crate::download_list::DownloadList;
use crate::downloads::Downloads;
use crate::extensions::Extensions;
use crate::find::{Finder, Step};
use crate::manager::Manager;
use crate::memory::Policy;
use crate::package::Id;
use crate::print::Printing;
use crate::reopen::Kept;
use crate::strip::{Strip, Title};
use crate::suggestions::Suggestions;
use crate::tab::{self, Asleep, Awake, Document, EXTENSION_SCHEME, Page, State, Tab, extension_of};
use crate::tabs::{Closed, Placement, Tabs};
use crate::visits::{Visit, Visits};
use crate::web_tab::{WebTab, WebWindow};
use crate::{error_page, extensions, menu, sign_in, sleep};

/// What `sync` shows, and so what has to trigger it.
const OBSERVED: [&str; 6] = [
    "title",
    "URL",
    "loading",
    "estimatedProgress",
    "canGoBack",
    "canGoForward",
];

/// Symbol, label and command of the toolbar buttons. The tag of an item is its position here.
const BUTTONS: [(&str, &str, Command); 8] = [
    ("chevron.left", "Atrás", Command::Back),
    ("chevron.right", "Adelante", Command::Forward),
    ("arrow.clockwise", "Recargar", Command::Reload),
    (
        "shield.lefthalf.filled",
        "Bloqueo de anuncios activado",
        Command::ToggleBlocking,
    ),
    ("plus", "Nueva pestaña", Command::NewTab(None)),
    // The buttons below take the place of one above.
    ("xmark", "Detener", Command::Stop),
    (
        "shield.slash",
        "Bloqueo de anuncios desactivado",
        Command::ToggleBlocking,
    ),
    (
        "shield",
        "Preparando el bloqueo de anuncios",
        Command::ToggleBlocking,
    ),
];
const RELOAD: usize = 2;
const SHIELD: usize = 3;
const PLUS: usize = 4;
const STOP: usize = 5;
const SHIELD_OFF: usize = 6;
const SHIELD_PREPARING: usize = 7;

const ZOOM_STEP: f64 = 1.1;
const PROGRESS_HEIGHT: f64 = 2.0;
/// `WKNavigationAction.buttonNumber` for the middle button.
const MIDDLE_BUTTON: NSInteger = 4;
const CRASH_LOOP: Duration = Duration::from_secs(10);
const NO_TAB: &str = "no such tab";

pub struct Ivars {
    window: Retained<NSWindow>,
    items: Vec<Retained<NSToolbarItem>>,
    address: Retained<AddressField>,
    progress: Retained<NSBox>,
    finder: Retained<Finder>,
    strip: Retained<Strip>,
    strip_holder: Retained<NSTitlebarAccessoryViewController>,
    /// Every page of the web starts from it. WebKit makes its own copy.
    configuration: Retained<WKWebViewConfiguration>,
    blocker: Rc<Blocker>,
    tabs: RefCell<Tabs<Tab>>,
    web: Retained<WebWindow>,
    /// Without them no page can have extensions.
    extensions: Option<Extensions>,
    manager: RefCell<Option<Retained<Manager>>>,
    /// The questions that wait for an answer.
    alerts: RefCell<Vec<Retained<NSAlert>>>,
    /// The last question of a page.
    page_sheet: RefCell<Weak<NSWindow>>,
    last_crash: Cell<Option<(*const WKWebView, Instant)>>,
    kept: Kept,
    printing: Printing,
    visits: Visits,
    suggestions: Suggestions,
    downloads: Retained<Downloads>,
    download_list: Retained<DownloadList>,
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
            // The keys that close a tab close the window with the extensions or the history when it is the one in use.
            match self.other_window_in_use() {
                Some(window) if *command == Command::CloseActiveTab => window.close(),
                _ => self.run_from_window(command.clone()),
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            menu::command(item.tag()).is_none_or(|command| {
                if *command == Command::ToggleBlocking {
                    let on = self.blocking(&self.page()) == Status::On;
                    item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
                }
                self.can_run(command)
            })
        }

        #[unsafe(method(runToolbarItem:))]
        fn run_toolbar_item(&self, item: &NSToolbarItem) {
            let (.., command) = &BUTTONS[item.tag() as usize];
            self.run_from_window(command.clone());
        }

        #[unsafe(method(pressExtension:))]
        fn press_extension_button(&self, item: &NSToolbarItem) {
            if let Some(id) = Id::parse(&item.itemIdentifier().to_string()) {
                self.run_from_window(Command::PressExtension(id));
            }
        }

        #[unsafe(method(selectTab:))]
        fn select_tab(&self, button: &NSButton) {
            self.run_from_window(Command::SelectTab(button.tag() as usize));
        }

        #[unsafe(method(closeTab:))]
        fn close_tab(&self, button: &NSButton) {
            self.run_from_window(Command::CloseTab(button.tag() as usize));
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
                self.downloads().save(&name.to_string(), bytes, unsafe { page.URL() });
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
        }
    }

    unsafe impl NSWindowDelegate for Browser {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.close_suggestions();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.close_suggestions();
        }

        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _window: &NSWindow) -> bool {
            self.close_when_allowed(|this| this.window().close());
            false
        }
    }

    unsafe impl NSToolbarDelegate for Browser {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn toolbar_item(&self, _toolbar: &NSToolbar, identifier: &NSString, _inserted: bool) -> Option<Retained<NSToolbarItem>> {
            self.items().into_iter().find(|item| *item.itemIdentifier() == *identifier)
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(&self, toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.toolbarDefaultItemIdentifiers(toolbar)
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn toolbar_items(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.items().iter().map(|item| item.itemIdentifier()).collect()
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
        fn decide_response_policy(&self, _page: &WKWebView, response: &WKNavigationResponse, decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            decide.call((self.response_policy(response),));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn link_became_download(&self, page: &WKWebView, _action: &WKNavigationAction, download: &WKDownload) {
            self.page_downloads(page, download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn answer_became_download(&self, page: &WKWebView, _response: &WKNavigationResponse, download: &WKDownload) {
            self.page_downloads(page, download);
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn page_arrived(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
            let url = unsafe { page.URL() };
            let written_by_another = tab::is_written_by_another(url.as_deref());
            let has_password = tab::has_password(url.as_deref());
            self.awake(page, |awake| {
                awake.secret_in_history |= mem::take(&mut awake.form_on_its_way) || has_password;
                let can_return = !awake.sending_form && !written_by_another;
                awake.downloads.leave();
                let failure = awake.failure.take();
                let is_error = failure.is_some_and(|failure| navigation.is_some_and(|n| ptr::eq(n, &*failure)));
                awake.document = Some(Document { can_return, is_error, edited: Vec::new() });
            });
            self.count_visit(page);
        }

        /// The usual answer to a login sends the browser somewhere else, and then the form is not in the history.
        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn page_redirected(&self, page: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.awake(page, |awake| awake.form_on_its_way &= awake.sending_form);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn load_failed(&self, page: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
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

    unsafe impl WKUIDelegate for Browser {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_page(&self, opener: &WKWebView, configuration: &WKWebViewConfiguration, _action: &WKNavigationAction, _features: &WKWindowFeatures) -> Option<Page> {
            let page = self.open_page(configuration, self.extension_of_page(opener), Placement::Front);
            // A pop-up that its opener fills in never navigates.
            self.ivars().blocker.apply(&page, unsafe { opener.URL() }.as_deref());
            self.sync();
            self.focus_page();
            Some(page)
        }

        #[unsafe(method(webViewDidClose:))]
        fn page_closed(&self, page: &WKWebView) {
            let index = self.tabs().0.iter().position(|tab| tab.page().is_some_and(|p| **p == *page));
            if index.is_some_and(|index| self.close(index).is_ok()) {
                self.sync();
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, page: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            let title = format!("{} dice:", site(frame));
            let question = Question { title, detail: message, accept: "Aceptar", can_refuse: false, field: None };
            self.ask(page, question, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, page: &WKWebView, message: &NSString, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            let title = format!("{} pregunta:", site(frame));
            let question = Question { title, detail: message, accept: "Aceptar", can_refuse: true, field: None };
            self.ask(page, question, move |answer| done.call((answer.is_some().into(),)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(&self, page: &WKWebView, message: &NSString, text: Option<&NSString>, frame: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSString)>) {
            let done = done.copy();
            let title = format!("{} pregunta:", site(frame));
            let field = Some(text.unwrap_or(ns_string!("")));
            let question = Question { title, detail: message, accept: "Aceptar", can_refuse: true, field };
            self.ask(page, question, move |answer| {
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
        /// `unsent.js` sends it when something is edited for the first time in a document.
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn frame_edited(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let (page, frame) = unsafe { (message.webView(), message.frameInfo()) };
            if let Some(page) = page {
                self.awake(&page, |awake| awake.document.as_mut().map(|document| document.edited.push(frame)));
            }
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
        let configuration = new_configuration(config.as_ref(), mtm);
        let web = WebWindow::new(mtm);
        let folder = match &config {
            Some(config) => config.extensions.clone(),
            None => Some(support_folder().join("extensions")),
        };
        let extensions = folder.map(|folder| {
            // Unlike the pages of an automated run, extensions keep their data. Such a run has a home of its own.
            let store = unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
            use_proxy(&store, config.as_ref());
            Extensions::new(folder, &web, &configuration, &store, ephemeral)
        });
        let profile = profile(config.as_ref());
        let policy = config.as_ref().and_then(|config| config.memory);
        let downloads = match &config {
            Some(_) => profile.as_ref().map(|profile| profile.join("Downloads")),
            None => user_folder(NSSearchPathDirectory::DownloadsDirectory),
        };
        let blocker = match config {
            Some(config) => Blocker::new(config.blocking, None, mtm),
            None => {
                let defaults = NSUserDefaults::standardUserDefaults();
                Blocker::new(
                    Some(Source::standard(&support_folder())),
                    Some(defaults),
                    mtm,
                )
            }
        };
        let window = new_window(mtm);
        let content = window.contentView().expect("a window has a content view");
        let progress = new_progress(&content, mtm);
        let finder = Finder::new(&content);
        let address = AddressField::new(mtm);
        let strip = Strip::new(mtm);
        let strip_holder = NSTitlebarAccessoryViewController::new(mtm);
        strip_holder.setView(&strip);
        strip_holder.setLayoutAttribute(NSLayoutAttribute::Bottom);

        let this = Self::alloc(mtm).set_ivars(Ivars {
            items: toolbar_items(&address.capsule(), mtm),
            window,
            address,
            progress,
            finder,
            strip,
            strip_holder,
            configuration,
            blocker,
            tabs: RefCell::new(Tabs::new(Tab {
                web: WebTab::new(&web),
                state: State::Asleep(Asleep::at(None)),
            })),
            web,
            extensions,
            manager: RefCell::default(),
            alerts: RefCell::default(),
            page_sheet: RefCell::default(),
            printing: Printing::default(),
            last_crash: Cell::new(None),
            kept: Kept::default(),
            visits: Visits::open(profile.as_deref()),
            suggestions: Suggestions::default(),
            downloads: Downloads::new(downloads, mtm),
            download_list: DownloadList::new(mtm),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.connect(app);
        this.ivars().download_list.connect_browser(&this, ephemeral);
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
        this.focus_page();
        let browser = this.clone();
        this.ivars()
            .blocker
            .keep_updated(move || browser.blocking_changed());
        this.save_memory(policy.unwrap_or(Policy::STANDARD));
        this
    }

    fn connect(&self, app: &NSApplication) {
        let iv = self.ivars();
        iv.web.connect(self);
        iv.downloads.connect(self);
        menu::install(app, self);
        app.setDelegate(Some(ProtocolObject::from_ref(self)));
        self.show_visits_in_menu(app);
        for item in &iv.items {
            // SAFETY: `Browser` implements the action.
            unsafe {
                item.setTarget(Some(self));
                item.setAction(Some(sel!(runToolbarItem:)));
            }
        }
        // SAFETY: the browser outlives its window, which does not retain it.
        unsafe { iv.address.setDelegate(Some(ProtocolObject::from_ref(self))) };
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        let toolbar =
            NSToolbar::initWithIdentifier(NSToolbar::alloc(self.mtm()), ns_string!("main"));
        toolbar.setDelegate(Some(ProtocolObject::from_ref(self)));
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        iv.window.setToolbar(Some(&toolbar));
        iv.window
            .addTitlebarAccessoryViewController(&iv.strip_holder);
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn installed_extensions(&self) -> Option<&Extensions> {
        self.ivars().extensions.as_ref()
    }

    pub fn alerts(&self) -> &RefCell<Vec<Retained<NSAlert>>> {
        &self.ivars().alerts
    }

    pub fn page_sheet(&self) -> &RefCell<Weak<NSWindow>> {
        &self.ivars().page_sheet
    }

    pub fn printing(&self) -> &Printing {
        &self.ivars().printing
    }

    pub fn finder(&self) -> &Finder {
        &self.ivars().finder
    }

    pub fn kept(&self) -> &Kept {
        &self.ivars().kept
    }

    pub fn visits(&self) -> &Visits {
        &self.ivars().visits
    }

    pub fn suggestions(&self) -> &Suggestions {
        &self.ivars().suggestions
    }

    pub fn address_field(&self) -> &AddressField {
        &self.ivars().address
    }

    pub fn downloads(&self) -> &Downloads {
        &self.ivars().downloads
    }

    pub fn download_list(&self) -> &DownloadList {
        &self.ivars().download_list
    }

    /// Of the toolbar, with the ones of the extensions and the downloads before the last.
    fn items(&self) -> Vec<Retained<NSToolbarItem>> {
        let mut items = self.ivars().items.clone();
        let extensions = self.installed_extensions().map(Extensions::items);
        let end = items.len() - 1;
        let downloads = self.download_list().button();
        items.splice(
            end..end,
            extensions.unwrap_or_default().into_iter().chain(downloads),
        );
        items
    }

    /// The only one that is always the last.
    pub fn last_button(&self) -> Retained<NSToolbarItem> {
        let last = self.ivars().items.last();
        last.expect("a toolbar has items").clone()
    }

    /// Makes the toolbar have what `items` says. AppKit asks for each new one by its name.
    pub fn place_buttons(&self) {
        let Some(toolbar) = self.window().toolbar() else {
            return;
        };
        let wanted = self.items();
        for (index, item) in toolbar.items().to_vec().iter().enumerate().rev() {
            if !wanted.contains(item) {
                toolbar.removeItemAtIndex(index as NSInteger);
            }
        }
        for (index, item) in wanted.iter().enumerate() {
            if !toolbar.items().containsObject(item) {
                let name = item.itemIdentifier();
                toolbar.insertItemWithItemIdentifier_atIndex(&name, index as NSInteger);
            }
        }
    }

    /// All the tabs as they are now, and the position of the one in front.
    pub fn tabs(&self) -> (Vec<Tab>, usize) {
        let tabs = self.ivars().tabs.borrow();
        (tabs.pages().to_vec(), tabs.active_index())
    }

    pub fn front_tab(&self) -> Retained<WebTab> {
        self.ivars().tabs.borrow().active().web.clone()
    }

    pub fn index_of(&self, web: &WebTab) -> Option<usize> {
        let tabs = self.ivars().tabs.borrow();
        tabs.pages().iter().position(|tab| *tab.web == *web)
    }

    /// `None` when it is closed.
    pub fn tab(&self, web: &WebTab) -> Option<Tab> {
        let index = self.index_of(web)?;
        self.ivars().tabs.borrow().pages().get(index).cloned()
    }

    /// The page in front, which wakes up if it was asleep.
    pub fn page(&self) -> Page {
        let front = self.ivars().tabs.borrow().active_index();
        self.wake(front)
    }

    /// The page of a tab that exists.
    pub fn wake(&self, index: usize) -> Page {
        let asleep = match &self.ivars().tabs.borrow().pages()[index].state {
            State::Awake(awake) => return awake.page.clone(),
            State::Asleep(asleep) => asleep.clone(),
        };
        let (page, extension) = self.make_page(asleep.url.as_deref());
        // Nobody may see it half restored, so it comes before `adopt`.
        asleep.restore(&page);
        self.adopt(&page);
        let mut awake = Awake::new(page.clone(), extension);
        awake.secret_in_history = asleep.secret_in_history;
        awake.visit = Visit::before(&asleep);
        self.change_tabs(|tabs| tabs.pages_mut()[index].state = State::Awake(awake));
        page
    }

    /// A page that can load `url`: the ones of an extension only work with its own configuration.
    fn make_page(&self, url: Option<&NSURL>) -> (Page, Option<Id>) {
        let own = extension_of(url).and_then(|id| {
            let configuration = self.installed_extensions()?.configuration(&id)?;
            Some((configuration, id))
        });
        let (configuration, extension) = match own {
            Some((configuration, id)) => (configuration, Some(id)),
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
        if let State::Awake(awake) = &mut tabs.active_mut().state {
            awake.used = Instant::now();
        }
        change(&mut tabs)
    }

    /// Changes what is known of a page. `None` when it is not in a tab any more.
    pub fn awake<T>(&self, page: &WKWebView, change: impl FnOnce(&mut Awake) -> T) -> Option<T> {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let mut awake = tabs
            .pages_mut()
            .iter_mut()
            .filter_map(|tab| match &mut tab.state {
                State::Awake(awake) => Some(awake),
                State::Asleep(_) => None,
            });
        awake.find(|awake| ptr::eq(&*awake.page, page)).map(change)
    }

    /// Changes what the tab of `page` holds. Returns false when there is none.
    pub fn replace(&self, page: &WKWebView, state: State) -> bool {
        // Outlives the borrow, because letting a page go calls WebKit.
        let _old = {
            let mut tabs = self.ivars().tabs.borrow_mut();
            let place = tabs
                .pages_mut()
                .iter_mut()
                .find(|tab| tab.page().is_some_and(|p| ptr::eq(&**p, page)));
            match place {
                Some(place) => mem::replace(&mut place.state, state),
                None => return false,
            }
        };
        true
    }

    pub fn address_text(&self) -> String {
        self.ivars().address.stringValue().to_string()
    }

    pub fn blocking(&self, page: &WKWebView) -> Status {
        self.ivars()
            .blocker
            .status(unsafe { page.URL() }.as_deref())
    }

    /// Pages keep what they already loaded. The ones asleep get their rules when they load again.
    fn blocking_changed(&self) {
        for page in self.tabs().0.iter().filter_map(Tab::page) {
            self.ivars()
                .blocker
                .apply(page, unsafe { page.URL() }.as_deref());
        }
        self.sync();
    }

    pub fn run_from_window(&self, command: Command) {
        // An error is a tab that is not there or an address nobody can load. A person sees that nothing happened.
        if self.run(command).is_err() {
            NSBeep();
        }
    }

    fn can_run(&self, command: &Command) -> bool {
        let page = self.page();
        unsafe {
            match command {
                Command::Back => page.canGoBack(),
                Command::Forward => page.canGoForward(),
                Command::Reload => page.URL().is_some(),
                Command::Stop => page.isLoading(),
                Command::Find | Command::FindNext | Command::FindPrevious | Command::Print => {
                    page.URL().is_some()
                }
                Command::ReopenTab => self.can_reopen(),
                Command::SavePage => self.can_save_page(),
                Command::ToggleBlocking => self.ivars().blocker.can_toggle(page.URL().as_deref()),
                _ => true,
            }
        }
    }

    pub fn run(&self, command: Command) -> Result<(), &'static str> {
        self.dismiss_sheet();
        self.close_suggestions();
        let page = self.page();
        self.person_acted();
        let select = |index| {
            let exists = self.change_tabs(|tabs| tabs.select(index));
            exists.then_some(()).ok_or(NO_TAB)
        };
        match command {
            Command::NewTab(None) => drop(self.open_url(None, Placement::Front)),
            Command::NewTab(Some(address)) => {
                let request = request(&address)?;
                self.load_in_new_page(&request, Placement::Front)
            }
            Command::CloseTab(index) => self.close(index)?,
            Command::CloseActiveTab => self.close(self.tabs().1)?,
            Command::ReopenTab => self.reopen_tab()?,
            Command::SelectTab(index) => select(index)?,
            Command::SelectLastTab => select(self.tabs().0.len() - 1)?,
            Command::NextTab => self.change_tabs(Tabs::select_next),
            Command::PreviousTab => self.change_tabs(Tabs::select_previous),
            Command::Go(address) => {
                let request = request(&address)?;
                unsafe { page.loadRequest(&request) };
                self.focus_page();
            }
            Command::EditAddress => self.ivars().address.edit(),
            Command::Back => drop(unsafe { page.goBack() }),
            Command::Forward => drop(unsafe { page.goForward() }),
            Command::Reload => drop(unsafe { page.reload() }),
            Command::Stop => unsafe { page.stopLoading() },
            Command::ToggleBlocking => {
                if !self.can_run(&command) {
                    return Err("no site to block, or no lists yet");
                }
                self.ivars()
                    .blocker
                    .toggle(unsafe { page.URL() }.as_deref());
                self.blocking_changed();
                unsafe { page.reload() };
            }
            Command::Print => self.print(&page),
            Command::Find => self.open_finder()?,
            Command::FindNext => self.find(Step::Next)?,
            Command::FindPrevious => self.find(Step::Previous)?,
            Command::ZoomIn => zoom(&page, ZOOM_STEP),
            Command::ZoomOut => zoom(&page, 1.0 / ZOOM_STEP),
            Command::ActualSize => unsafe { page.setPageZoom(1.0) },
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
            Command::ShowDownloads => self.download_list().toggle(),
            Command::CancelDownload(id) => self.downloads().cancel(id)?,
            Command::ResumeDownload(id) => self.downloads().resume(id, &page)?,
            Command::OpenDownload(id) => self.open_download(id)?,
            Command::RevealDownload(id) => self.reveal_download(id)?,
            Command::ClearDownloads => self.downloads().clear(),
        }
        self.sync();
        Ok(())
    }

    fn open_finder(&self) -> Result<(), &'static str> {
        if !self.can_run(&Command::Find) {
            return Err("no page to look in");
        }
        self.finder().open(&self.page());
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
        let closed = self.change_tabs(|tabs| tabs.close(index)).ok_or(NO_TAB)?;
        match closed {
            Closed::Window => self.close_when_allowed(|this| {
                this.end_session();
                this.window().close();
            }),
            Closed::Page(tab) => {
                self.keep_closed(&tab);
                if let State::Awake(awake) = &tab.state {
                    self.retire(&awake.page);
                }
            }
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
            self.open_url(None, Placement::Front);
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
        for key in OBSERVED {
            // SAFETY: `adopt` added this observer.
            unsafe { page.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
        page.removeFromSuperview();
    }

    /// An empty tab without a `url`.
    pub fn open_url(&self, url: Option<&NSURL>, placement: Placement) -> Retained<WebTab> {
        let (page, extension) = self.make_page(url);
        let web = self.open_tab(&page, extension, placement);
        if let Some(url) = url {
            unsafe { page.loadRequest(&NSURLRequest::requestWithURL(url)) };
        }
        web
    }

    fn load_in_new_page(&self, request: &NSURLRequest, placement: Placement) {
        let (page, extension) = self.make_page(request.URL().as_deref());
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

    fn open_tab(
        &self,
        page: &Page,
        extension: Option<Id>,
        placement: Placement,
    ) -> Retained<WebTab> {
        self.adopt(page);
        let tab = self.new_tab(State::Awake(Awake::new(page.clone(), extension)));
        let web = tab.web.clone();
        self.change_tabs(|tabs| tabs.open(tab, placement));
        web
    }

    /// Not in the window yet.
    pub fn new_tab(&self, state: State) -> Tab {
        let web = WebTab::new(&self.ivars().web);
        Tab { web, state }
    }

    /// In the tab of `page`, which gets another page when this one cannot show it.
    pub fn load_in(&self, page: &WKWebView, request: &NSURLRequest) {
        let url = request.URL();
        if !self.needs_another_page(page, url.as_deref()) {
            unsafe { page.loadRequest(request) };
            return;
        }
        let (new, extension) = self.make_page(url.as_deref());
        self.adopt(&new);
        if self.replace(page, State::Awake(Awake::new(new.clone(), extension))) {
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
    fn can_open(&self, page: &WKWebView, url: &NSURL) -> bool {
        let Some(id) = extension_of(Some(url)) else {
            return true;
        };
        let path = url.path().unwrap_or_default().to_string();
        let extensions = self.installed_extensions();
        self.extension_of_page(page).as_ref() == Some(&id)
            || extensions.is_some_and(|extensions| extensions.offers(&id, &path))
    }

    fn policy(&self, page: &WKWebView, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let request = unsafe { action.request() };
        let Some(url) = request.URL() else {
            return WKNavigationActionPolicy::Allow;
        };
        let scheme = url.scheme().unwrap_or_default();
        let is_extension = scheme.to_string() == EXTENSION_SCHEME;
        if !is_extension && !unsafe { WKWebView::handlesURLScheme(&scheme, self.mtm()) } {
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
                self.ivars().blocker.apply(page, Some(&url));
                self.awake(page, |awake| {
                    awake.sending_form = sending_form;
                    awake.form_on_its_way |= sending_form;
                });
            } else if in_main_frame == Some(false) && sending_form {
                self.awake(page, |awake| awake.secret_in_history = true);
            }
            return WKNavigationActionPolicy::Allow;
        }
        let in_front = keys.contains(NSEventModifierFlags::Shift);
        self.load_in_new_page(
            &request,
            if in_front {
                Placement::Front
            } else {
                Placement::Behind
            },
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
            self.show_error(page, &url, &error.localizedDescription().to_string());
        }
    }

    /// Makes the window show what the pages say. Safe to call at any time.
    pub fn sync(&self) {
        let iv = self.ivars();
        let page = &self.page();
        self.show(page);

        let (tabs, active) = self.tabs();
        let titles: Vec<_> = tabs
            .iter()
            .map(|tab| Title {
                text: tab.label(),
                asleep: tab.page().is_none(),
            })
            .collect();
        iv.window.setTitle(&titles[active].text);
        iv.strip.show(&titles, active, self);
        iv.strip_holder.setHidden(tabs.len() == 1);
        if iv.address.currentEditor().is_none() {
            self.show_address();
        }

        let loading = unsafe { page.isLoading() };
        dress(&iv.items[RELOAD], if loading { STOP } else { RELOAD }, None);
        let site = blocker::site(unsafe { page.URL() }.as_deref());
        let (shield, site) = match self.blocking(page) {
            Status::Preparing => (SHIELD_PREPARING, None),
            Status::On => (SHIELD, site),
            Status::Off => (SHIELD_OFF, site),
        };
        dress(&iv.items[SHIELD], shield, site.as_deref());
        for item in &iv.items {
            if let Some((.., command)) = BUTTONS.get(item.tag() as usize) {
                item.setEnabled(self.can_run(command));
            }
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
        self.save_soon();
    }

    /// Only the page in front is in the window: the others would keep their graphics memory.
    fn show(&self, page: &Page) {
        let content = self.content();
        let is_here =
            |page: &Page| unsafe { page.superview() }.is_some_and(|parent| parent == content);
        // In full screen WebKit has the page in a window of its own.
        if is_here(page) || unsafe { page.fullscreenState() } != WKFullscreenState::NotInFullscreen
        {
            return;
        }
        self.dismiss_sheet();
        self.finder().close();
        let tabs = self.tabs().0;
        for other in tabs.iter().filter_map(Tab::page).filter(|p| is_here(p)) {
            other.removeFromSuperview();
        }
        page.setFrame(self.finder().page_area());
        content.addSubview_positioned_relativeTo(
            page,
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
        self.ivars().address.setStringValue(&tab::url(&self.page()));
    }

    fn focus_page(&self) {
        self.window().makeFirstResponder(Some(&self.page()));
    }

    pub fn page_size(&self) -> NSSize {
        self.content().bounds().size
    }

    fn manager(&self) -> Option<Retained<Manager>> {
        self.ivars().manager.borrow().clone()
    }

    /// The window with the extensions or the one with the history, when a person is using it.
    pub fn other_window_in_use(&self) -> Option<Retained<NSWindow>> {
        let manager = self.manager().map(|manager| manager.window().retain());
        let mut others = manager.into_iter().chain(self.history_window());
        others.find(|window| window.isKeyWindow())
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

    /// What the window with the extensions shows is not true any more.
    pub fn extensions_changed(&self) {
        if let Some(manager) = self.manager() {
            manager.refresh();
        }
    }

    fn content(&self) -> Retained<NSView> {
        self.window()
            .contentView()
            .expect("a window has a content view")
    }

    /// The tab keeps the address that failed, so reloading tries it again.
    fn show_error(&self, page: &WKWebView, url: &NSURL, reason: &str) {
        let shown = url.absoluteString().unwrap_or_default().to_string();
        let html = NSString::from_str(&error_page::html(&shown, reason));
        let request = NSURLRequest::requestWithURL(url);
        let load = unsafe { page.loadSimulatedRequest_responseHTMLString(&request, &html) };
        self.awake(page, |awake| awake.failure = Some(load));
    }
}

fn zoom(page: &WKWebView, factor: f64) {
    unsafe { page.setPageZoom((page.pageZoom() * factor).clamp(0.3, 5.0)) };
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
    window.setToolbarStyle(NSWindowToolbarStyle::Unified);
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

/// In toolbar order. All but the address have a tag for `BUTTONS`.
fn toolbar_items(address: &NSView, mtm: MainThreadMarker) -> Vec<Retained<NSToolbarItem>> {
    let new = |name: &str| {
        NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), &NSString::from_str(name))
    };
    let button = |index: usize| {
        let item = new(BUTTONS[index].0);
        item.setBordered(true);
        item.setAutovalidates(false);
        dress(&item, index, None);
        item
    };
    let field = new("address");
    field.setTag(-1);
    field.setLabel(ns_string!("Dirección"));
    field.setView(Some(address));
    vec![
        button(0),
        button(1),
        button(RELOAD),
        button(SHIELD),
        field,
        button(PLUS),
    ]
}

/// `site` is the one that the button is about.
fn dress(item: &NSToolbarItem, index: usize, site: Option<&str>) {
    let (symbol, label, _) = &BUTTONS[index];
    let label = match site {
        Some(site) => NSString::from_str(&format!("{label} en {site}")),
        None => NSString::from_str(label),
    };
    if item.label() == label {
        return;
    }
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&label),
    );
    item.setImage(image.as_deref());
    item.setLabel(&label);
    item.setToolTip(Some(&label));
    item.setTag(index as NSInteger);
}

fn new_configuration(
    config: Option<&Config>,
    mtm: MainThreadMarker,
) -> Retained<WKWebViewConfiguration> {
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        if config.is_some() {
            let store = WKWebsiteDataStore::nonPersistentDataStore(mtm);
            use_proxy(&store, config);
            configuration.setWebsiteDataStore(&store);
        }
        let agent = format!("Version/{} Safari/605.1.15", safari_version());
        configuration.setApplicationNameForUserAgent(Some(&NSString::from_str(&agent)));
        let preferences = configuration.preferences();
        preferences.setJavaScriptCanOpenWindowsAutomatically(false);
        preferences.setElementFullscreenEnabled(true);
        configuration
    }
}

fn use_proxy(store: &WKWebsiteDataStore, config: Option<&Config>) {
    if let Some(port) = config.and_then(|config| config.proxy) {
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
