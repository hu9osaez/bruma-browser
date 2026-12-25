//! What counts as a visit, and the part of the history that is in the menu.
//!
//! WebKit gives a page a new item in its list for every place that somebody goes to, back and forward included, and keeps
//! the item when the page is reloaded or changes its own address.

use std::cell::RefCell;
use std::mem;
use std::path::Path;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::{WKBackForwardListItem, WKWebView};

use bruma_core::address::Address;
use bruma_core::history::{self, History};

use crate::browser::Browser;
use crate::browser::command::{Command, Span};
use crate::browser::menu;
use crate::history::window::HistoryWindow;
use crate::page::dialogs::Question;
use crate::page::tab::Asleep;

/// How many pages the menu has.
const RECENT: usize = 10;
/// In characters.
const MENU_TITLE: usize = 60;
/// What to delete, in the order of the question.
const SPANS: [(&str, Span); 3] = [
    ("La última hora", Span::Hour),
    ("Hoy", Span::Today),
    ("Todo", Span::All),
];

/// What `Browser` keeps for the history.
pub struct Visits {
    pub history: History,
    window: RefCell<Option<Retained<HistoryWindow>>>,
    menu: RefCell<Option<Retained<RecentPages>>>,
}

impl Visits {
    /// In memory without a `profile`.
    pub fn open(profile: Option<&Path>) -> Self {
        Self {
            history: History::open(profile, history::now()),
            window: RefCell::default(),
            menu: RefCell::default(),
        }
    }
}

/// The last place of a page that the history knows about.
#[derive(Clone)]
pub enum Visit {
    /// The next one counts.
    None,
    /// The tab goes back to where it was, which does not count. WebKit may give it a new item.
    Returning(String),
    Counted {
        item: Retained<WKBackForwardListItem>,
        address: String,
    },
}

impl Visit {
    /// For the page that gets back what `asleep` had.
    pub fn before(asleep: &Asleep) -> Self {
        let url = asleep.url.as_ref().filter(|_| asleep.was_visited);
        url.and_then(|url| address_of(url))
            .map_or(Self::None, Self::Returning)
    }
}

fn address_of(url: &NSURL) -> Option<String> {
    history::address_to_keep(&url.absoluteString()?.to_string())
}

/// Where the page is, with the address for the history when it is one of the web.
fn place(page: &WKWebView) -> Option<(Retained<WKBackForwardListItem>, Option<String>)> {
    let item = unsafe { page.backForwardList().currentItem() }?;
    let url = unsafe { item.URL() };
    let address = address_of(&url);
    Some((item, address))
}

impl Browser {
    /// For every change of the address or the title that `sync` hears of.
    pub fn follow_visit(&self, key: &str, page: &WKWebView) {
        match key {
            // A page can go somewhere else without loading. When it loads, its item is still the one before.
            "URL" => self.count_visit(page),
            "title" => self.correct_title(page),
            _ => (),
        }
    }

    /// Counts where the page is, once, when somebody can come back to it by its address.
    pub fn count_visit(&self, page: &WKWebView) {
        let Some((item, address)) = place(page) else {
            return;
        };
        let title = unsafe { page.title() }.unwrap_or_default();
        let new = self.awake(page, |awake| {
            let document = awake.document.as_ref()?;
            let is_counted = matches!(&awake.visit, Visit::Counted { item: last, .. } if ptr::eq(&**last, &*item));
            if is_counted {
                return None;
            }
            let address = address.filter(|_| document.can_return && !document.is_error);
            let visit = match address.clone() {
                Some(address) => Visit::Counted { item, address },
                None => Visit::None,
            };
            let last = mem::replace(&mut awake.visit, visit);
            address.filter(|address| !matches!(last, Visit::Returning(before) if before == *address))
        });
        let privacy = self.privacy_of(page);
        if let Some(address) = new.flatten().and_then(|new| privacy.lasting(new)) {
            let history = &self.visits().history;
            history.visit(&address, &title.to_string(), history::now());
            self.visit_counted();
        }
    }

