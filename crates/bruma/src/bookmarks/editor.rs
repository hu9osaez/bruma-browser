//! The name and the folder of a bookmark, in a popover under the star or under its button in the bar.

use std::cell::{Cell, RefCell};
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::bookmarks::Mark;

use crate::bookmarks::Action;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::window::bar::{closes_with, open_at};

const EDGE: f64 = 16.0;
const WIDTH: f64 = 320.0;
/// What the words before the fields take.
const LABEL: f64 = 62.0;
const FIELD: f64 = 24.0;
const GAP: f64 = 10.0;

pub struct Ivars {
    browser: Retained<Browser>,
    popover: Retained<NSPopover>,
    name: Retained<NSTextField>,
    choice: Retained<NSPopUpButton>,
    title: Retained<NSTextField>,
    /// In the order of `choice`.
    folders: RefCell<Vec<Mark>>,
    id: Mark,
    /// Whether it is about the page in front, and has no sense when there is another one.
    is_in_front: bool,
    /// Whether the name that was typed is not wanted.
    is_cancelled: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Editor` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Editor;

    unsafe impl NSObjectProtocol for Editor {}

    unsafe impl NSControlTextEditingDelegate for Editor {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            let is_escape = action == sel!(cancelOperation:);
            if is_escape {
                self.ivars().is_cancelled.set(true);
            }
            let ends = is_escape || action == sel!(insertNewline:);
            if ends {
                self.close();
            }
            ends
        }
    }

    unsafe impl NSTextFieldDelegate for Editor {}

    unsafe impl NSPopoverDelegate for Editor {
        /// However it closes, what was typed is what a person wanted.
        #[unsafe(method(popoverWillClose:))]
        fn will_close(&self, _notification: &NSNotification) {
            self.keep_name();
        }

        #[unsafe(method(popoverDidClose:))]
        fn did_close(&self, _notification: &NSNotification) {
            let own = &self.ivars().browser.bookmarks().editor;
            let is_own = own.borrow().as_ref().is_some_and(|own| ptr::eq(&**own, self));
            if is_own {
                // Outlives the borrow and this method.
                let last = own.take();
                self.ivars().popover.setContentViewController(None);
                if let Some(last) = last {
                    let _ = Retained::autorelease_ptr(last);
                }
            }
        }
    }

    impl Editor {
        #[unsafe(method(folderChosen:))]
        fn folder_chosen(&self, _choice: &NSPopUpButton) {
            self.take_folder();
        }

        #[unsafe(method(remove:))]
        fn remove(&self, _sender: &AnyObject) {
            self.ivars().is_cancelled.set(true);
            self.run(Action::Remove(vec![self.ivars().id]));
            self.close();
        }

        #[unsafe(method(done:))]
        fn done(&self, _sender: &AnyObject) {
            self.close();
        }
    }
);

impl Editor {
    pub fn new(browser: &Browser, id: Mark, is_new: bool, is_in_front: bool) -> Retained<Self> {
        let mtm = browser.mtm();
        let is_folder = {
            let tree = browser.bookmarks().kept.now();
            tree.get(id).is_some_and(|node| node.is_folder())
        };
        let title = match (is_new, is_folder) {
            (true, _) => ns_string!("Marcador guardado"),
            (false, false) => ns_string!("Editar marcador"),
            (false, true) => ns_string!("Editar carpeta"),
        };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            popover: NSPopover::new(mtm),
            name: NSTextField::new(mtm),
            choice: NSPopUpButton::new(mtm),
            title: NSTextField::labelWithString(title, mtm),
            folders: RefCell::default(),
            id,
            is_in_front,
            is_cancelled: Cell::new(false),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill();
        this
    }

    fn fill(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        // The popover lets through what is behind it, and over a white page nobody could read white text.
        let content = NSBox::new(mtm);
        content.setBoxType(NSBoxType::Custom);
        content.setBorderWidth(0.0);
        content.setContentViewMargins(NSSize::ZERO);
        content.setFillColor(&NSColor::windowBackgroundColor());
        let height = 2.0 * EDGE + 4.0 * FIELD + 3.0 * GAP + 4.0;
        content.setFrameSize(NSSize::new(WIDTH, height));
        // From the top.
        let line = |index: f64| height - EDGE - FIELD - index * (FIELD + GAP);
        let put = |view: &NSView, x: f64, y: f64, width: f64| {
            view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, FIELD)));
            content.addSubview(view);
        };

        let bold = NSFont::boldSystemFontOfSize(NSFont::systemFontSize());
        iv.title.setFont(Some(&bold));
        put(&iv.title, EDGE, line(0.0), WIDTH - 2.0 * EDGE);
        let rows: [(&NSString, &NSControl, f64); 2] = [
            (ns_string!("Nombre"), &iv.name, line(1.0)),
            (ns_string!("Carpeta"), &iv.choice, line(2.0)),
        ];
        for (text, control, y) in rows {
            let label = NSTextField::labelWithString(text, mtm);
            put(&label, EDGE, y - 4.0, LABEL);
            let x = EDGE + LABEL;
            put(control, x, y, WIDTH - EDGE - x);
            control.setAccessibilityLabel(Some(text));
        }
        // SAFETY: `Editor` implements the actions, and has all of these.
        let (remove, done) = unsafe {
            iv.name.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.popover.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.choice.setTarget(Some(self));
            iv.choice.setAction(Some(sel!(folderChosen:)));
            let button = |title, action| {
                NSButton::buttonWithTitle_target_action(title, Some(self), Some(action), mtm)
            };
            (
                button(ns_string!("Quitar"), sel!(remove:)),
                button(ns_string!("Listo"), sel!(done:)),
            )
        };
        done.setKeyEquivalent(ns_string!("\r"));
        put(&remove, EDGE, EDGE, 84.0);
        put(&done, WIDTH - EDGE - 84.0, EDGE, 84.0);

        let controller = NSViewController::new(mtm);
        controller.setView(&content);
        iv.popover.setContentViewController(Some(&controller));
        iv.popover.setBehavior(closes_with(&iv.browser));
        self.show_folders();
        let tree = iv.browser.bookmarks().kept.now();
        let name = tree.get(iv.id).map(|node| NSString::from_str(&node.name));
        drop(tree);
        iv.name.setStringValue(&name.unwrap_or_default());
    }

    /// All but the one that it is about, with the ones inside.
    fn show_folders(&self) {
        let iv = self.ivars();
        let tree = iv.browser.bookmarks().kept.now();
        let own = tree.place(iv.id).map(|(folder, _)| folder);
        let folders = tree.folders();
        let folders: Vec<_> = folders
            .into_iter()
            .filter(|(id, ..)| Some(*id) == own || tree.can_move(&[iv.id], *id))
            .collect();
        drop(tree);
        iv.choice.removeAllItems();
        // `addItemWithTitle` takes away the one that had the same name.
        let menu = iv.choice.menu().expect("a pop-up button has a menu");
        for (_, name, level) in &folders {
            let item = NSMenuItem::new(self.mtm());
            item.setTitle(&NSString::from_str(name));
            item.setIndentationLevel(*level as NSInteger);
            menu.addItem(&item);
        }
        let chosen = folders.iter().position(|(id, ..)| Some(*id) == own);
        if let Some(chosen) = chosen {
            iv.choice.selectItemAtIndex(chosen as NSInteger);
        }
        let folders = folders.into_iter().map(|(id, ..)| id);
        iv.folders.replace(folders.collect());
    }

    /// Below a place of `view`.
    pub fn open(&self, place: NSRect, view: &NSView) {
        let iv = self.ivars();
        if iv.browser.is_automated() {
            iv.browser.window().orderFrontRegardless();
        }
        open_at(&iv.popover, place, view);
        // SAFETY: the action takes any sender.
        unsafe { iv.name.selectText(None) };
    }

    pub fn close(&self) {
        self.ivars().popover.close();
    }

    /// `in_front` is the bookmark of the page in front now.
    pub fn follow(&self, in_front: Option<Mark>) {
        let iv = self.ivars();
        let exists = iv.browser.bookmarks().kept.now().get(iv.id).is_some();
        if !exists || iv.is_in_front && in_front != Some(iv.id) {
            self.close();
        }
    }

    fn keep_name(&self) {
        let iv = self.ivars();
        let name = iv.name.stringValue().to_string();
        let is_new = {
            let tree = iv.browser.bookmarks().kept.now();
            tree.get(iv.id).is_some_and(|node| node.name != name)
        };
        if is_new && !iv.is_cancelled.replace(true) {
            self.run(Action::Rename(iv.id, name));
        }
    }

    fn run(&self, action: Action) {
        let browser = &self.ivars().browser;
        browser.run_from_window(Command::Bookmarks(action));
    }

    fn take_folder(&self) {
        let index = self.ivars().choice.indexOfSelectedItem() as usize;
        let folder = self.ivars().folders.borrow().get(index).copied();
        let own = self
            .ivars()
            .browser
            .bookmarks()
            .kept
            .now()
            .place(self.ivars().id);
        if let Some(folder) = folder.filter(|folder| own.is_none_or(|(own, _)| own != *folder)) {
            self.run(Action::Move(vec![self.ivars().id], folder, usize::MAX));
        }
    }

    /// What an automated run sees.
    pub fn shown(&self) -> (String, String, String, Vec<String>) {
        let iv = self.ivars();
        let chosen = iv.choice.titleOfSelectedItem().unwrap_or_default();
        let all = iv.choice.itemTitles();
        (
            iv.title.stringValue().to_string(),
            iv.name.stringValue().to_string(),
            chosen.to_string(),
            all.iter().map(|title| title.to_string()).collect(),
        )
    }

    pub fn is_on_screen(&self) -> bool {
        self.ivars().popover.isShown()
    }

    /// As if a person typed `text`.
    pub fn write(&self, text: &str) {
        self.ivars().name.setStringValue(&NSString::from_str(text));
    }

    /// As if a person chose the folder at a position of the list. Returns false when there is none.
    pub fn choose(&self, index: usize) -> bool {
        let choice = &self.ivars().choice;
        let exists = index < choice.numberOfItems() as usize;
        if exists {
            choice.selectItemAtIndex(index as NSInteger);
            self.take_folder();
        }
        exists
    }
}
