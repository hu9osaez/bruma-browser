//! The rows over the page: the one with the buttons of the window, and one below it when there are two.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSInteger, NSSize, ns_string};

use crate::window::bar;

#[derive(Default)]
pub struct Rows {
    first: RefCell<Option<Retained<NSTitlebarAccessoryViewController>>>,
}

impl Rows {
    pub fn new(window: &NSWindow) -> Self {
        // Without a toolbar the first row is lower than a tab, and its buttons are not in the middle.
        let toolbar =
            NSToolbar::initWithIdentifier(NSToolbar::alloc(window.mtm()), ns_string!("empty"));
        toolbar.setAllowsDisplayModeCustomization(false);
        window.setToolbar(Some(&toolbar));
        window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        Self::default()
    }

    /// Shows these rows and no others. `first` starts after the buttons of the window. `second` is the one with the address.
    pub fn show(&self, window: &NSWindow, first: &NSView, second: Option<&NSView>) {
        let mtm = window.mtm();
        for index in (0..window.titlebarAccessoryViewControllers().len()).rev() {
            window.removeTitlebarAccessoryViewControllerAtIndex(index as NSInteger);
        }
        let first = add(window, first, NSLayoutAttribute::Left, mtm);
        self.first.replace(Some(first));
        if let Some(second) = second {
            let second = add(window, second, NSLayoutAttribute::Bottom, mtm);
            // Full screen would hide it, and a person who opens a tab there would type without seeing the address.
            second.setFullScreenMinHeight(bar::HEIGHT);
        }
        self.fit(window);
    }

    /// Gives the first row the width that is left. AppKit only does that for the second one.
    pub fn fit(&self, window: &NSWindow) {
        let Some(row) = self.first.borrow().as_ref().map(|first| first.view()) else {
            return;
        };
        let start = row.convertRect_toView(row.bounds(), None).origin.x;
        let mut size = row.frame().size;
        size.width = window.frame().size.width - start;
        if row.frame().size != size {
            row.setFrameSize(NSSize::new(size.width, size.height));
        }
    }
}

fn add(
    window: &NSWindow,
    view: &NSView,
    place: NSLayoutAttribute,
    mtm: MainThreadMarker,
) -> Retained<NSTitlebarAccessoryViewController> {
    let holder = NSTitlebarAccessoryViewController::new(mtm);
    holder.setView(view);
    holder.setLayoutAttribute(place);
    window.addTitlebarAccessoryViewController(&holder);
    holder
}
