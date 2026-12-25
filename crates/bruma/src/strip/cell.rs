//! What the keyboard and VoiceOver find in the strip: a button per tab and per group, and the ones to close and to open
//! a tab. Nobody sees them, because GPUI paints the strip.

use std::cell::Cell as Slot;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::tabs::Color;
use bruma_core::tabs::palette::{self, Rgb};

use crate::strip::picture::{CHIP_FONT, CHIP_PADDING};
use crate::ui::button::show_hand;

const RADIUS: f64 = 8.0;
const CLOSE: f64 = 18.0;
const CLOSE_INSET: f64 = 5.0;
/// A chip is never longer, whatever the name.
const LONGEST_CHIP: f64 = 160.0;
/// The one of a group without a name.
const ROUND_CHIP: f64 = 16.0;

pub struct Ivars {
    close: Option<Retained<Quiet>>,
}

define_class!(
    /// The strip takes the clicks, because they can be the start of a drag.
    // SAFETY: NSButton has no subclassing requirements, and `Cell` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Cell;

    unsafe impl NSObjectProtocol for Cell {}

    impl Cell {
        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            show_hand(self);
        }

        /// Without a picture of its own, AppKit keeps no memory for it.
        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {}

        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus(&self) {
            let (bounds, radius) = (self.bounds(), RADIUS);
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bounds, radius, radius).fill();
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_bounds(&self) -> NSRect {
            self.bounds()
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        #[unsafe(method(resizeSubviewsWithOldSize:))]
        fn resize(&self, _old: NSSize) {
            if let Some(close) = &self.ivars().close {
                close.setFrame(close_frame(self.bounds().size));
            }
        }

        #[unsafe(method(accessibilityPerformShowMenu))]
        fn show_menu(&self) -> bool {
            // SAFETY: the target implements the action.
            unsafe { self.sendAction_to(Some(sel!(openMenuOf:)), self.target().as_deref()) }
        }
    }
);

impl Cell {
    /// For a tab with `close`, which goes at its end. Sends `pressCell:` to `target`.
    pub fn new(
        close: Option<Retained<Quiet>>,
        target: &AnyObject,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let is_tab = close.is_some();
        let this = Self::alloc(mtm).set_ivars(Ivars { close });
        // SAFETY: the signature of NSView's initializer. The target implements the action.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            this.setTarget(Some(target));
            this.setAction(Some(sel!(pressCell:)));
            this
        };
        this.setTitle(ns_string!(""));
        this.setBordered(false);
        if let Some(close) = &this.ivars().close {
            this.addSubview(close);
        }
        if is_tab {
            // SAFETY: a role and a subrole that AppKit defines.
            this.setAccessibilityRole(Some(unsafe { NSAccessibilityRadioButtonRole }));
            this.setAccessibilitySubrole(Some(unsafe { NSAccessibilityTabButtonSubrole }));
        }
        this
    }

    /// Where the close button is in a tab that shows it, and if the pointer is there.
    pub fn close_button(&self) -> Option<(NSRect, bool)> {
        let close = self.ivars().close.as_ref()?;
        (!close.isHidden()).then(|| (close.frame(), close.is_hovered()))
    }

    /// Its close button is there for the front tab and for the one under the pointer.
    pub fn set_state(&self, is_front: bool, has_close: bool) {
        if let Some(close) = &self.ivars().close {
            close.setHidden(!has_close);
            // SAFETY: assistive apps expect a number as the value of a tab.
            unsafe { self.setAccessibilityValue(Some(&NSNumber::new_bool(is_front))) };
        }
    }

    /// What VoiceOver says, and the help of the pointer.
    pub fn explain(&self, label: &str, help: &str) {
        let (label, help) = (NSString::from_str(label), NSString::from_str(help));
        if NSAccessibilityButton::accessibilityLabel(&**self).as_ref() != Some(&label) {
            self.setAccessibilityLabel(Some(&label));
        }
        if self.toolTip().as_ref() != Some(&help) {
            self.setToolTip(Some(&help));
        }
    }
}

fn close_frame(tab: NSSize) -> NSRect {
    let left = tab.width - CLOSE - CLOSE_INSET;
    let top = ((tab.height - CLOSE) / 2.0).floor();
    NSRect::new(NSPoint::new(left, top), NSSize::new(CLOSE, CLOSE))
}

/// The size of a chip with this text.
pub fn chip_size(text: &str, height: f64) -> NSSize {
    if text.is_empty() {
        return NSSize::new(ROUND_CHIP, ROUND_CHIP);
    }
    // SAFETY: the value has the type that the key asks for.
    let written = unsafe {
        let font = NSFont::systemFontOfSize_weight(CHIP_FONT.into(), NSFontWeightSemibold);
        let attributes =
            NSDictionary::from_slices(&[NSFontAttributeName], &[font.as_ref() as &AnyObject]);
        NSString::from_str(text).sizeWithAttributes(Some(&attributes))
    };
    let len = (written.width + 2.0 * f64::from(CHIP_PADDING)).ceil() + 1.0;
    NSSize::new(len.clamp(height, LONGEST_CHIP), height)
}

/// The color of a group for a menu or a button, which follows the look of the window.
pub fn chip_color(color: Color) -> Retained<NSColor> {
    let provider = RcBlock::new(move |look: std::ptr::NonNull<NSAppearance>| {
        // SAFETY: AppKit passes a valid appearance.
        let Rgb([r, g, b]) = palette::color(color, is_dark(unsafe { look.as_ref() }));
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
        std::ptr::NonNull::new(Retained::autorelease_return(color)).expect("a color")
    });
    // SAFETY: the block returns a color.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
}

pub fn is_dark(look: &NSAppearance) -> bool {
    // SAFETY: names of the system.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let best = look.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]));
    best.is_some_and(|name| *name == *dark)
}

pub struct QuietIvars {
    hovered: Slot<bool>,
}

define_class!(
    // SAFETY: NSButton has no subclassing requirements, and `Quiet` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = QuietIvars]
    pub struct Quiet;

    unsafe impl NSObjectProtocol for Quiet {}

    impl Quiet {
        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            show_hand(self);
        }

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {}

        /// Like a tab, it works in a window that is not the one in use.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, _event: &NSEvent) {
            self.hover(true);
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.hover(false);
        }

        /// The one that hides it paints again by itself.
        #[unsafe(method(viewDidHide))]
        fn hidden(&self) {
            self.ivars().hovered.set(false);
        }
    }
);

impl Quiet {
    pub fn name(&self, label: &str) {
        let label = NSString::from_str(label);
        self.setToolTip(Some(&label));
        self.setAccessibilityLabel(Some(&label));
    }

    /// Tells `target` with `hoverButton:` when the pointer comes and goes.
    pub fn new(
        label: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(QuietIvars {
            hovered: Slot::new(false),
        });
        // SAFETY: the signature of NSView's initializer. The target implements the action.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            this.setTarget(Some(target));
            this.setAction(Some(action));
            this
        };
        this.setTitle(ns_string!(""));
        this.setBordered(false);
        this.name(label);
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveInActiveApp
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the button handles both events.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    pub fn is_hovered(&self) -> bool {
        self.ivars().hovered.get()
    }

    fn hover(&self, hovered: bool) {
        self.ivars().hovered.set(hovered);
        // SAFETY: the target implements the action.
        unsafe { self.sendAction_to(Some(sel!(hoverButton:)), self.target().as_deref()) };
    }
}
