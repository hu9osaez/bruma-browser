//! The menus with bookmarks: the folders in the menu bar and in the bar of bookmarks, and what a right click offers.
//!
//! A folder gets its items when it opens, and loses them when it closes.

use std::cell::RefCell;
use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::bookmarks::{BAR, Kind, Mark, Node, OTHER};
use bruma_core::history::site;

use crate::bookmarks::{Action, Behind};
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::browser::menu;
use crate::history::visits::{command_is_down, cut};

/// In characters.
const TITLE: usize = 60;
/// In points.
pub const ICON: f64 = 16.0;

pub struct Ivars {
    browser: Retained<Browser>,
    /// What the items of the last menu of a right click do. The tag of an item is its position here.
    offered: RefCell<Vec<Action>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Menus` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Menus;

    unsafe impl NSObjectProtocol for Menus {}

    unsafe impl NSMenuDelegate for Menus {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            if let Some(id) = folder_of(menu) {
                self.fill(menu, id);
            }
        }

        /// What was chosen is only known after this, so the items stay until the menu is really gone.
        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, menu: &NSMenu) {
            // SAFETY: `Menus` implements the method, and it takes a menu.
            unsafe { self.performSelector_withObject_afterDelay(sel!(empty:), Some(menu), 0.0) };
        }
    }

    impl Menus {
        /// Without it AppKit fills every folder whenever somebody presses a key with Command.
        #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
        fn has_key(&self, _menu: &NSMenu, _event: &NSEvent, _target: *mut *mut AnyObject, _action: *mut c_void) -> bool {
            false
        }

        #[unsafe(method(empty:))]
        fn empty(&self, menu: &NSMenu) {
            menu.removeAllItems();
        }

        #[unsafe(method(keepPage:))]
        fn keep_page(&self, _sender: &AnyObject) {
            self.run(Action::KeepPage);
        }

        #[unsafe(method(openItem:))]
        fn open_item(&self, item: &NSMenuItem) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let behind = event.is_some_and(|event| command_is_down(&event));
            self.run(Action::Open(mark(item), if behind { Behind::Yes } else { Behind::No }));
        }

        #[unsafe(method(openAll:))]
        fn open_all(&self, item: &NSMenuItem) {
            self.run(Action::OpenAll(mark(item)));
        }

        #[unsafe(method(runOffered:))]
        fn run_offered(&self, item: &NSMenuItem) {
            let action = self.ivars().offered.borrow().get(item.tag() as usize).cloned();
            if let Some(action) = action {
                self.run(action);
            }
        }
    }
);

impl Menus {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let this = Self::alloc(browser.mtm()).set_ivars(Ivars {
            browser: browser.retain(),
            offered: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    pub fn run(&self, action: Action) {
        let browser = &self.ivars().browser;
        browser.run_from_window(Command::Bookmarks(action));
    }

    /// Puts the two folders at the end of the menu of the bookmarks.
    pub fn fill_menu_bar(&self, app: &NSApplication) {
        let title = say!(menu::BOOKMARKS_MENU);
        let menu = app.mainMenu().and_then(|bar| bar.itemWithTitle(&title));
        let Some(menu) = menu.and_then(|item| item.submenu()) else {
            return;
        };
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        let tree = self.ivars().browser.bookmarks().kept.now();
        for root in tree.roots() {
            menu.addItem(&self.item(root));
        }
    }

    /// The menu that a folder opens when it is not inside of another one.
    pub fn menu_of_folder(&self, id: Mark) -> Retained<NSMenu> {
        let menu = NSMenu::new(self.mtm());
        self.fill(&menu, id);
        menu
    }

    pub fn menu_of_rest(&self, first: usize) -> Retained<NSMenu> {
        let menu = NSMenu::new(self.mtm());
        let tree = self.ivars().browser.bookmarks().kept.now();
        for node in tree.roots()[0].inside().iter().skip(first) {
            menu.addItem(&self.item(node));
        }
        menu
    }

    fn fill(&self, menu: &NSMenu, id: Mark) {
        menu.removeAllItems();
        let tree = self.ivars().browser.bookmarks().kept.now();
        let Some(folder) = tree.get(id) else {
            return;
        };
        let inside = folder.inside();
        for node in inside {
            menu.addItem(&self.item(node));
        }
        if inside.is_empty() {
            // Without an action nobody can choose it.
            let nothing = NSMenuItem::new(self.mtm());
            nothing.setTitle(&say!("menu.bookmark.empty"));
            menu.addItem(&nothing);
        }
        if inside.iter().any(|node| !node.is_folder()) {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            menu.addItem(&self.new_item(&t!("menu.bookmark.open_all"), sel!(openAll:), id));
        }
    }

    fn item(&self, node: &Node) -> Retained<NSMenuItem> {
        let title = cut(node.label(), TITLE);
        match &node.kind {
            Kind::Page(address) => {
                let item = self.new_item(&title, sel!(openItem:), node.id);
                item.setToolTip(Some(&NSString::from_str(address)));
                item.setImage(self.ivars().browser.picture_of(address).as_deref());
                item
            }
            Kind::Folder(_) => {
                let item = NSMenuItem::new(self.mtm());
                item.setTitle(&NSString::from_str(&title));
                item.setTag(node.id.number() as NSInteger);
                item.setImage(folder_image().as_deref());
                let inside = NSMenu::new(self.mtm());
                inside.setDelegate(Some(ProtocolObject::from_ref(self)));
                item.setSubmenu(Some(&inside));
                item
            }
        }
    }

    fn new_item(&self, title: &str, action: Sel, id: Mark) -> Retained<NSMenuItem> {
        let item = NSMenuItem::new(self.mtm());
        item.setTitle(&NSString::from_str(title));
        item.setTag(id.number() as NSInteger);
        // SAFETY: `Menus` implements the actions, and lives as long as the app.
        unsafe {
            item.setTarget(Some(self));
            item.setAction(Some(action));
        }
        item
    }

    /// What a right click on the bar of bookmarks offers. `None` is for the part without any.
    pub fn menu_in_bar(&self, id: Option<Mark>) -> Retained<NSMenu> {
        let node = id.and_then(|id| {
            let tree = self.ivars().browser.bookmarks().kept.now();
            tree.get(id).map(|node| (id, node.is_folder()))
        });
        let menu = NSMenu::new(self.mtm());
        self.ivars().offered.take();
        if let Some((id, is_folder)) = node {
            if is_folder {
                self.offer(&menu, &t!("menu.bookmark.open_all"), Action::OpenAll(id));
            } else {
                self.offer(
                    &menu,
                    &t!("menu.bookmark.open_new_tab"),
                    Action::Open(id, Behind::Yes),
                );
            }
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            self.offer(&menu, &t!("menu.bookmark.edit"), Action::Edit(id));
            self.offer(&menu, &t!("menu.bookmark.remove"), Action::Remove(vec![id]));
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        }
        let folder = Action::NewFolder(String::new(), BAR);
        self.offer(&menu, &t!("menu.bookmark.new_folder"), folder);
        self.offer(&menu, &t!("menu.bookmark.show_all"), Action::ShowAll);
        self.offer(&menu, &t!("menu.bookmark.hide_bar"), Action::ToggleBar);
        menu
    }

    /// What a right click offers in the window. What changes there in its place goes to `window`.
    pub fn menu_in_window(
        &self,
        id: Mark,
        chosen: Vec<Mark>,
        window: &AnyObject,
    ) -> Retained<NSMenu> {
        let is_folder = {
            let tree = self.ivars().browser.bookmarks().kept.now();
            tree.get(id).is_some_and(Node::is_folder)
        };
        let stays = [BAR, OTHER].contains(&id);
        let menu = NSMenu::new(self.mtm());
        self.ivars().offered.take();
        let in_window = |title: &str, action| {
            let item = self.new_item(title, action, id);
            // SAFETY: the window implements what it gets from here, and it has the menu.
            unsafe { item.setTarget(Some(window)) };
            menu.addItem(&item);
        };
        if is_folder {
            self.offer(&menu, &t!("menu.bookmark.open_all"), Action::OpenAll(id));
        } else {
            in_window(&t!("menu.bookmark.open"), sel!(openSelected:));
            in_window(&t!("menu.bookmark.open_new_tab"), sel!(openInNewTabs:));
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        if !stays {
            in_window(&t!("menu.bookmark.rename"), sel!(editName:));
        }
        if !is_folder {
            in_window(&t!("menu.bookmark.edit_address"), sel!(editAddress:));
        }
        in_window(&t!("menu.bookmark.new_folder"), sel!(newFolder:));
        if !stays {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            self.offer(&menu, &t!("menu.bookmark.remove"), Action::Remove(chosen));
        }
        menu
    }

    fn offer(&self, menu: &NSMenu, title: &str, action: Action) {
        // Nobody can choose what would do nothing.
        let can_run = match &action {
            Action::OpenAll(id) => {
                let tree = self.ivars().browser.bookmarks().kept.now();
                let folder = tree.get(*id);
                folder.is_some_and(|folder| folder.inside().iter().any(|node| !node.is_folder()))
            }
            _ => true,
        };
        let mut offered = self.ivars().offered.borrow_mut();
        let item = self.new_item(title, sel!(runOffered:), Mark::from(offered.len() as u64));
        if !can_run {
            // SAFETY: an item without an action does nothing.
            unsafe { item.setAction(None) };
        }
        menu.addItem(&item);
        offered.push(action);
    }
}

pub fn folder_image() -> Option<Retained<NSImage>> {
    let name = ns_string!("folder");
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        name,
        Some(&say!("bookmarks.folder")),
    )
}

pub fn page_image() -> Option<Retained<NSImage>> {
    let name = ns_string!("globe");
    NSImage::imageWithSystemSymbolName_accessibilityDescription(name, Some(&say!("bookmarks.page")))
}

impl Browser {
    /// The icon that Bruma kept of the site of a bookmark, or a globe.
    pub fn picture_of(&self, address: &str) -> Option<Retained<NSImage>> {
        let icon = self.visits().history.icon(site(address));
        let icon = icon
            .and_then(|icon| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&icon)));
        let Some(icon) = icon else {
            return page_image();
        };
        icon.setSize(NSSize::new(ICON, ICON));
        icon.setAccessibilityDescription(Some(&say!("bookmarks.page")));
        Some(icon)
    }
}

fn mark(item: &NSMenuItem) -> Mark {
    Mark::from(item.tag() as u64)
}

fn folder_of(menu: &NSMenu) -> Option<Mark> {
    // SAFETY: the menu above lives as long as this one is in it.
    let above = unsafe { menu.supermenu() }?;
    let item = above.itemAtIndex(above.indexOfItemWithSubmenu(Some(menu)))?;
    Some(mark(&item))
}
