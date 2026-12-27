//! Brings the bookmarks of the other browsers: the list of the ones that there are, for the welcome and for a small window
//! of its own.
//!
//! Nothing looks for another browser until somebody opens the list. Bruma only reads there, and always a copy.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};
use std::ptr;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::bookmarks::file::Imported;
use bruma_core::bookmarks::import::files::{self, BROWSERS, Browser as Other, Source};
use bruma_core::bookmarks::import::{self, Outcome, Place};

use crate::bookmarks::Action;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::ui::button::HandButton;
use crate::ui::layout::{activate, card, column, line, note, row, small};
use crate::ui::theme;
use crate::ui::window;

const WIDTH: f64 = 480.0;
const MARGIN: f64 = 20.0;
const ICON: f64 = 20.0;

/// What `Browser` keeps for the import.
#[derive(Default)]
pub struct Import {
    pub window: RefCell<Option<Retained<ImportWindow>>>,
    chooser: RefCell<Weak<Chooser>>,
    /// The folders that the person chose, for the browsers that macOS closes. They last for this run, like the permission.
    allowed: RefCell<Vec<(&'static Other, PathBuf)>>,
}

impl Import {
    pub fn window(&self) -> Option<Retained<ImportWindow>> {
        self.window.borrow().clone()
    }

    pub fn chooser(&self) -> Option<Retained<Chooser>> {
        self.chooser.borrow().load()
    }
}

impl Browser {
    pub fn show_import(&self) {
        let own = &self.bookmarks().import.window;
        let window = own.borrow().clone();
        let window = window.unwrap_or_else(|| {
            let window = ImportWindow::new(self);
            own.replace(Some(window.clone()));
            window
        });
        window.window().makeKeyAndOrderFront(None);
    }

    /// `None` in an automated run without a home of its own, which has to see nothing of the person.
    fn home_with_browsers(&self) -> Option<PathBuf> {
        if self.is_automated() {
            env::var_os("CFFIXED_USER_HOME").map(PathBuf::from)
        } else {
            Some(NSHomeDirectory().to_string().into())
        }
    }

    fn other_browsers(&self) -> Vec<Source> {
        let Some(home) = self.home_with_browsers() else {
            return Vec::new();
        };
        let allowed = self.bookmarks().import.allowed.borrow();
        let look = |other: &'static Other| {
            let own = allowed.iter().find(|(one, _)| *one == other);
            let usual = || home.join(other.folder);
            files::look_in(other, &own.map_or_else(usual, |(_, folder)| folder.clone()))
        };
        BROWSERS.iter().flat_map(look).collect()
    }

    /// Returns what to tell the person.
    fn import_from(&self, sources: &[Source]) -> String {
        let is_alone = sources.len() == 1;
        let kept = &self.bookmarks().kept;
        let mut shows_bar = false;
        let mut one = |source: &Source| match source.read(&env::temp_dir()) {
            Ok(Imported {
                bar,
                other,
                skipped,
                is_partial,
                ..
            }) if bar.is_empty() && other.is_empty() => Outcome::Empty {
                skipped,
                is_partial,
            },
            Ok(imported) => {
                let (has_bar, is_cut) = (!imported.bar.is_empty(), imported.is_cut);
                let (skipped, is_partial) = (imported.skipped, imported.is_partial);
                let mut done = None;
                kept.change(|tree| {
                    let put = import::put(imported, &source.label, is_alone, tree);
                    shows_bar |= has_bar && put.place == Place::Same;
                    done = Some(put);
                    put.added > 0
                });
                let put = done.expect("the change was made");
                Outcome::Put {
                    put,
                    is_cut,
                    skipped,
                    is_partial,
                }
            }
            Err(unread) => Outcome::Unread(unread),
        };
        let mut all = Vec::new();
        for source in sources {
            all.push((source.label.clone(), one(source)));
        }
        // Somebody who had them there looks for them there.
        if shows_bar && !self.settings().now().shows_bookmarks {
            self.settings().change(|now| now.shows_bookmarks = true);
            self.place_bookmark_bar();
        }
        self.bookmarks_changed();
        import::report(&all)
    }
}

