//! Chrome extensions: what is installed, the WebKit controller that runs it, and what a person can do with it.

pub mod bridge;
mod leftovers;
pub mod menu;
pub mod notices;
pub mod offscreen;
pub mod page;
pub mod store;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::inner::Inner;
use bruma_core::language::Language;
use bruma_core::pins;
use bruma_core::tabs::Placement;
use bruma_extensions::library::{Library, Record};
use bruma_extensions::package::{self, Id, Package};
use bruma_extensions::store as published;

use crate::browser::Browser;
use crate::extensions::menu::{ExtensionsMenu, Row};
use crate::extensions::notices::Notices;
use crate::extensions::offscreen::Hidden;
use crate::extensions::store::Store;
use crate::page::dialogs::Question;
use crate::page::held::wait_until_seen;
use crate::page::tab::{EXTENSION_SCHEME, Page, extension_of};
use crate::page::web_tab::{WebTab, WebWindow};
use crate::ui::spoken::Spoken;
use crate::usage::{self, Pid};
use crate::window::bar::{BarButton, open_under};

/// WebKit keeps the data of the extensions under this name. Another one would lose the data of everybody.
const CONTROLLER: &str = "5B1D5E0A-6B7C-4E1B-9C5E-B1A7C0E5F3D2";
/// Bitwarden looks for its Safari app, again and again, in anything that says it is Safari.
const AGENT: &str = "Chrome/143.0.0.0 Safari/537.36";
const ICON_SIZE: f64 = 18.0;
/// The symbol for an extension without an icon.
const DEFAULT_ICON: &str = "puzzlepiece.extension";
/// It lets `bridge.js` talk to Bruma, and `compat.js` hides it from the extension.
const MESSAGES: &str = "nativeMessaging";
const NOT_INSTALLED: &str = "that extension is not installed";
/// In seconds. It is usually a moment.
const SLOWEST_WORKER: f64 = 3.0;
const NOT_READY: &str = "that extension cannot be pressed now";

type Context = Retained<WKWebExtensionContext>;

pub struct Extensions {
    controller: Retained<WKWebExtensionController>,
    window: Retained<WebWindow>,
    library: Library,
    /// In the order of their buttons.
    installed: RefCell<Vec<Installed>>,
    menu: Spoken<Retained<ExtensionsMenu>>,
    popup: RefCell<Option<Popup>>,
    /// The new ones whose worker is not ready yet, and what the person pressed their button for in the meantime.
    starting: RefCell<Vec<(Id, Option<Press>)>>,
    known: RefCell<Known>,
    notices: Notices,
    hidden: Hidden,
    store: Store,
    /// A person does not see the pop-up, so nothing but a command may close it.
    automated: bool,
}

#[derive(Clone)]
struct Installed {
    record: Record,
    state: State,
}

#[derive(Clone)]
enum State {
    Off,
    /// WebKit is reading the package. A press waits for it.
    Loading {
        pressed: Option<Press>,
    },
    On(Context, Retained<BarButton>),
    /// WebKit does not want it.
    Broken,
}

/// What was in front when the person pressed a button that could not answer yet. The press gives access to that and to
/// nothing else.
#[derive(Clone, PartialEq)]
struct Press {
    tab: Retained<WebTab>,
    url: Retained<NSString>,
}

struct Popup {
    action: Retained<WKWebExtensionAction>,
    popover: Retained<NSPopover>,
    page: Retained<WKWebView>,
    under: Retained<BarButton>,
}

/// The tabs as WebKit was told that they are.
#[derive(Clone, Default)]
struct Known {
    tabs: Vec<Seen>,
    front: Option<Retained<WebTab>>,
}

impl Known {
    fn find(&self, web: &WebTab) -> Option<&Seen> {
        self.tabs.iter().find(|seen| *seen.web == *web)
    }
}

#[derive(Clone)]
struct Seen {
    web: Retained<WebTab>,
    url: Retained<NSString>,
    title: Retained<NSString>,
    loading: bool,
}

/// What an extension wants on top of what it was installed with.
pub enum Ask {
    Permissions(Vec<String>),
    Sites(Vec<String>),
}

#[derive(Clone)]
enum Source {
    File,
    Store {
        page: Page,
        told: Rc<dyn Fn(Outcome)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Installed,
    Cancelled,
    InProgress,
    Refused(String),
}

impl Outcome {
    /// The result that Chrome gives for it.
    fn code(&self) -> &'static str {
        match self {
            Self::Installed => "",
            Self::Cancelled => "user_cancelled",
            Self::InProgress => "install_in_progress",
            Self::Refused(_) => "install_error",
        }
    }

    fn reason(&self) -> Option<String> {
        match self {
            Self::Installed => None,
            Self::Cancelled => Some(t!("extensions.cancelled").into()),
            Self::InProgress => Some(t!("extensions.in_progress").into()),
            Self::Refused(reason) => Some(reason.clone()),
        }
    }
}

impl Source {
    fn page(&self) -> Option<&Page> {
        match self {
            Self::File => None,
            Self::Store { page, .. } => Some(page),
        }
    }

    fn end(&self, browser: &Browser, outcome: Outcome) {
        match (self, outcome) {
            (Self::Store { told, .. }, outcome) => told(outcome),
            (Self::File, Outcome::Refused(reason)) => browser.say_not_installed(&reason),
            (Self::File, _) => (),
        }
    }
}

/// What it can do goes at the end: it is the only part that the package makes long.
fn explain(is_from_store: bool, package: &Package, powers: &str, old: Option<&str>) -> String {
    let mut parts = vec![t!("extensions.version", version = package.version)];
    if is_from_store {
        parts.push(t!("extensions.from_store"));
        parts.extend(published::known_problem(&package.id).map(package::why));
    }
    parts.extend(old.map(|old| match (is_from_store, old == package.name) {
        (false, true) if package.is_signed => t!("extensions.update_signed"),
        (false, true) => t!("extensions.update_detail"),
        (true, true) => t!("extensions.update_detail_store"),
        (false, false) => t!("extensions.replace_detail", old = old),
        (true, false) => t!("extensions.replace_detail_store", old = old),
    }));
    parts.push(powers.into());
    parts.join("\n\n")
}

/// What a person sees of an extension.
pub struct Summary {
    pub id: Id,
    pub name: String,
    pub version: String,
    pub status: Status,
    pub icon: Option<Retained<NSImage>>,
    pub badge: String,
    pub has_options: bool,
    /// `None` when nothing of it is running.
    pub memory_mb: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Off,
    Loading,
    On,
    Broken,
}

