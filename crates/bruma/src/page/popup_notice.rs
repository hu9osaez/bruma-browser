//! The button next to the address that says that a page could not open a window, and its menu. It is only there meanwhile.

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::popups::Blocked;
use crate::ui::button::HandButton;

/// How much of an address the menu shows.
const LONGEST: usize = 60;

pub struct Ivars {
    browser: Retained<Browser>,
    button: Retained<HandButton>,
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
            let index = item.tag() as usize;
            self.ivars().browser.run_from_window(Command::OpenBlocked(index));
        }

        #[unsafe(method(allow:))]
        fn allow(&self, _item: &NSMenuItem) {
            self.ivars().browser.run_from_window(Command::AllowWindows);
        }
    }
);

impl Notice {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let button = HandButton::empty(mtm);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            button: button.clone(),
        });
        // SAFETY: the signature of NSObject's initializer. The browser keeps this as long as the button is on the screen.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            button.setTarget(Some(&this));
            button.setAction(Some(sel!(press:)));
            this
        };
        button.setBezelStyle(NSBezelStyle::Toolbar);
        button.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                ns_string!("macwindow.badge.plus"),
                None,
            )
            .as_deref(),
        );
        button.setImagePosition(NSCellImagePosition::ImageLeading);
        // In a narrow window the address goes first.
        button.setContentCompressionResistancePriority_forOrientation(
            NSLayoutPriorityDefaultLow,
            NSLayoutConstraintOrientation::Horizontal,
        );
        button.setToolTip(Some(ns_string!(
            "La página quiso abrir una ventana sin que hicieras nada"
        )));
        this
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
        for (index, title) in openings(&browser.blocked_windows()).iter().enumerate() {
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
        let notice = self.notice().borrow().clone();
        match (notice, count) {
            (None, 0) => {}
            (Some(_), 0) => {
                self.notice().take();
                self.place_buttons();
            }
            (Some(notice), _) => write(&notice.ivars().button, count),
            (None, _) => {
                let notice = Notice::new(self);
                write(&notice.ivars().button, count);
                self.notice().replace(Some(notice));
                self.place_buttons();
            }
        }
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
        Some(format!("Permitir siempre en {site}"))
    }
}

fn write(button: &NSButton, count: usize) {
    let title = match count {
        1 => "Ventana bloqueada".into(),
        count => format!("{count} ventanas bloqueadas"),
    };
    let title = NSString::from_str(&title);
    if button.title() != title {
        button.setTitle(&title);
    }
}

fn openings(blocked: &Blocked) -> Vec<String> {
    let addresses = blocked.addresses();
    addresses
        .map(|address| format!("Abrir {}", short(address)))
        .collect()
}

/// Its start says whose it is.
fn short(address: &str) -> String {
    let address = address.split_once("://").map_or(address, |(_, rest)| rest);
    if address.chars().count() <= LONGEST {
        return address.into();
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
    }
}