pub struct ChooserIvars {
    browser: Retained<Browser>,
    view: Retained<NSStackView>,
    /// What the last import did, or how to begin.
    said: Retained<NSTextField>,
    /// The browsers in the list. The tag of a control is a position here.
    sources: RefCell<Vec<Source>>,
    wanted: RefCell<BTreeSet<String>>,
    /// Why the last folder that the person chose was of no use, and for which browser.
    refused: RefCell<Option<(&'static Other, String)>>,
    import: RefCell<Option<Retained<HandButton>>>,
    /// Whether Return imports.
    is_main: Cell<bool>,
}

define_class!(
    /// The list of the other browsers, with a box for each one.
    // SAFETY: NSObject has no subclassing requirements, and `Chooser` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ChooserIvars]
    pub struct Chooser;

    impl Chooser {
        #[unsafe(method(want:))]
        fn want(&self, button: &NSButton) {
            if let Some(source) = self.source(button) {
                let mut wanted = self.ivars().wanted.borrow_mut();
                if button.state() == NSControlStateValueOn {
                    wanted.insert(source.label);
                } else {
                    wanted.remove(&source.label);
                }
            }
            self.show_whether_it_can();
        }

        #[unsafe(method(allow:))]
        fn allow(&self, button: &NSButton) {
            if let Some(source) = self.source(button) {
                self.ask_for_folder(source.browser);
            }
        }

        #[unsafe(method(import:))]
        fn import(&self, _button: &AnyObject) {
            let iv = self.ivars();
            let wanted = iv.wanted.take();
            let mut sources = iv.sources.borrow().clone();
            sources.retain(|source| !source.is_closed() && wanted.contains(&source.label));
            if !sources.is_empty() {
                let said = iv.browser.import_from(&sources);
                self.say(&said);
                self.refresh();
            }
        }

        #[unsafe(method(chooseFile:))]
        fn choose_file(&self, _button: &AnyObject) {
            let command = Command::Bookmarks(Action::ChooseImport);
            self.ivars().browser.run_from_window(command);
        }
    }
);

impl Chooser {
    /// With `is_main` Return presses its button.
    pub fn new(browser: &Browser, is_main: bool) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(ChooserIvars {
            browser: browser.retain(),
            view: column(12.0, mtm),
            said: note("", mtm),
            sources: RefCell::default(),
            wanted: RefCell::default(),
            refused: RefCell::default(),
            import: RefCell::default(),
            is_main: Cell::new(is_main),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.refresh();
        let sources = this.ivars().sources.borrow().clone();
        if let [only] = &sources[..]
            && !only.is_closed()
        {
            this.ivars().wanted.borrow_mut().insert(only.label.clone());
            this.refresh();
        }
        let last = &browser.bookmarks().import.chooser;
        last.replace(Weak::from_retained(&this));
        this
    }

    pub fn view(&self) -> &NSView {
        &self.ivars().view
    }

    fn source(&self, button: &NSButton) -> Option<Source> {
        let sources = self.ivars().sources.borrow();
        sources.get(usize::try_from(button.tag()).ok()?).cloned()
    }

    fn say(&self, text: &str) {
        let said = &self.ivars().said;
        said.setStringValue(&NSString::from_str(text));
        said.setHidden(text.is_empty());
    }

    pub fn refresh(&self) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        let sources = iv.browser.other_browsers();
        let mut rows: Vec<Retained<NSStackView>> = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            let button = if source.is_closed() {
                let button = HandButton::new(&t!("import.allow"), self, sel!(allow:), mtm);
                let label = t!("import.allow_for", name = source.label);
                button.setAccessibilityLabel(Some(&NSString::from_str(&label)));
                let icon = NSImageView::imageViewWithImage(&icon(source.browser), mtm);
                let refused = iv.refused.borrow();
                let own = refused
                    .as_ref()
                    .filter(|(other, _)| *other == source.browser);
                rows.push(match own {
                    Some((_, why)) => refused_row(&icon, &source.label, why, &button, mtm),
                    None => {
                        let detail = &t!("import.protected");
                        row(Some(&icon), &source.label, detail, &[&button], mtm)
                    }
                });
                button
            } else {
                let button = HandButton::checkbox(&source.label, self, sel!(want:), mtm);
                button.setAttributedTitle(&with_icon(source));
                let label = NSString::from_str(&source.label);
                button.setAccessibilityLabel(Some(&label));
                if iv.wanted.borrow().contains(&source.label) {
                    button.setState(NSControlStateValueOn);
                }
                rows.push(line(&[&button], &[], mtm));
                button
            };
            button.setTag(index as NSInteger);
        }
        let (name, detail) = if sources.is_empty() {
            (t!("import.no_browser"), t!("import.no_browser_detail"))
        } else {
            (t!("import.from_file"), t!("import.from_file_detail"))
        };
        let choose = HandButton::new(&t!("import.choose_file"), self, sel!(chooseFile:), mtm);
        rows.push(row(None, &name, &detail, &[&choose], mtm));
        let rows: Vec<&NSView> = rows.iter().map(|row| &***row as &NSView).collect();
        let list = card(&rows, mtm);

