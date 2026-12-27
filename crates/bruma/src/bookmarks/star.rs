//! The star at the end of the address, full when the page in front is kept.

use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::*;
use objc2_foundation::{NSPoint, NSRect, NSSize, ns_string};

use crate::bookmarks::menu::Menus;
use crate::ui::button::HandButton;
use crate::ui::shape;
use crate::ui::theme;
use crate::window::address_field::{AddressField, END};

const SIDE: f64 = 24.0;

pub struct Star(Retained<HandButton>);

impl Star {
    /// Puts it in the capsule of the address.
    pub fn new(address: &AddressField, menus: &Menus) -> Self {
        let button = HandButton::empty(address.mtm());
        shape::veil(&button);
        button.setBezelStyle(NSBezelStyle::SmallSquare);
        button.setShowsBorderOnlyWhileMouseInside(true);
        button.setImagePosition(NSCellImagePosition::ImageOnly);
        // SAFETY: `Menus` implements the action, and lives as long as the app.
        unsafe {
            button.setTarget(Some(menus));
            button.setAction(Some(sel!(keepPage:)));
            if let Some(capsule) = address.superview() {
                let size = capsule.bounds().size;
                button.setFrame(NSRect::new(
                    NSPoint::new(size.width - END - 6.0, (28.0 - SIDE) / 2.0),
                    NSSize::new(SIDE, SIDE),
                ));
                button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
                capsule.addSubview(&button);
            }
        }
        let star = Self(button);
        star.dress(false);
        star
    }

    pub fn view(&self) -> &NSButton {
        &self.0
    }

    pub fn is_full(&self) -> bool {
        self.0.state() == NSControlStateValueOn
    }

    /// Without a page that can be kept there is no star.
    pub fn show(&self, can_keep: bool, is_kept: bool) {
        self.0.setHidden(!can_keep);
        if self.is_full() != is_kept {
            self.dress(is_kept);
        }
    }

    pub fn dress(&self, is_full: bool) {
        let (symbol, label, color, state) = if is_full {
            (
                ns_string!("star.fill"),
                &say!("bookmarks.edit"),
                theme::accent(),
                NSControlStateValueOn,
            )
        } else {
            (
                ns_string!("star"),
                &say!("bookmarks.save"),
                theme::text(),
                NSControlStateValueOff,
            )
        };
        let image =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(symbol, Some(label));
        self.0.setImage(image.as_deref());
        self.0.setContentTintColor(Some(&color));
        self.0.setToolTip(Some(label));
        self.0.setAccessibilityLabel(Some(label));
        self.0.setState(state);
    }
}
