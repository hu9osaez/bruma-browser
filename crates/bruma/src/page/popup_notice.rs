//! The button after the address that says that a page could not open a window, and its menu. It is only there meanwhile.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::{with_end_of_host, without_password};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::popups::Blocked;
use crate::ui::button::HandButton;
use crate::ui::shape;
use crate::ui::theme;
use crate::window::suggestions::say;

/// How much of an address the menu shows.
const LONGEST: usize = 60;

pub struct Ivars {
    browser: Retained<Browser>,
    button: Retained<HandButton>,
    /// The site and the addresses of the menu that is open. The page can change its own meanwhile.
    offered: RefCell<(Option<String>, Vec<String>)>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Notice` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Notice;

    impl Notice {
        #[unsafe(method(press:))]
        fn press(&self, button: &NSButton) {
            let menu = self.menu();
            let below = NSPoint::new(0.0, button.bounds().size.height + 4.0);
            menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(button));
        }

        #[unsafe(method(open:))]
        fn open(&self, item: &NSMenuItem) {
            let iv = self.ivars();
            let wanted = iv.offered.borrow().1.get(item.tag() as usize).cloned();
            let blocked = iv.browser.blocked_windows();
            let index = blocked.addresses().position(|address| Some(address) == wanted.as_deref());
            match index.filter(|_| self.is_same_site()) {
                Some(index) => iv.browser.run_from_window(Command::OpenBlocked(index)),
                None => NSBeep(),
            }
        }

        #[unsafe(method(allow:))]
        fn allow(&self, _item: &NSMenuItem) {
            if self.is_same_site() {
                self.ivars().browser.run_from_window(Command::AllowWindows);
            } else {
                NSBeep();
            }
        }
    }
);

impl Notice {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let button = HandButton::empty(mtm);
        shape::plate(&button);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            button: button.clone(),
            offered: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer. The browser keeps this as long as the button is on the screen.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            button.setTarget(Some(&this));
            button.setAction(Some(sel!(press:)));
            this
        };
        button.setBezelStyle(NSBezelStyle::SmallSquare);
        button.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                ns_string!("macwindow.badge.plus"),
                None,
            )
            .as_deref(),
        );
        button.setImagePosition(NSCellImagePosition::ImageLeading);
        button.setImageHugsTitle(true);
        button.setAlignment(NSTextAlignment::Left);
        button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        button.setShowsBorderOnlyWhileMouseInside(true);
        button.setToolTip(Some(&say!("popups.help")));
        button.setContentTintColor(Some(&theme::text()));
        button.setFont(Some(&theme::medium(theme::BASE)));
        this
    }

    /// Whether the page in front is still of the site that the menu names.
    fn is_same_site(&self) -> bool {
        let iv = self.ivars();
        iv.browser.site_of(&iv.browser.page()).ok() == iv.offered.borrow().0
    }

    fn menu(&self) -> Retained<NSMenu> {
        let menu = NSMenu::new(self.mtm());
        let browser = &self.ivars().browser;
        let add = |title: &str, action| {
            // SAFETY: `Notice` implements both actions.
            let item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(title),
                    Some(action),
                    ns_string!(""),
                )
            };
            // SAFETY: as above, and the menu goes away before the notice.
            unsafe { item.setTarget(Some(self)) };
            item
        };
        let blocked = browser.blocked_windows();
        self.ivars().offered.replace((
            browser.site_of(&browser.page()).ok(),
            blocked.addresses().map(String::from).collect(),
        ));
        for (index, title) in openings(&blocked).iter().enumerate() {
            add(title, sel!(open:)).setTag(index as NSInteger);
        }
        if let Some(title) = browser.permission() {
            if menu.numberOfItems() > 0 {
                menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            }
            add(&title, sel!(allow:));
        }
        menu
    }
}

impl Browser {
    /// Shows the notice when the page in front needs it, and only then.
    pub fn show_blocked(&self) {
        let count = self.blocked_windows().count();
        let is_there = self.notice().borrow().is_some();
        if count == 0 && !is_there {
            return;
        }
        if count == 0 {
            self.notice().take();
        } else {
            let notice = self.notice().borrow().clone();
            let is_new = notice.is_none();
            let notice = notice.unwrap_or_else(|| Notice::new(self));
            write(&notice.ivars().button, count);
            if is_new {
                say(&many!("popups.blocked", count), self.window());
            }
            self.notice().replace(Some(notice));
        }
        self.place_in_address();
    }

    pub fn notice_button(&self) -> Option<Retained<NSView>> {
        let notice = self.notice().borrow();
        let button: &NSView = &notice.as_ref()?.ivars().button;
        Some(button.retain())
    }

    /// What the notice says and offers.
    pub fn notice_texts(&self) -> Option<(String, Vec<String>)> {
        let notice = self.notice().borrow().clone()?;
        let mut offers = openings(&self.blocked_windows());
        offers.extend(self.permission());
        Some((notice.ivars().button.title().to_string(), offers))
    }

    fn permission(&self) -> Option<String> {
        let site = self.site_of(&self.page()).ok()?;
        Some(t!("popups.always_allow", site = site).into())
    }
}

fn write(button: &NSButton, count: usize) {
    let title = many!("popups.blocked", count);
    let title = NSString::from_str(&title);
    if button.title() != title {
        button.setTitle(&title);
    }
}

fn openings(blocked: &Blocked) -> Vec<String> {
    let addresses = blocked.addresses();
    addresses
        .map(|address| t!("popups.open", address = short(address)).into())
        .collect()
}

/// The end of its server says whose it is, and what comes after it gives way.
fn short(address: &str) -> String {
    let after_scheme = |text: &str| -> String {
        let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
        rest.into()
    };
    let address = without_password(address);
    let fits = |text: &str| after_scheme(text).chars().count() <= LONGEST;
    let address = after_scheme(&with_end_of_host(&address, fits).unwrap_or(address));
    if address.chars().count() <= LONGEST {
        return address;
    }
    let start: String = address.chars().take(LONGEST).collect();
    start + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_address_keeps_its_start() {
        assert_eq!(short("https://a.test/in"), "a.test/in");
        let long = short(&format!("https://a.test/{}", "x".repeat(500)));
        assert!(long.starts_with("a.test/x") && long.ends_with("x…"));
        assert_eq!(long.chars().count(), LONGEST + 1);
        assert_eq!(short("https://bank.test@bad.test/in"), "bad.test/in");
        let host = short(&format!("https://bank.test.{}.bad.test/in", "x".repeat(60)));
        assert!(
            host.starts_with('…') && host.ends_with("x.bad.test…"),
            "{host}"
        );
    }
}