        let title = &t!("import.start");
        let import = if iv.is_main.get() {
            HandButton::main(title, self, sel!(import:), mtm)
        } else {
            HandButton::new(title, self, sel!(import:), mtm)
        };
        import.setHidden(sources.iter().all(Source::is_closed));
        for old in iv.view.arrangedSubviews() {
            old.removeFromSuperview();
        }
        for view in [&*list as &NSView, &import, &iv.said] {
            iv.view.addArrangedSubview(view);
        }
        let width = iv.view.widthAnchor();
        activate(&[
            list.widthAnchor().constraintEqualToAnchor(&width),
            iv.said.widthAnchor().constraintEqualToAnchor(&width),
        ]);
        iv.said.setHidden(iv.said.stringValue().length() == 0);
        iv.import.replace(Some(import));
        iv.sources.replace(sources);
        self.show_whether_it_can();
    }

    fn show_whether_it_can(&self) {
        let iv = self.ivars();
        let is_something = !iv.wanted.borrow().is_empty();
        if let Some(import) = &*iv.import.borrow() {
            import.setEnabled(is_something);
        }
    }

    /// The person who chooses a folder lets Bruma read it. The panel is already there, so accepting it is enough.
    fn ask_for_folder(&self, other: &'static Other) {
        let iv = self.ivars();
        let Some(home) = iv.browser.home_with_browsers() else {
            return;
        };
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseDirectories(true);
        panel.setCanChooseFiles(false);
        let folder = home.join(other.folder);
        panel.setDirectoryURL(NSURL::from_directory_path(&folder).as_deref());
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let message = t!("import.choose_folder", browser = other.name, folder = name);
        panel.setMessage(Some(&NSString::from_str(&message)));
        panel.setPrompt(Some(&say!("common.allow")));
        let (this, chosen) = (self.retain(), panel.clone());
        let done = RcBlock::new(move |response| {
            let folder = chosen.URL().and_then(|url| url.to_file_path());
            if let Some(folder) = folder.filter(|_| response == NSModalResponseOK) {
                this.allow_folder(other, &folder);
            }
        });
        if let Some(window) = iv.view.window() {
            panel.beginSheetModalForWindow_completionHandler(&window, &done);
        }
    }

    /// After the person chose where that browser is.
    pub fn allow_folder(&self, other: &'static Other, folder: &Path) {
        let iv = self.ivars();
        let found = files::look_in(other, folder);
        let name = other.name;
        let why = if found.is_empty() {
            Some(t!("import.none_there", browser = name))
        } else if found.iter().any(Source::is_closed) {
            Some(t!("import.still_closed", browser = name))
        } else {
            None
        };
        iv.refused.replace(why.map(|why| (other, why.into())));
        self.say("");
        if iv.refused.borrow().is_none() {
            let mut allowed = iv.browser.bookmarks().import.allowed.borrow_mut();
            allowed.retain(|(one, _)| *one != other);
            allowed.push((other, folder.to_path_buf()));
            drop(allowed);
            let labels = found.into_iter().map(|source| source.label);
            iv.wanted.borrow_mut().extend(labels);
        }
        self.refresh();
    }
}

/// As `row`, with all of `why` in as many lines as it needs.
fn refused_row(
    icon: &NSImageView,
    name: &str,
    why: &str,
    button: &HandButton,
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let texts = column(1.0, mtm);
    let name = theme::label(&NSString::from_str(name), mtm);
    let why = note(&theme::mistake(why).to_string(), mtm);
    small(&why);
    why.setTextColor(Some(&theme::danger()));
    for view in [&*name as &NSView, &why] {
        texts.addArrangedSubview(view);
    }
    line(&[icon, &texts], &[button], mtm)
}