    /// The title comes after the visit.
    fn correct_title(&self, page: &WKWebView) {
        let Some((item, Some(now))) = place(page) else {
            return;
        };
        let title = unsafe { page.title() }.unwrap_or_default();
        let counted = self.awake(page, |awake| match &awake.visit {
            Visit::Counted {
                item: last,
                address,
            } if ptr::eq(&**last, &*item) => Some(address.clone()),
            _ => None,
        });
        // A page that puts another one in its place takes its title with it.
        let counted = counted.flatten().filter(|then| path(then) == path(&now));
        let privacy = self.privacy_of(page);
        if let Some(address) = counted.and_then(|then| privacy.lasting(then)) {
            self.visits().history.name(&address, &title.to_string());
        }
    }

    pub fn clear_history(&self, span: Span) {
        let now = history::now();
        let start = match span {
            Span::Hour => history::an_hour_before(now),
            Span::Today => {
                let calendar = NSCalendar::currentCalendar();
                let day = calendar.startOfDayForDate(&NSDate::now());
                (day.timeIntervalSince1970() * 1000.0) as i64
            }
            Span::All => i64::MIN,
        };
        let is_deleted = self.forget_visits(|history| history.forget_since(start));
        self.forget_closed(|_| true);
        self.history_deleted(is_deleted);
    }

    pub fn forget_pages(&self, addresses: &[String]) {
        let is_deleted = self.forget_visits(|history| history.forget_pages(addresses));
        self.forget_closed(|tab| {
            let address = tab.url.as_deref().and_then(address_of);
            address.is_some_and(|address| addresses.contains(&address))
        });
        self.history_deleted(is_deleted);
    }

    fn history_deleted(&self, is_deleted: bool) {
        self.history_changed();
        if !is_deleted {
            let question = Question {
                title: "No se pudo borrar el historial".into(),
                detail: ns_string!(
                    "Puede que el disco esté lleno. Libera espacio y vuelve a intentarlo."
                ),
                accept: "Aceptar",
                can_refuse: false,
                field: None,
            };
            self.show_sheet(question, |_| ());
        }
    }

    fn history_changed(&self) {
        let window = self.visits().window.borrow().clone();
        if let Some(window) = window {
            window.refresh();
        }
    }

    pub fn ask_to_clear_history(&self) {
        let mtm = self.mtm();
        let alert = NSAlert::new(mtm);
        alert.setMessageText(ns_string!("¿Qué parte del historial quieres borrar?"));
        alert.setInformativeText(ns_string!(
            "Las páginas se borran de este Mac y no se pueden recuperar. Se quedan las cookies, los demás datos de los sitios y las pestañas abiertas con sus páginas anteriores."
        ));
        alert.addButtonWithTitle(ns_string!("Borrar"));
        let cancel = alert.addButtonWithTitle(ns_string!("Cancelar"));
        cancel.setKeyEquivalent(ns_string!("\u{1b}"));
        let choice = NSPopUpButton::new(mtm);
        for (title, _) in SPANS {
            choice.addItemWithTitle(&NSString::from_str(title));
        }
        choice.setAccessibilityLabel(Some(ns_string!("Parte del historial")));
        choice.setFrameSize(NSSize::new(230.0, 26.0));
        alert.setAccessoryView(Some(&choice));
        let this = self.retain();
        self.show_alert(&alert, move |button| {
            let span = SPANS.get(choice.indexOfSelectedItem() as usize);
            if let Some((_, span)) = span.filter(|_| button == Some(0)) {
                this.run_from_window(Command::ClearHistory(*span));
            }
        });
    }

    pub fn show_history(&self) {
        let window = self.visits().window.borrow().clone();
        let window = window.unwrap_or_else(|| {
            let window = HistoryWindow::new(self);
            self.visits().window.replace(Some(window.clone()));
            window
        });
        window.show();
    }

