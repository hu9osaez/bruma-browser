//! The two rows over the page: the one with the buttons of the window, and the one below it.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSSize, ns_string};

pub struct Rows {
    first: Retained<NSTitlebarAccessoryViewController>,
}

impl Rows {
    /// `first` starts after the buttons of the window. `second` keeps its height.
    pub fn new(window: &NSWindow, first: &NSView, second: &NSView) -> Self {
        let mtm = window.mtm();
        // Without a toolbar the first row is lower than a tab, and its buttons are not in the middle.
        let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), ns_string!("empty"));
        toolbar.setAllowsDisplayModeCustomization(false);
        window.setToolbar(Some(&toolbar));
        window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        let first = add(window, first, NSLayoutAttribute::Left, mtm);
        let height = second.frame().size.height;
        let fixed = second.heightAnchor().constraintEqualToConstant(height);
        fixed.setActive(true);
        let second = add(window, second, NSLayoutAttribute::Bottom, mtm);
        // Full screen would hide it, and a person who opens a tab there would type without seeing the address.
        second.setFullScreenMinHeight(height);
        Self { first }
    }

    /// Gives the first row the width that is left. AppKit only does that for the second one.
    pub fn fit(&self, window: &NSWindow) {
        let row = self.first.view();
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