fn icon(other: &Other) -> Retained<NSImage> {
    let apps = NSWorkspace::sharedWorkspace();
    let app = apps.URLForApplicationWithBundleIdentifier(&NSString::from_str(other.bundle_id));
    let own = app
        .and_then(|app| app.path())
        .map(|path| apps.iconForFile(&path));
    // Its folder can be there after the app is gone.
    let globe = || {
        let name = ns_string!("globe");
        NSImage::imageWithSystemSymbolName_accessibilityDescription(name, None)
    };
    let image = own.or_else(globe).unwrap_or_default();
    image.setSize(NSSize::new(ICON, ICON));
    image
}

/// The box is as wide as both, so a click on any of them is for it.
fn with_icon(source: &Source) -> Retained<NSAttributedString> {
    let attachment = NSTextAttachment::new();
    attachment.setImage(Some(&icon(source.browser)));
    // In the middle of the letters, and not over their line.
    let low = NSPoint::new(0.0, -5.0);
    attachment.setBounds(NSRect::new(low, NSSize::new(ICON, ICON)));
    let title = NSMutableAttributedString::from_nsstring(ns_string!(" "));
    title.appendAttributedString(&NSAttributedString::attributedStringWithAttachment(
        &attachment,
    ));
    let name =
        NSAttributedString::from_nsstring(&NSString::from_str(&format!("  {}", source.label)));
    title.appendAttributedString(&name);
    let all = NSRange::new(0, title.length());
    let font = NSFont::systemFontOfSize(NSFont::systemFontSize());
    // SAFETY: both names take a value of that kind.
    unsafe {
        title.addAttribute_value_range(NSFontAttributeName, &font, all);
        title.addAttribute_value_range(NSForegroundColorAttributeName, &theme::text(), all);
    }
    Retained::into_super(title)
}

pub struct WindowIvars {
    browser: Retained<Browser>,
    window: Retained<NSWindow>,
    chooser: Retained<Chooser>,
}

define_class!(
    /// The list in a window of its own, which only exists while it is open.
    // SAFETY: NSObject has no subclassing requirements, and `ImportWindow` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WindowIvars]
    pub struct ImportWindow;

    unsafe impl NSObjectProtocol for ImportWindow {}

    unsafe impl NSWindowDelegate for ImportWindow {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            // Something of the window may still be in use here.
            // SAFETY: `ImportWindow` implements the method, and the run loop keeps it until then.
            unsafe { self.performSelector_withObject_afterDelay(sel!(letGo), None, 0.0) };
        }
    }

    impl ImportWindow {
        #[unsafe(method(letGo))]
        fn let_go(&self) {
            // Somebody may have opened it again.
            if !self.window().isVisible() {
                let own = &self.ivars().browser.bookmarks().import.window;
                let is_own = own.borrow().as_ref().is_some_and(|own| ptr::eq(&**own, self));
                if is_own && let Some(last) = own.take() {
                    let _ = Retained::autorelease_ptr(last);
                }
            }
        }
    }
);

impl ImportWindow {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let window = window::fixed(NSSize::new(WIDTH, 200.0), mtm);
        window.setTitle(&say!("import.title"));
        let chooser = Chooser::new(browser, true);
        let all = column(16.0, mtm);
        let first = note(&t!("import.from_where"), mtm);
        let content = theme::filled(theme::PAPER, 0.0, mtm);
        content.addSubview(&all);
        window.setContentView(Some(&content));
        // The window is as tall as what it has.
        activate(&[
            all.topAnchor()
                .constraintEqualToAnchor_constant(&content.topAnchor(), MARGIN),
            all.bottomAnchor()
                .constraintEqualToAnchor_constant(&content.bottomAnchor(), -MARGIN),
            all.leadingAnchor()
                .constraintEqualToAnchor_constant(&content.leadingAnchor(), MARGIN),
            all.trailingAnchor()
                .constraintEqualToAnchor_constant(&content.trailingAnchor(), -MARGIN),
            all.widthAnchor()
                .constraintEqualToConstant(WIDTH - 2.0 * MARGIN),
        ]);
        for view in [&*first as &NSView, chooser.view()] {
            all.addArrangedSubview(view);
            let width = all.widthAnchor();
            activate(&[view.widthAnchor().constraintEqualToAnchor(&width)]);
        }
        window.layoutIfNeeded();
        window.center();
        let this = Self::alloc(mtm).set_ivars(WindowIvars {
            browser: browser.retain(),
            window,
            chooser,
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.window()
            .setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn chooser(&self) -> &Chooser {
        &self.ivars().chooser
    }
}

pub fn named(name: &str) -> Option<&'static Other> {
    BROWSERS.iter().find(|other| other.name == name)
}