impl Extensions {
    /// `configuration` is the one of the pages of the web, which get their scripts and rules through it.
    pub fn new(
        folder: PathBuf,
        window: &Retained<WebWindow>,
        configuration: &WKWebViewConfiguration,
        data: &WKWebsiteDataStore,
        store: Store,
        automated: bool,
    ) -> Self {
        let mtm = window.mtm();
        let controller = unsafe {
            let own_pages = WKWebViewConfiguration::new(mtm);
            own_pages.setApplicationNameForUserAgent(Some(&NSString::from_str(AGENT)));
            own_pages.setWebsiteDataStore(data);
            add_what_chrome_has(&own_pages.userContentController());
            let identifier = NSUUID::from_string(&NSString::from_str(CONTROLLER));
            let settings = WKWebExtensionControllerConfiguration::configurationWithIdentifier(
                &identifier.expect("a valid UUID"),
                mtm,
            );
            settings.setWebViewConfiguration(Some(&own_pages));
            settings.setDefaultWebsiteDataStore(Some(data));
            let controller = WKWebExtensionController::initWithConfiguration(
                WKWebExtensionController::alloc(mtm),
                &settings,
            );
            controller.setDelegate(Some(ProtocolObject::from_ref(&**window)));
            configuration.setWebExtensionController(Some(&controller));
            controller
        };
        let center = NSNotificationCenter::defaultCenter();
        for name in unsafe {
            [
                WKWebExtensionContextPermissionsWereGrantedNotification,
                WKWebExtensionContextGrantedPermissionsWereRemovedNotification,
                WKWebExtensionContextPermissionMatchPatternsWereGrantedNotification,
                WKWebExtensionContextGrantedPermissionMatchPatternsWereRemovedNotification,
            ]
        } {
            // SAFETY: `WebWindow` implements the action and lasts as long as the app.
            unsafe {
                center.addObserver_selector_name_object(
                    window,
                    sel!(grantsChanged:),
                    Some(name),
                    None,
                );
            }
        }
        let library = Library::new(folder);
        let installed = library.open().into_iter().map(|record| {
            let state = if record.on {
                State::Loading { pressed: None }
            } else {
                State::Off
            };
            Installed { record, state }
        });
        Self {
            controller,
            window: window.clone(),
            installed: RefCell::new(installed.collect()),
            library,
            menu: Spoken::default(),
            popup: RefCell::default(),
            starting: RefCell::default(),
            known: RefCell::default(),
            notices: Notices::new(automated),
            hidden: Hidden::default(),
            store,
            automated,
        }
    }

    fn all(&self) -> Vec<Installed> {
        self.installed.borrow().clone()
    }

    pub fn menu(&self) -> Option<Retained<ExtensionsMenu>> {
        self.menu.get()
    }

    pub fn has_any(&self) -> bool {
        !self.installed.borrow().is_empty()
    }

    fn find(&self, id: &Id) -> Option<Installed> {
        let installed = self.installed.borrow();
        installed
            .iter()
            .find(|one| one.record.package.id == *id)
            .cloned()
    }

    /// Returns the state it had, for the caller to let go of it with nothing borrowed.
    fn set_state(&self, id: &Id, state: State) -> Option<State> {
        let mut installed = self.installed.borrow_mut();
        let one = installed
            .iter_mut()
            .find(|one| one.record.package.id == *id)?;
        Some(std::mem::replace(&mut one.state, state))
    }