    pub fn history_window(&self) -> Option<Retained<NSWindow>> {
        let window = self.visits().window.borrow();
        window.as_ref().map(|window| window.window().retain())
    }

    /// Puts the last pages at the end of the menu of the history whenever it opens.
    pub fn show_visits_in_menu(&self, app: &NSApplication) {
        let title = NSString::from_str(menu::HISTORY_MENU);
        let menu = app.mainMenu().and_then(|bar| bar.itemWithTitle(&title));
        let Some(menu) = menu.and_then(|item| item.submenu()) else {
            return;
        };
        let recent = RecentPages::new(self, menu.numberOfItems());
        menu.setDelegate(Some(ProtocolObject::from_ref(&*recent)));
        self.visits().menu.replace(Some(recent));
    }

    /// In the tab in front, or in a new one.
    pub fn open_visited(&self, address: &str, in_new_tab: bool) {
        let Some(address) = Address::from_typed(address) else {
            return;
        };
        self.run_from_window(if in_new_tab {
            Command::NewTab(Some(address))
        } else {
            Command::Go(address)
        });
    }
}

pub fn command_is_down(event: &NSEvent) -> bool {
    event
        .modifierFlags()
        .contains(NSEventModifierFlags::Command)
}

/// What is left of an address without its query and its fragment.
fn path(address: &str) -> &str {
    address.split(['?', '#']).next().unwrap_or(address)
}

pub struct Ivars {
    browser: Retained<Browser>,
    /// How many items of the menu are always there.
    fixed: NSInteger,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `RecentPages` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct RecentPages;

    unsafe impl NSObjectProtocol for RecentPages {}

    unsafe impl NSMenuDelegate for RecentPages {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.fill(menu);
        }
    }

    impl RecentPages {
        #[unsafe(method(openPage:))]
        fn open_page(&self, item: &NSMenuItem) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let in_new_tab = event.is_some_and(|event| command_is_down(&event));
            if let Some(address) = item.toolTip() {
                self.ivars().browser.open_visited(&address.to_string(), in_new_tab);
            }
        }
    }
);

impl RecentPages {
    fn new(browser: &Browser, fixed: NSInteger) -> Retained<Self> {
        let browser = browser.retain();
        let this = Self::alloc(browser.mtm()).set_ivars(Ivars { browser, fixed });
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn fill(&self, menu: &NSMenu) {
        let Ivars { browser, fixed } = self.ivars();
        while menu.numberOfItems() > *fixed {
            menu.removeItemAtIndex(*fixed);
        }
        let pages = browser.visits().history.find("", None, RECENT);
        if !pages.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
        }
        for page in pages {
            let item = NSMenuItem::new(self.mtm());
            item.setTitle(&NSString::from_str(&cut(page.name(), MENU_TITLE)));
            item.setToolTip(Some(&NSString::from_str(&page.address)));
            // SAFETY: `RecentPages` implements the action.
            unsafe {
                item.setTarget(Some(self));
                item.setAction(Some(sel!(openPage:)));
            }
            menu.addItem(&item);
        }
    }
}

/// Takes the middle away from a text longer than `most` characters.
pub fn cut(text: &str, most: usize) -> String {
    let all: Vec<char> = text.chars().collect();
    if all.len() <= most {
        return text.into();
    }
    let end = (most - 1) / 2;
    let start = most - 1 - end;
    let start = all[..start].iter();
    let end = all[all.len() - end..].iter();
    start.chain(&['…']).chain(end).collect()
}

#[cfg(test)]
mod tests {
    use super::cut;

    #[test]
    fn long_titles_lose_their_middle() {
        assert_eq!(cut("canción", 7), "canción");
        assert_eq!(cut("una canción", 8), "una …ión");
        assert_eq!(cut(&"ñ".repeat(100), 9).chars().count(), 9);
    }
}
