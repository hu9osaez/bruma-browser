//! The window: it owns the tabs, runs commands and answers to AppKit and WebKit.
//!
//! What an awake page is (title, address, whether it loads) is asked to its web view every time, never kept.
//! AppKit and WebKit call back into this object, so no borrow of `tabs` may be alive while calling them.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::DynBlock;
use objc2::rc::Retained;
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
use crate::memory::Policy;
use crate::strip::{Strip, Title};
use crate::tab::{self, Awake, Document, Page, Tab};
use crate::tabs::{Closed, Placement, Tabs};
use crate::{error_page, menu, sleep};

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
    strip: Retained<Strip>,
    strip_holder: Retained<NSTitlebarAccessoryViewController>,
    /// Every page starts from it. WebKit makes its own copy.
    configuration: Retained<WKWebViewConfiguration>,
    blocker: Rc<Blocker>,
    tabs: RefCell<Tabs<Tab>>,
    last_crash: Cell<Option<(*const WKWebView, Instant)>>,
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
            if let Some(command) = menu::command(item.tag()) {
                self.run_from_window(command.clone());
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

        #[unsafe(method(selectTab:))]
        fn select_tab(&self, button: &NSButton) {
            self.run_from_window(Command::SelectTab(button.tag() as usize));
        }

        #[unsafe(method(closeTab:))]
        fn close_tab(&self, button: &NSButton) {
            self.run_from_window(Command::CloseTab(button.tag() as usize));
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn page_changed(&self, _key: *mut NSString, _page: *mut AnyObject, _change: *mut AnyObject, _context: *mut c_void) {
            self.sync();
        }
    }

    unsafe impl NSWindowDelegate for Browser {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }
    }

    unsafe impl NSToolbarDelegate for Browser {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn toolbar_item(&self, _toolbar: &NSToolbar, identifier: &NSString, _inserted: bool) -> Option<Retained<NSToolbarItem>> {
            self.ivars().items.iter().find(|item| *item.itemIdentifier() == *identifier).cloned()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(&self, toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.toolbarDefaultItemIdentifiers(toolbar)
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn toolbar_items(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.ivars().items.iter().map(|item| item.itemIdentifier()).collect()
        }
    }

    unsafe impl NSControlTextEditingDelegate for Browser {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn address_key(&self, _control: &NSControl, editor: &NSTextView, action: Sel) -> bool {
            if action == sel!(insertNewline:) {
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

        #[unsafe(method(controlTextDidEndEditing:))]
        fn address_left(&self, _notification: &NSNotification) {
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

        #[unsafe(method(webView:didCommitNavigation:))]
        fn page_arrived(&self, page: &WKWebView, _navigation: Option<&WKNavigation>) {
            let written_by_another = tab::is_written_by_another(page);
            self.awake(page, |awake| {
                let can_return = !awake.sending_form && !written_by_another;
                awake.document = Some(Document { can_return, edited: Vec::new() });
            });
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
                    show_error(page, &url, "La página dejó de funcionar.");
                }
            } else {
                unsafe { page.reload() };
            }
        }
    }

    unsafe impl WKUIDelegate for Browser {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_page(&self, opener: &WKWebView, configuration: &WKWebViewConfiguration, _action: &WKNavigationAction, _features: &WKWindowFeatures) -> Option<Page> {
            let page = self.open_page(configuration, Placement::Front);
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
    /// Opens the window with a tab per address, or an empty one. With a `config` it leaves nothing on disk and never sees what other runs left.
    pub fn open(
        app: &NSApplication,
        addresses: impl IntoIterator<Item = Address>,
        config: Option<Config>,
    ) -> Retained<Self> {
        let mtm = app.mtm();
        let ephemeral = config.is_some();
        let configuration = new_configuration(config.as_ref(), mtm);
        let policy = config.as_ref().and_then(|config| config.memory);
        let blocker = match config {
            Some(config) => Blocker::new(config.blocking, None, mtm),
            None => {
                let defaults = NSUserDefaults::standardUserDefaults();
                Blocker::new(Some(Source::standard()), Some(defaults), mtm)
            }
        };
        let window = new_window(mtm);
        let content = window.contentView().expect("a window has a content view");
        let progress = new_progress(&content, mtm);
        let address = AddressField::new(mtm);
        let strip = Strip::new(mtm);
        let strip_holder = NSTitlebarAccessoryViewController::new(mtm);
        strip_holder.setView(&strip);
        strip_holder.setLayoutAttribute(NSLayoutAttribute::Bottom);
        let first = new_page(&configuration, content.bounds(), mtm);

        let this = Self::alloc(mtm).set_ivars(Ivars {
            items: toolbar_items(&address.capsule(), mtm),
            window,
            address,
            progress,
            strip,
            strip_holder,
            configuration,
            blocker,
            tabs: RefCell::new(Tabs::new(Tab::awake(first.clone()))),
            last_crash: Cell::new(None),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.connect(app);
        this.adopt(&first);

        let mut requests = addresses.into_iter().filter_map(|a| request(&a).ok());
        if let Some(request) = requests.next() {
            unsafe { first.loadRequest(&request) };
        }
        // Each one goes right after the first, so the last has to go in first.
        for request in requests.collect::<Vec<_>>().iter().rev() {
            this.load_in_new_page(request, Placement::Behind);
        }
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
        menu::install(app, self);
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

    /// All the tabs as they are now, and the position of the one in front.
    pub fn tabs(&self) -> (Vec<Tab>, usize) {
        let tabs = self.ivars().tabs.borrow();
        (tabs.pages().to_vec(), tabs.active_index())
    }

    /// The page in front, which wakes up if it was asleep.
    pub fn page(&self) -> Page {
        let asleep = match self.ivars().tabs.borrow().active() {
            Tab::Awake(awake) => return awake.page.clone(),
            Tab::Asleep(asleep) => asleep.clone(),
        };
        let page = new_page(
            &self.ivars().configuration,
            self.content().bounds(),
            self.mtm(),
        );
        // Nobody may see it half restored, so it comes before `adopt`.
        asleep.restore(&page);
        self.adopt(&page);
        self.change_tabs(|tabs| *tabs.active_mut() = Tab::awake(page.clone()));
        page
    }

    /// Every change of order or of the tab in front goes through here: the one in front was in use until now.
    fn change_tabs<T>(&self, change: impl FnOnce(&mut Tabs<Tab>) -> T) -> T {
        let mut tabs = self.ivars().tabs.borrow_mut();
        if let Tab::Awake(awake) = tabs.active_mut() {
            awake.used = Instant::now();
        }
        change(&mut tabs)
    }

    /// Changes what is known of a page. `None` when it is not in a tab any more.
    pub fn awake<T>(&self, page: &WKWebView, change: impl FnOnce(&mut Awake) -> T) -> Option<T> {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let mut awake = tabs.pages_mut().iter_mut().filter_map(|tab| match tab {
            Tab::Awake(awake) => Some(awake),
            Tab::Asleep(_) => None,
        });
        awake.find(|awake| ptr::eq(&*awake.page, page)).map(change)
    }

    /// Puts `tab` in the place of the tab of `page`. Returns false when there is none.
    pub fn replace(&self, page: &WKWebView, tab: Tab) -> bool {
        // Outlives the borrow, because letting a page go calls WebKit.
        let _old = {
            let mut tabs = self.ivars().tabs.borrow_mut();
            let place = tabs
                .pages_mut()
                .iter_mut()
                .find(|tab| tab.page().is_some_and(|p| ptr::eq(&**p, page)));
            match place {
                Some(place) => mem::replace(place, tab),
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

    fn run_from_window(&self, command: Command) {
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
                Command::ToggleBlocking => self.ivars().blocker.can_toggle(page.URL().as_deref()),
                _ => true,
            }
        }
    }

    pub fn run(&self, command: Command) -> Result<(), &'static str> {
        self.dismiss_sheet();
        let page = self.page();
        let select = |index| {
            let exists = self.change_tabs(|tabs| tabs.select(index));
            exists.then_some(()).ok_or(NO_TAB)
        };
        match command {
            Command::NewTab(None) => {
                drop(self.open_page(&self.ivars().configuration, Placement::Front))
            }
            Command::NewTab(Some(address)) => {
                let request = request(&address)?;
                self.load_in_new_page(&request, Placement::Front)
            }
            Command::CloseTab(index) => self.close(index)?,
            Command::CloseActiveTab => self.close(self.tabs().1)?,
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
            Command::ZoomIn => zoom(&page, ZOOM_STEP),
            Command::ZoomOut => zoom(&page, 1.0 / ZOOM_STEP),
            Command::ActualSize => unsafe { page.setPageZoom(1.0) },
        }
        self.sync();
        Ok(())
    }

    fn close(&self, index: usize) -> Result<(), &'static str> {
        let closed = self.change_tabs(|tabs| tabs.close(index)).ok_or(NO_TAB)?;
        match closed {
            Closed::Window => self.window().close(),
            Closed::Page(Tab::Awake(awake)) => self.retire(&awake.page),
            Closed::Page(Tab::Asleep(_)) => {}
        }
        Ok(())
    }

    /// Lets go of a page that is not in a tab any more.
    pub fn retire(&self, page: &WKWebView) {
        for key in OBSERVED {
            // SAFETY: `adopt` added this observer.
            unsafe { page.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
        page.removeFromSuperview();
    }

    fn load_in_new_page(&self, request: &NSURLRequest, placement: Placement) {
        let page = self.open_page(&self.ivars().configuration, placement);
        unsafe { page.loadRequest(request) };
    }

    fn open_page(&self, configuration: &WKWebViewConfiguration, placement: Placement) -> Page {
        let page = new_page(configuration, self.content().bounds(), self.mtm());
        self.adopt(&page);
        self.change_tabs(|tabs| tabs.open(Tab::awake(page.clone()), placement));
        page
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

    fn policy(&self, page: &WKWebView, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let request = unsafe { action.request() };
        let Some(url) = request.URL() else {
            return WKNavigationActionPolicy::Allow;
        };
        let scheme = url.scheme().unwrap_or_default();
        if !unsafe { WKWebView::handlesURLScheme(&scheme, self.mtm()) } {
            self.ask_to_leave(page, url);
            return WKNavigationActionPolicy::Cancel;
        }
        let (keys, button, kind) = unsafe {
            (
                action.modifierFlags(),
                action.buttonNumber(),
                action.navigationType(),
            )
        };
        let new_tab = keys.contains(NSEventModifierFlags::Command) || button == MIDDLE_BUTTON;
        if kind != WKNavigationType::LinkActivated || !new_tab {
            let frame = unsafe { action.targetFrame() };
            if frame.is_some_and(|frame| unsafe { frame.isMainFrame() }) {
                self.ivars().blocker.apply(page, Some(&url));
                let method = request.HTTPMethod();
                let sending_form = method.is_some_and(|method| method.to_string() != "GET");
                self.awake(page, |awake| awake.sending_form = sending_form);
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
                show_error(&asking, &url, "El formulario no se volvió a enviar.");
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
            show_error(page, &url, &error.localizedDescription().to_string());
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
        let tabs = self.tabs().0;
        for other in tabs.iter().filter_map(Tab::page).filter(|p| is_here(p)) {
            other.removeFromSuperview();
        }
        page.setFrame(content.bounds());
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

    fn content(&self) -> Retained<NSView> {
        self.window()
            .contentView()
            .expect("a window has a content view")
    }
}

/// The tab keeps the address that failed, so reloading tries it again.
fn show_error(page: &WKWebView, url: &NSURL, reason: &str) {
    let shown = url.absoluteString().unwrap_or_default().to_string();
    let html = NSString::from_str(&error_page::html(&shown, reason));
    let request = NSURLRequest::requestWithURL(url);
    unsafe { page.loadSimulatedRequest_responseHTMLString(&request, &html) };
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
        if let Some(config) = config {
            let store = WKWebsiteDataStore::nonPersistentDataStore(mtm);
            if let Some(port) = config.proxy {
                let proxies = NSArray::from_retained_slice(&[automation::proxy(port)]);
                let _: () = msg_send![&store, setProxyConfigurations: &*proxies];
            }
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

/// Sites serve their Safari version to a browser that looks like the Safari of this system.
fn safari_version() -> String {
    NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))
        .and_then(|safari| {
            safari.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
        })
        .and_then(|version| version.downcast::<NSString>().ok())
        .map_or_else(|| "26.0".into(), |version| version.to_string())
}

fn new_page(configuration: &WKWebViewConfiguration, frame: NSRect, mtm: MainThreadMarker) -> Page {
    unsafe {
        // What a page blocks depends on its site. Pop-ups come with the controller of their opener.
        let controller = WKUserContentController::new(mtm);
        sleep::watch_edits(&controller);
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