    fn save(&self) -> Result<(), &'static str> {
        let installed = self.installed.borrow();
        let records = installed.iter().map(|one| &one.record);
        self.library
            .write(records)
            .map_err(|_| "the list of extensions could not be saved")
    }

    fn save_or_beep(&self) {
        if self.save().is_err() {
            NSBeep();
        }
    }

    fn ids(&self) -> Vec<String> {
        let installed = self.installed.borrow();
        let ids = installed.iter().map(|one| &one.record.package.id);
        ids.map(|id| id.as_str().into()).collect()
    }

    /// Whether the page at `from` can open `path`, a file of the extension. Without `from`, whether any page can.
    pub fn offers(&self, id: &Id, path: &str, from: Option<&NSURL>) -> bool {
        let mtm = self.window.mtm();
        let is_from = |site: &str| {
            let Some(from) = from else { return true };
            let site = NSString::from_str(site);
            let site = unsafe { WKWebExtensionMatchPattern::matchPatternWithString(&site, mtm) };
            site.is_some_and(|site| unsafe { site.matchesURL(Some(from)) })
        };
        self.find(id)
            .is_some_and(|installed| installed.record.package.offers(path, is_from))
    }

    /// Whether the person let the extension read files of this Mac, and not only sites.
    fn reads_files(&self, id: &Id) -> bool {
        self.find(id).is_some_and(|installed| {
            let mut sites = installed.record.package.sites.iter();
            sites.any(|site| site.starts_with("file:"))
        })
    }

    /// The configuration for the pages of an extension, which only works while it is on.
    pub fn configuration(&self, id: &Id) -> Option<Retained<WKWebViewConfiguration>> {
        match self.find(id)?.state {
            State::On(context, _) => unsafe { context.webViewConfiguration() },
            _ => None,
        }
    }

    /// Whether the person let the extension put things in the clipboard.
    pub fn can_copy(&self, id: &Id) -> bool {
        match self.find(id).map(|installed| installed.state) {
            Some(State::On(context, _)) => unsafe {
                context.hasPermission(ns_string!("clipboardWrite"))
            },
            _ => false,
        }
    }

    pub fn notices(&self) -> &Notices {
        &self.notices
    }

    pub fn hidden(&self) -> &Hidden {
        &self.hidden
    }

    /// An installed package and the folder where it is.
    pub fn package(&self, id: &Id) -> Option<(Package, PathBuf)> {
        let record = self.find(id)?.record;
        Some((record.package, self.library.path(&record.folder)))
    }

    fn open_popup(&self) -> Option<Retained<WKWebView>> {
        let popup = self.popup.borrow();
        let popup = popup.as_ref()?;
        popup.popover.isShown().then(|| popup.page.clone())
    }

    /// Closing its window instead would keep any later pop-up from opening. Returns whose it was, if it was open.
    pub fn close_popup(&self) -> Option<Context> {
        let popup = self.popup.take()?;
        let was_open = popup.popover.isShown();
        unsafe {
            popup.action.closePopup();
            popup.action.webExtensionContext().filter(|_| was_open)
        }
    }

    fn context(&self, record: &Record, extension: &WKWebExtension) -> Context {
        let id = record.package.id.as_str();
        let base = NSString::from_str(&format!("{EXTENSION_SCHEME}://{id}/"));
        let base = NSURL::URLWithString(&base).expect("letters make a valid host");
        let granted = WKWebExtensionContextPermissionStatus::GrantedExplicitly;
        unsafe {
            let context = WKWebExtensionContext::contextForExtension(extension);
            // WebKit finds the data of the extension by these two.
            context.setUniqueIdentifier(&NSString::from_str(id));
            context.setBaseURL(&base);
            context.setInspectable(true);
            // The pages of automated runs count as private. Those of the private tabs have no extensions in any run.
            context.setHasAccessToPrivateData(self.automated);
            // With one that WebKit does not know, an extension would believe that it has what is missing.
            let known = [
                extension.requestedPermissions(),
                extension.optionalPermissions(),
            ];
            for permission in &record.package.permissions {
                let permission = NSString::from_str(permission);
                if known.iter().any(|known| known.containsObject(&permission)) {
                    context.setPermissionStatus_forPermission(granted, &permission);
                }
            }
            context.setPermissionStatus_forPermission(granted, &NSString::from_str(MESSAGES));
            for site in &record.package.sites {
                let site = NSString::from_str(site);
                let mtm = self.window.mtm();
                if let Some(site) = WKWebExtensionMatchPattern::matchPatternWithString(&site, mtm) {
                    context.setPermissionStatus_forMatchPattern(granted, &site);
                }
            }
            context
        }
    }

    /// Gives `done` the package as WebKit read it, or nothing when it is not valid.
    fn read(&self, folder: &str, done: impl Fn(Option<Retained<WKWebExtension>>) + 'static) {
        let folder = NSURL::from_directory_path(self.library.path(folder));
        let Some(folder) = folder else {
            return done(None);
        };
        // SAFETY: WebKit passes a valid extension or null.
        let done = RcBlock::new(move |extension, _: *mut NSError| {
            done(unsafe { Retained::retain(extension) });
        });
        let mtm = self.window.mtm();
        unsafe {
            WKWebExtension::extensionWithResourceBaseURL_completionHandler(&folder, &done, mtm)
        };
    }

    fn unload(&self, context: &WKWebExtensionContext) {
        let _ = unsafe { self.controller.unloadExtensionContext_error(context) };
    }

    /// Removes what WebKit keeps for an extension that is not loaded, and then calls `done`.
    fn remove_data(&self, id: &Id, done: impl Fn() + 'static) {
        let mtm = self.window.mtm();
        let wanted = NSString::from_str(id.as_str());
        let types = unsafe { WKWebExtensionController::allExtensionDataTypes(mtm) };
        let (controller, all) = (self.controller.clone(), types.clone());
        let (id, done) = (id.clone(), Rc::new(done));
        let store = unsafe { controller.configuration().defaultWebsiteDataStore() };
        let removed = RcBlock::new(move || match &store {
            Some(store) => {
                let done = Rc::clone(&done);
                leftovers::delete(&id, store, mtm, move || done());
            }
            None => done(),
        });
        let found = RcBlock::new(move |records: std::ptr::NonNull<NSArray<_>>| {
            // SAFETY: WebKit passes a valid array.
            let records: &NSArray<WKWebExtensionDataRecord> = unsafe { records.as_ref() };
            let own = records
                .iter()
                .filter(|record| unsafe { record.uniqueIdentifier() } == wanted);
            let own: Retained<NSArray<_>> = own.collect();
            unsafe {
                controller
                    .removeDataOfTypes_fromDataRecords_completionHandler(&types, &own, &removed);
            }
        });
        unsafe {
            self.controller
                .fetchDataRecordsOfTypes_completionHandler(&all, &found);
        }
    }
}

/// For every page of an extension. Its worker gets the same from its package.
pub fn add_what_chrome_has(controller: &WKUserContentController) {
    unsafe {
        controller.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(controller.mtm()),
                &NSString::from_str(package::SHIMS_FOR_PAGES),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
            ),
        );
    }
}

impl Browser {
    fn extensions(&self) -> Result<&Extensions, &'static str> {
        self.installed_extensions()
            .ok_or("this run has no extensions")
    }

    /// Loads what was on in the last run, and calls `done` when all of it can act on a page.
    pub fn start_extensions(&self, done: impl Fn() + 'static) {
        let Ok(extensions) = self.extensions() else {
            return done();
        };
        let all = extensions.all().into_iter();
        let on: Vec<_> = all
            .filter(|one| one.record.on)
            .map(|one| one.record)
            .collect();
        if on.is_empty() {
            return done();
        }
        let (left, done) = (Rc::new(Cell::new(on.len())), Rc::new(done));
        for record in on {
            let (left, done) = (Rc::clone(&left), Rc::clone(&done));
            self.start_extension(record, move || {
                left.set(left.get() - 1);
                if left.get() == 0 {
                    done();
                }
            });
        }
    }

    /// Takes an extension from `Loading` to `On`, unless something else happened to it in the meantime.
    fn start_extension(&self, record: Record, done: impl Fn() + 'static) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let this = self.retain();
        let folder = record.folder.clone();
        package::refresh(&extensions.library.path(&folder));
        extensions.read(&folder, move |extension| {
            this.extension_was_read(&record, extension.as_deref());
            done();
        });
    }

    fn extension_was_read(&self, record: &Record, extension: Option<&WKWebExtension>) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let id = &record.package.id;
        let Some(Installed {
            state: State::Loading { pressed },
            record: current,
        }) = extensions.find(id)
        else {
            return;
        };
        if current.folder != record.folder {
            return;
        }
        let state = extension
            .and_then(|extension| self.run_extension(extensions, record, extension))
            .unwrap_or(State::Broken);
        extensions.set_state(id, state);
        self.show_extensions();
        self.press_later(id, pressed);
    }

    fn run_extension(
        &self,
        extensions: &Extensions,
        record: &Record,
        extension: &WKWebExtension,
    ) -> Option<State> {
        // WebKit asks for the tabs while it loads.
        self.tell_extensions();
        let context = extensions.context(record, extension);
        unsafe { extensions.controller.loadExtensionContext_error(&context) }.ok()?;
        Some(State::On(context, self.new_button(&record.package)))
    }

    pub fn install_extension(&self, file: PathBuf) -> Result<(), &'static str> {
        self.unpack_extension(Source::File, move |into, languages| {
            Package::unpack(&file, into, languages)
        })
    }

    /// Runs `unpack` out of the main thread, with the new folder of the package and the languages of the person, and then
    /// asks. That folder is in the library already when the person decides.
    fn unpack_extension(
        &self,
        source: Source,
        unpack: impl FnOnce(&Path, &[String]) -> package::Result<Package> + Send + 'static,
    ) -> Result<(), &'static str> {
        let extensions = self.extensions()?;
        let folder = extensions.library.new_folder();
        let into = extensions.library.path(&folder);
        let languages = languages();
        let back = MainThreadBound::new((self.retain(), source), self.mtm());
        thread::spawn(move || {
            let package = unpack(&into, &languages);
            DispatchQueue::main().exec_async(move || {
                let mtm = MainThreadMarker::new().expect("the main queue");
                let (this, source) = back.into_inner(mtm);
                this.package_was_unpacked(folder, package, source);
            });
        });
        Ok(())
    }

    fn package_was_unpacked(
        &self,
        folder: String,
        package: package::Result<Package>,
        source: Source,
    ) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let refuse = |reason: &str| {
            extensions.library.discard(&folder);
            source.end(self, Outcome::Refused(reason.into()));
        };
        let package = match package {
            Ok(package) => package,
            Err(reason) => return refuse(&package::why(reason)),
        };
        let old = extensions.find(&package.id).map(|old| old.record.package);
        // It would get what the old one has, and only a signature says that both come from the same people.
        if let Some(old) = old.as_ref().filter(|old| old.is_signed)
            && !package.is_signed
        {
            return refuse(&t!("extensions.not_signed", name = old.name));
        }
        let is_from_store = matches!(source, Source::Store { .. });
        if let Some(old) = old.as_ref().filter(|_| is_from_store)
            && published::is_older(&package.version, &old.version)
        {
            return refuse(&t!("extensions.older", version = old.version));
        }
        let (mut permissions, mut sites) = (package.permissions.clone(), package.sites.clone());
        if let Some(old) = &old {
            add_missing(&mut permissions, &old.permissions);
            add_missing(&mut sites, &old.sites);
        }
        let powers = package::explain(&permissions, &sites);
        let old = old.map(|old| old.name);
        let detail = explain(is_from_store, &package, &powers, old.as_deref());
        let (accept, title) = match old {
            None => (
                t!("extensions.install"),
                t!("extensions.ask_install", name = package.name),
            ),
            Some(old) if old == package.name => (
                t!("extensions.update"),
                t!("extensions.ask_update", name = old),
            ),
            Some(old) => (
                t!("extensions.replace"),
                t!("extensions.ask_replace", old = old, new = package.name),
            ),
        };
        let question = Question {
            title: title.into(),
            detail: &NSString::from_str(&detail),
            accept: &accept,
            can_refuse: true,
            field: None,
        };
        let (this, page) = (self.retain(), source.page().cloned());
        self.ask_about_extension(page.as_deref(), question, move |answer| {
            let Ok(extensions) = this.extensions() else {
                return;
            };
            if answer.is_none() {
                extensions.library.discard(&folder);
                return source.end(&this, Outcome::Cancelled);
            }
            let (this, package, folder) = (this.clone(), package.clone(), folder.clone());
            let (source, id) = (source.clone(), package.id.clone());
            let put = move || this.read_and_put(&package, &folder, &source);
            // An old one with the same identity, or a removal that did not end, could have left data that is not of this one.
            if extensions.find(&id).is_none() {
                extensions.remove_data(&id, put);
            } else {
                put();
            }
        });
    }

    fn read_and_put(&self, package: &Package, folder: &str, source: &Source) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let (this, package, source) = (self.retain(), package.clone(), source.clone());
        let own = folder.to_owned();
        extensions.read(folder, move |extension| {
            let done = extension.and_then(|e| this.put_extension(&package, &own, &e));
            if done.is_none() {
                this.discard_package(&own);
                let reason = t!("extensions.cannot_load").into();
                return source.end(&this, Outcome::Refused(reason));
            }
            source.end(&this, Outcome::Installed);
            this.tell_store_pages(&package.id);
        });
    }

    fn ask_about_extension(
        &self,
        page: Option<&WKWebView>,
        question: Question,
        answer: impl Fn(Option<Retained<NSString>>) + 'static,
    ) {
        match page {
            Some(page) => self.ask(page, question, answer),
            None => drop(self.show_sheet(question, answer)),
        }
    }

    fn discard_package(&self, folder: &str) {
        if let Ok(extensions) = self.extensions() {
            extensions.library.discard(folder);
        }
    }

    fn say_not_installed(&self, reason: &str) {
        let question = Question {
            title: t!("extensions.not_installed").into(),
            detail: &NSString::from_str(reason),
            accept: &t!("common.accept"),
            can_refuse: false,
            field: None,
        };
        self.show_sheet(question, |_| ());
    }

    /// Installs a package, or puts it in the place of the version that is there. `None` leaves everything as it was.
    fn put_extension(
        &self,
        package: &Package,
        folder: &str,
        extension: &WKWebExtension,
    ) -> Option<()> {
        let extensions = self.extensions().ok()?;
        let old = extensions.find(&package.id);
        let mut record = Record {
            package: package.clone(),
            folder: folder.into(),
            on: old.as_ref().is_none_or(|old| old.record.on),
        };
        if let Some(old) = &old {
            add_missing(
                &mut record.package.permissions,
                &old.record.package.permissions,
            );
            add_missing(&mut record.package.sites, &old.record.package.sites);
            self.stop_extension(&package.id);
        }
        let state = if record.on {
            self.run_extension(extensions, &record, extension)
        } else {
            Some(State::Off)
        };
        let saved = state.and_then(|state| {
            self.keep_extension(extensions, Installed { record, state });
            extensions.save().ok()
        });
        if saved.is_some() {
            match old {
                Some(old) => extensions.library.discard(&old.record.folder),
                None => self.start_out_of_bar(extensions, &package.id),
            }
            self.wait_for_worker(extensions, &package.id);
            self.show_extensions();
            return saved;
        }
        self.stop_extension(&package.id);
        match old {
            Some(mut old) => {
                old.state = match old.state {
                    State::On(context, item) => {
                        let loaded =
                            unsafe { extensions.controller.loadExtensionContext_error(&context) };
                        loaded.map_or(State::Broken, |()| State::On(context, item))
                    }
                    other => other,
                };
                self.keep_extension(extensions, old);
            }
            None => drop(self.forget_extension(extensions, &package.id)),
        }
        self.show_extensions();
        None
    }

    /// In the place of the one with the same identity, or at the end.
    fn keep_extension(&self, extensions: &Extensions, new: Installed) {
        // The old one outlives the borrow, because letting a context go calls WebKit.
        let _old = {
            let mut installed = extensions.installed.borrow_mut();
            let id = &new.record.package.id;
            match installed
                .iter_mut()
                .find(|one| one.record.package.id == *id)
            {
                Some(place) => Some(std::mem::replace(place, new)),
                None => {
                    installed.push(new);
                    None
                }
            }
        };
    }

    fn forget_extension(&self, extensions: &Extensions, id: &Id) -> Option<Installed> {
        let mut installed = extensions.installed.borrow_mut();
        let place = installed
            .iter()
            .position(|one| one.record.package.id == *id)?;
        Some(installed.remove(place))
    }

    /// Ends everything of an extension that runs, its pages included.
    fn stop_extension(&self, id: &Id) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        if let Some(State::On(context, _)) = extensions.find(id).map(|one| one.state) {
            extensions.close_popup();
            self.close_pages_of(id);
            self.close_hidden_pages(id);
            self.forget_notices(id);
            extensions.set_state(id, State::Off);
            extensions
                .starting
                .borrow_mut()
                .retain(|(one, _)| one != id);
            extensions.unload(&context);
        }
    }

    pub fn toggle_extension(&self, id: &Id) -> Result<(), &'static str> {
        let extensions = self.extensions()?;
        let one = extensions.find(id).ok_or(NOT_INSTALLED)?;
        let on = !one.record.on;
        self.stop_extension(id);
        let mut record = one.record;
        record.on = on;
        let state = if on {
            State::Loading { pressed: None }
        } else {
            State::Off
        };
        let new = Installed {
            record: record.clone(),
            state,
        };
        self.keep_extension(extensions, new);
        extensions.save_or_beep();
        if on {
            self.start_extension(record, || ());
        }
        self.show_extensions();
        Ok(())
    }

    /// `answer` learns whether it is gone. `page` is the one that asks for it, if any.
    pub fn ask_to_remove_extension(
        &self,
        id: &Id,
        page: Option<&WKWebView>,
        answer: impl Fn(bool) + 'static,
    ) -> Result<(), &'static str> {
        let one = self.extensions()?.find(id).ok_or(NOT_INSTALLED)?;
        let question = Question {
            title: t!("extensions.ask_remove", name = one.record.package.name).into(),
            detail: &say!("extensions.remove_detail"),
            accept: &t!("common.remove"),
            can_refuse: true,
            field: None,
        };
        let (this, id) = (self.retain(), id.clone());
        self.ask_about_extension(page, question, move |yes| {
            let yes = yes.is_some();
            if yes {
                this.remove_extension(&id);
            }
            answer(yes);
            if yes {
                this.tell_store_pages(&id);
            }
        });
        Ok(())
    }

    fn remove_extension(&self, id: &Id) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        self.stop_extension(id);
        let Some(one) = self.forget_extension(extensions, id) else {
            return;
        };
        extensions.save_or_beep();
        self.settings().change(|settings| {
            if let Some(pinned) = &mut settings.pinned {
                pinned.retain(|pin| pin != id.as_str());
            }
        });
        extensions.library.discard(&one.record.folder);
        extensions.remove_data(id, || ());
        self.show_extensions();
    }

    /// WebKit wakes a worker only for what it listens to, and it learns that the first time that the worker runs. Until then
    /// a pop-up that asks its worker something gets `undefined`, so the button of a new extension waits.
    fn wait_for_worker(&self, extensions: &Extensions, id: &Id) {
        let mut starting = extensions.starting.borrow_mut();
        starting.retain(|(one, _)| one != id);
        starting.push((id.clone(), None));
        drop(starting);
        let (this, own) = (self.retain(), id.clone());
        let ready = Rc::new(move || this.worker_is_ready(&own));
        let end = Rc::clone(&ready);
        self.start_background(id, move || end());
        // One that never says that it is ready would leave a button that does nothing.
        let end = RcBlock::new(move |_| ready());
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(SLOWEST_WORKER, false, &end)
        };
    }

    fn worker_is_ready(&self, id: &Id) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let waited = {
            let mut starting = extensions.starting.borrow_mut();
            let place = starting.iter().position(|(one, _)| one == id);
            place.map(|place| starting.remove(place))
        };
        self.press_later(id, waited.and_then(|(_, pressed)| pressed));
    }

    /// Does what the person pressed for, if that is still in front.
    fn press_later(&self, id: &Id, pressed: Option<Press>) {
        if let Some(pressed) = pressed
            && (self.press_in_front().as_ref() != Some(&pressed)
                || self.press_extension(id).is_err())
        {
            NSBeep();
        }
    }

    fn press_in_front(&self) -> Option<Press> {
        let tab = self.front_known_tab()?;
        let url = self.tab(&tab)?.url();
        Some(Press { tab, url })
    }

    pub fn press_extension(&self, id: &Id) -> Result<(), &'static str> {
        let extensions = self.extensions()?;
        let mut starting = extensions.starting.borrow_mut();
        if let Some((_, pressed)) = starting.iter_mut().find(|(one, _)| one == id) {
            *pressed = self.press_in_front();
            return Ok(());
        }
        drop(starting);
        match extensions.find(id).ok_or(NOT_INSTALLED)?.state {
            State::On(context, _) => {
                let front = self.front_known_tab().ok_or(NOT_READY)?;
                let action = unsafe { context.actionForTab(Some(front.any())) };
                if !action.is_some_and(|action| unsafe { action.isEnabled() }) {
                    return Err(NOT_READY);
                }
                let closed = extensions.close_popup();
                if closed.is_none_or(|closed| closed != context) {
                    unsafe { context.performActionForTab(Some(front.any())) };
                }
            }
            State::Loading { .. } => {
                let pressed = self.press_in_front();
                extensions.set_state(id, State::Loading { pressed });
            }
            State::Off | State::Broken => return Err(NOT_READY),
        }
        Ok(())
    }

    pub fn show_extension_options(&self, id: &Id) -> Result<(), &'static str> {
        let State::On(context, _) = self.extensions()?.find(id).ok_or(NOT_INSTALLED)?.state else {
            return Err(NOT_READY);
        };
        let url = unsafe { context.optionsPageURL() }.ok_or("it has no options")?;
        self.open_url(Some(&url), Placement::Front);
        self.window().makeKeyAndOrderFront(None);
        Ok(())
    }

    pub fn show_popup(&self, context: &WKWebExtensionContext, action: &WKWebExtensionAction) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let item = extensions
            .all()
            .into_iter()
            .find_map(|one| match one.state {
                State::On(own, item) if *own == *context => Some(item),
                _ => None,
            });
        let (popover, page) = unsafe { (action.popupPopover(), action.popupWebView()) };
        let (Some(item), Some(popover), Some(page)) = (item, popover, page) else {
            return;
        };
        let menu = self.extensions_menu(extensions);
        menu.close_at_once();
        // The one of an extension without a button in the bar opens where the person pressed.
        let item = match item.window() {
            Some(_) => item,
            None => menu.button().clone(),
        };
        // WebKit closes the next pop-up when the animation of this one ends.
        popover.setAnimates(false);
        if extensions.automated {
            popover.setBehavior(NSPopoverBehavior::ApplicationDefined);
            // WebKit does not draw, or run animations, in a window that nobody can see.
            self.window().orderFrontRegardless();
        }
        open_under(&popover, &item);
        extensions.popup.replace(Some(Popup {
            action: action.retain(),
            popover,
            page,
            under: item,
        }));
    }

    pub fn open_popup(&self) -> Option<Retained<WKWebView>> {
        self.installed_extensions()?.open_popup()
    }

    /// The page of the open pop-up when it is the one of that extension.
    pub fn popup_of(&self, id: &Id) -> Option<Retained<WKWebView>> {
        let extensions = self.installed_extensions()?;
        let context = unsafe {
            extensions
                .popup
                .borrow()
                .as_ref()?
                .action
                .webExtensionContext()
        };
        let is_own = self.extension_of(&*context?).as_ref() == Some(id);
        extensions.open_popup().filter(|_| is_own)
    }

    /// Whether an extension can open `url` in a tab. The pages of another one can do whatever that one can.
    pub fn extension_can_open(&self, context: &WKWebExtensionContext, url: &NSURL) -> bool {
        let (Some(own), Some(extensions)) =
            (self.extension_of(context), self.installed_extensions())
        else {
            return false;
        };
        if url.isFileURL() {
            return extensions.reads_files(&own);
        }
        let path = url.path().unwrap_or_default().to_string();
        let base = unsafe { context.baseURL() };
        extension_of(Some(url))
            .is_none_or(|other| other == own || extensions.offers(&other, &path, Some(&base)))
    }

    pub fn extension_of(&self, context: &WKWebExtensionContext) -> Option<Id> {
        let all = self.installed_extensions()?.all().into_iter();
        let mut on = all.filter_map(|one| match one.state {
            State::On(own, _) => Some((own, one.record.package.id)),
            _ => None,
        });
        Some(on.find(|(own, _)| **own == *context)?.1)
    }

    /// Calls `done` when what runs behind the extension runs, or cannot.
    pub fn start_background(&self, id: &Id, done: impl Fn() + 'static) {
        let one = self.installed_extensions().and_then(|all| all.find(id));
        if let Some(State::On(context, _)) = one.map(|one| one.state) {
            let done = RcBlock::new(move |_: *mut NSError| done());
            unsafe { context.loadBackgroundContentWithCompletionHandler(&done) };
        }
    }

    pub fn close_popup(&self) {
        if let Some(extensions) = self.installed_extensions() {
            extensions.close_popup();
        }
    }

    /// `answer` gets whether the person agrees. Nobody is asked while there is another question.
    pub fn ask_for_extension(
        &self,
        context: &WKWebExtensionContext,
        ask: Ask,
        answer: impl Fn(bool) + 'static,
    ) {
        let all = self.extensions().map(Extensions::all).unwrap_or_default();
        let asking = all.into_iter().find(|one| match &one.state {
            State::On(own, _) => **own == *context,
            _ => false,
        });
        let (Some(asking), None) = (asking, self.open_alert()) else {
            return answer(false);
        };
        let powers = match ask {
            Ask::Permissions(names) => package::explain(&names, &[]),
            Ask::Sites(names) => package::explain(&[], &names),
        };
        let question = Question {
            title: t!("extensions.asks", name = asking.record.package.name).into(),
            detail: &NSString::from_str(&powers),
            accept: &t!("common.allow"),
            can_refuse: true,
            field: None,
        };
        // Nobody expects it, and a key that was for the page must not answer.
        let alert = self.new_alert(&question);
        wait_until_seen(&alert);
        self.show_alert(&alert, move |button| answer(button == Some(0)));
    }

    /// Makes what WebKit says that the person granted last until the next run.
    pub fn keep_grants(&self, context: &WKWebExtensionContext) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        // Those for one use of a button end on their own.
        let forever = NSDate::distantFuture();
        let lasts = |date: &NSDate| date.compare(&forever) != NSComparisonResult::Ascending;
        let (permissions, sites) = unsafe {
            (
                context.grantedPermissions(),
                context.grantedPermissionMatchPatterns(),
            )
        };
        let (names, dates) = permissions.to_vecs();
        let permissions = names.iter().zip(dates).filter(|(_, date)| lasts(date));
        let mut permissions: Vec<_> = permissions.map(|(name, _)| name.to_string()).collect();
        let (patterns, dates) = sites.to_vecs();
        let sites = patterns.iter().zip(dates).filter(|(_, date)| lasts(date));
        let sites: Vec<_> = sites
            .map(|(pattern, _)| unsafe { pattern.string() }.to_string())
            .collect();
        let changed = {
            let mut installed = extensions.installed.borrow_mut();
            let own = installed.iter_mut().find(|one| match &one.state {
                State::On(own, _) => **own == *context,
                _ => false,
            });
            let Some(own) = own else { return };
            let package = &mut own.record.package;
            // It is Bruma that needs it.
            if !package.permissions.iter().any(|name| name == MESSAGES) {
                permissions.retain(|name| name != MESSAGES);
            }
            // WebKit does not hold the ones that it does not know.
            permissions.sort();
            let changed = package.permissions != permissions || package.sites != sites;
            package.permissions = permissions;
            package.sites = sites;
            changed
        };
        if changed {
            extensions.save_or_beep();
            self.inner_changed(Inner::Extensions);
        }
    }

    /// The tabs that WebKit knows, and the one in front.
    pub fn known_tabs(&self) -> (Vec<Retained<WebTab>>, Option<Retained<WebTab>>) {
        let Ok(extensions) = self.extensions() else {
            return (Vec::new(), None);
        };
        let known = extensions.known.borrow();
        let tabs = known.tabs.iter().map(|seen| seen.web.clone());
        (tabs.collect(), known.front.clone())
    }

    /// The one in front, when extensions may know that it is there.
    fn front_known_tab(&self) -> Option<Retained<WebTab>> {
        let (mut tabs, front) = self.tabs();
        let front = tabs.swap_remove(front);
        (!front.is_private()).then_some(front.web)
    }

    /// Tells WebKit what changed in the tabs since the last time, but the private ones, which are not there for any extension.
    /// Safe to call at any time.
    pub fn tell_extensions(&self) {
        let Ok(extensions) = self.extensions() else {
            return;
        };
        let tabs = self.tabs().0;
        let before = extensions.known.borrow().clone();
        let tabs = tabs.iter().filter(|tab| !tab.is_private());
        let seen = tabs.map(|tab| Seen {
            web: tab.web.clone(),
            url: tab.url(),
            title: tab.title(),
            loading: tab.is_loading(),
        });
        let after = Known {
            tabs: seen.collect(),
            front: self.front_known_tab(),
        };
        let is_known = |web: &WebTab| after.find(web).is_some();
        // WebKit asks for the tabs when it hears about one, and it has to find the new ones.
        extensions.known.replace(after.clone());

        let controller = &extensions.controller;
        unsafe {
            for closed in before.tabs.iter().filter(|seen| !is_known(&seen.web)) {
                controller.didCloseTab_windowIsClosing(closed.web.any(), false);
            }
            for seen in &after.tabs {
                let web = seen.web.any();
                let Some(old) = before.find(&seen.web) else {
                    controller.didOpenTab(web);
                    continue;
                };
                let mut changed = WKWebExtensionTabChangedProperties::empty();
                for (property, is_same) in [
                    (WKWebExtensionTabChangedProperties::URL, old.url == seen.url),
                    (
                        WKWebExtensionTabChangedProperties::Title,
                        old.title == seen.title,
                    ),
                    (
                        WKWebExtensionTabChangedProperties::Loading,
                        old.loading == seen.loading,
                    ),
                ] {
                    if !is_same {
                        changed |= property;
                    }
                }
                if !changed.is_empty() {
                    controller.didChangeTabProperties_forTab(changed, web);
                }
            }
            if let Some(front) = &after.front
                && before.front != after.front
            {
                let previous = before.front.as_ref().filter(|web| is_known(web));
                controller.didActivateTab_previousActiveTab(
                    front.any(),
                    previous.map(|previous| previous.any()),
                );
            }
        }
        if before.front != after.front {
            self.show_buttons();
        }
    }

    fn new_button(&self, package: &Package) -> Retained<BarButton> {
        let button = BarButton::new(Some(self), sel!(pressExtension:), self.mtm());
        button.setIdentifier(Some(&NSString::from_str(package.id.as_str())));
        button
    }

    /// After a change in what is installed or on.
    fn show_extensions(&self) {
        self.place_buttons();
        self.show_buttons();
        self.inner_changed(Inner::Extensions);
        self.sync();
    }

    /// Makes the buttons of the extensions look as they say for the tab in front.
    pub fn show_buttons(&self) {
        let Some(extensions) = self.installed_extensions() else {
            return;
        };
        let front = self.front_known_tab();
        let front = front.as_ref().map(|front| front.any());
        for one in extensions.all() {
            let State::On(context, item) = one.state else {
                continue;
            };
            let Some(action) = (unsafe { context.actionForTab(front) }) else {
                continue;
            };
            let (label, badge, icon) = unsafe {
                let size = NSSize::new(ICON_SIZE, ICON_SIZE);
                (action.label(), action.badgeText(), action.iconForSize(size))
            };
            let name = NSString::from_str(&one.record.package.name);
            let label = if label.is_empty() { name } else { label };
            item.dress(icon.or_else(default_icon).as_deref(), &label);
            item.set_badge(&badge.to_string());
            item.setEnabled(front.is_some() && unsafe { action.isEnabled() });
        }
        if extensions.has_any() {
            let menu = self.extensions_menu(extensions);
            menu.refresh(self.extension_rows(extensions), front.is_none());
        }
    }

    fn extensions_menu(&self, extensions: &Extensions) -> Retained<ExtensionsMenu> {
        extensions.menu.get_or_make(|| ExtensionsMenu::new(self))
    }

    pub fn extension_buttons(&self) -> Vec<Retained<BarButton>> {
        let extensions = self.installed_extensions().filter(|all| all.has_any());
        let Some(extensions) = extensions else {
            return Vec::new();
        };
        let mut buttons = Vec::new();
        for id in self.extensions_in_bar(extensions) {
            let one = Id::parse(&id).and_then(|id| extensions.find(&id));
            if let Some(State::On(_, item)) = one.map(|one| one.state) {
                buttons.push(item);
            }
        }
        buttons.push(self.extensions_menu(extensions).button().clone());
        buttons
    }

    fn extensions_in_bar(&self, extensions: &Extensions) -> Vec<String> {
        let settings = self.settings().now();
        pins::in_bar(settings.pinned.as_deref(), &extensions.ids())
    }

    /// The panel shows the ones that are on as their buttons do, also the buttons that are not in the bar.
    fn extension_rows(&self, extensions: &Extensions) -> Vec<Row> {
        let in_bar = self.extensions_in_bar(extensions);
        let on = extensions.all().into_iter().filter_map(|one| {
            let State::On(_, item) = one.state else {
                return None;
            };
            let package = one.record.package;
            Some(Row {
                is_pinned: in_bar.iter().any(|pin| pin == package.id.as_str()),
                id: package.id,
                name: package.name,
                icon: item.image(),
                badge: item.badge(),
                is_enabled: item.isEnabled(),
            })
        });
        on.collect()
    }

    pub fn toggle_extensions_menu(&self) -> Result<(), &'static str> {
        let extensions = self.extensions()?;
        if !extensions.has_any() {
            return Err(NOT_INSTALLED);
        }
        extensions.close_popup();
        let is_private = self.front_known_tab().is_none();
        let menu = self.extensions_menu(extensions);
        menu.toggle(self.extension_rows(extensions), is_private);
        Ok(())
    }

    pub fn pin_extension(&self, id: &Id) -> Result<(), &'static str> {
        let extensions = self.extensions()?;
        extensions.find(id).ok_or(NOT_INSTALLED)?;
        // It would point at a button that goes away.
        extensions.close_popup();
        let installed = extensions.ids();
        self.settings().change(|settings| {
            let pinned = settings.pinned.as_deref();
            settings.pinned = Some(pins::toggled(pinned, &installed, id.as_str()));
        });
        self.place_buttons();
        self.show_buttons();
        Ok(())
    }

    /// Most extensions work without being pressed, so a new one waits in the panel, as in Chrome. The ones that were in the
    /// bar because nobody had chosen stay there.
    fn start_out_of_bar(&self, extensions: &Extensions, new: &Id) {
        let mut before = self.extensions_in_bar(extensions);
        before.retain(|id| id != new.as_str());
        self.settings()
            .change(|settings| settings.pinned = Some(before));
    }

    /// The panel while it is open, and the button that an open pop-up points at.
    pub fn open_in_bar(&self) -> (Option<Retained<NSView>>, Option<Retained<BarButton>>) {
        let Some(extensions) = self.installed_extensions() else {
            return (None, None);
        };
        let menu = extensions.menu.get();
        let panel = menu.as_ref().and_then(|menu| menu.content());
        let popup = extensions.popup.borrow();
        let popup = popup.as_ref().filter(|popup| popup.popover.isShown());
        (
            panel.map(Message::retain),
            popup.map(|popup| popup.under.clone()),
        )
    }

    /// What it says about itself. It is read from its package every time.
    pub fn extension_description(&self, id: &Id) -> Option<String> {
        let (_, folder) = self.installed_extensions()?.package(id)?;
        package::description(&folder, &languages())
    }

    pub fn extension_powers(&self, id: &Id) -> String {
        let one = self.installed_extensions().and_then(|all| all.find(id));
        one.map_or_else(String::new, |one| {
            let package = one.record.package;
            package::explain_granted(&package.permissions, &package.sites)
        })
    }

    pub fn extension_summaries(&self) -> Vec<Summary> {
        let Some(extensions) = self.installed_extensions() else {
            return Vec::new();
        };
        let front = self.front_known_tab();
        let front = front.as_ref().map(|front| front.any());
        let summary = |one: Installed| {
            let package = one.record.package;
            let (status, context) = match one.state {
                State::Off => (Status::Off, None),
                State::Loading { .. } => (Status::Loading, None),
                State::On(context, _) => (Status::On, Some(context)),
                State::Broken => (Status::Broken, None),
            };
            let action = context
                .as_ref()
                .and_then(|context| unsafe { context.actionForTab(front) });
            // Not from WebKit, which only reads the packages of the ones that are on.
            let icon = package.icon.as_ref().and_then(|icon| {
                let file = extensions.library.path(&one.record.folder).join(icon);
                NSImage::initWithContentsOfFile(
                    NSImage::alloc(),
                    &NSString::from_str(file.to_str()?),
                )
            });
            Summary {
                memory_mb: context
                    .as_ref()
                    .and_then(|context| usage::read(self.process_of(&package.id, context)?))
                    .map(|reading| reading.memory_mb()),
                has_options: context
                    .as_ref()
                    .is_some_and(|context| unsafe { context.optionsPageURL() }.is_some()),
                icon: icon.or_else(default_icon),
                badge: action.map_or_else(String::new, |a| unsafe { a.badgeText() }.to_string()),
                id: package.id,
                name: package.name,
                version: package.version,
                status,
            }
        };
        extensions.all().into_iter().map(summary).collect()
    }

    /// The extensions that run, with their names and processes.
    pub fn running_extensions(&self) -> Vec<(Id, String, Pid)> {
        let all = self.installed_extensions().map(Extensions::all);
        let running = |one: Installed| {
            let State::On(context, _) = one.state else {
                return None;
            };
            let package = one.record.package;
            let process = self.process_of(&package.id, &context)?;
            Some((package.id, package.name, process))
        };
        let all = all.unwrap_or_default().into_iter();
        all.filter_map(running).collect()
    }

    /// Its hidden document can go on when the background rests, and it is in the same process.
    fn process_of(&self, id: &Id, context: &WKWebExtensionContext) -> Option<Pid> {
        background_of(context).or_else(|| usage::process_of(&*self.document_of(id)?))
    }
}

fn default_icon() -> Option<Retained<NSImage>> {
    let name = NSString::from_str(DEFAULT_ICON);
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, None)
}

/// The ones of the person, best first. An extension says something next to what Bruma says, so its language goes before.
fn languages() -> Vec<String> {
    let languages = NSLocale::preferredLanguages().into_iter();
    let mut languages: Vec<_> = languages.map(|language| language.to_string()).collect();
    let now = Language::current().code();
    let is_now = |language: &String| language.split('-').next() == Some(now);
    if !languages.iter().any(is_now) {
        languages.push(now.into());
    }
    languages.sort_by_key(|language| !is_now(language));
    languages
}

fn add_missing(to: &mut Vec<String>, from: &[String]) {
    for text in from {
        if !to.contains(text) {
            to.push(text.clone());
        }
    }
}

/// The process of the background. `None` while it rests. The name is private: without it nothing is known.
fn background_of(context: &WKWebExtensionContext) -> Option<Pid> {
    if !context.respondsToSelector(sel!(_backgroundWebView)) {
        return None;
    }
    // SAFETY: it takes nothing and returns a page.
    let page: Option<Retained<AnyObject>> = unsafe { msg_send![context, _backgroundWebView] };
    usage::process_of(&*page?.downcast::<WKWebView>().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_does_not_work_before_what_it_can_do() {
        let tampermonkey = Package {
            id: Id::parse("dhdgffkkebhmkfjojejmpbldmpobfkfo").unwrap(),
            is_signed: true,
            name: "Tampermonkey".into(),
            version: "5.4.1".into(),
            permissions: Vec::new(),
            sites: Vec::new(),
            icon: None,
            offered: Vec::new(),
        };
        let problem = "Cuando la probamos en Bruma, no llegó a iniciar.";
        let from_store = explain(true, &tampermonkey, "Puede volar.", None);
        let place = |text: &str| from_store.find(text).unwrap_or_else(|| panic!("no {text}"));
        assert!(place("Bruma comprobó su firma") < place(problem));
        assert!(place(problem) < place("Puede volar."));
        let from_file = explain(false, &tampermonkey, "Puede volar.", None);
        assert_eq!(from_file, "Versión 5.4.1\n\nPuede volar.");
        let update = explain(false, &tampermonkey, "Puede volar.", Some("Tampermonkey"));
        assert!(update.contains("La firma de su autor es válida."));
        assert!(
            update.ends_with("Puede volar."),
            "the warning is not at the end"
        );
    }
}
