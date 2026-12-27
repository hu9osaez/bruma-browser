//! What the keyboard and VoiceOver find in the strip: a button per tab and per group, and the ones to close and to open
//! a tab. Nobody sees them, because GPUI paints the strip.

use std::cell::Cell as Slot;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::tabs::Color;

use crate::strip::picture::{CHIP_PADDING, Touch};
use crate::ui::button::show_hand;
use crate::ui::theme;

const CLOSE: f64 = 18.0;
const CLOSE_INSET: f64 = 5.0;
/// A chip is never longer, whatever the name.
const LONGEST_CHIP: f64 = 160.0;
const ROUND_CHIP: f64 = 16.0;
// The keys with an arrow.
const LEFT: u16 = 123;
const RIGHT: u16 = 124;
const DOWN: u16 = 125;
const UP: u16 = 126;

pub struct Ivars {
    close: Option<Retained<Quiet>>,
    focused: Slot<bool>,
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

        #[unsafe(method(becomeFirstResponder))]
        fn gets_keyboard(&self) -> bool {
            self.ivars().focused.set(true);
            repaint(self);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(resignFirstResponder))]
        fn loses_keyboard(&self) -> bool {
            self.ivars().focused.set(false);
            repaint(self);
            unsafe { msg_send![super(self), resignFirstResponder] }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let step = match event.keyCode() {
                LEFT | UP => sel!(focusBefore:),
                RIGHT | DOWN => sel!(focusAfter:),
                _ => return unsafe { msg_send![super(self), keyDown: event] },
            };
            // SAFETY: the target implements both actions.
            unsafe { self.sendAction_to(Some(step), self.target().as_deref()) };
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
        let this = Self::alloc(mtm).set_ivars(Ivars {
            close,
            focused: Slot::default(),
        });
        // SAFETY: the signature of NSView's initializer. The target implements the action.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            this.setTarget(Some(target));
            this.setAction(Some(sel!(pressCell:)));
            this
        };
        this.setTitle(ns_string!(""));
        this.setBordered(false);
        this.setFocusRingType(NSFocusRingType::None);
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

    pub fn has_keyboard(&self) -> bool {
        self.ivars().focused.get()
    }

    /// Where the close button is in a tab that shows it.
    pub fn close_button(&self) -> Option<(NSRect, Touch)> {
        let close = self.ivars().close.as_ref()?;
        (!close.isHidden()).then(|| (close.frame(), close.touch()))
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
        let font = NSFont::systemFontOfSize_weight(theme::NOTE, NSFontWeightSemibold);
        let attributes =
            NSDictionary::from_slices(&[NSFontAttributeName], &[font.as_ref() as &AnyObject]);
        NSString::from_str(text).sizeWithAttributes(Some(&attributes))
    };
    let len = (written.width + 2.0 * f64::from(CHIP_PADDING)).ceil() + 1.0;
    NSSize::new(len.clamp(height, LONGEST_CHIP), height)
}

/// The color of a group for a menu or a button, which follows the look of the window.
pub fn chip_color(color: Color) -> Retained<NSColor> {
    theme::color(theme::group(color))
}

/// `Strip` paints what a person sees of `view`.
fn repaint(view: &NSControl) {
    if let Some(target) = view.target() {
        // SAFETY: the target implements the action.
        unsafe { view.sendAction_to(Some(sel!(repaint:)), Some(&target)) };
    }
}

define_class!(
    // SAFETY: NSButton has no subclassing requirements, and `Quiet` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Slot<Touch>]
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
            self.change(|touch| touch.hovered = true);
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.change(|touch| touch.hovered = false);
        }

        /// AppKit only comes back when the button of the mouse is up.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // What it does can take it away.
            let _this = self.retain();
            self.change(|touch| touch.pressed = true);
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            self.change(|touch| touch.pressed = false);
        }

        #[unsafe(method(becomeFirstResponder))]
        fn gets_keyboard(&self) -> bool {
            self.change(|touch| touch.focused = true);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(resignFirstResponder))]
        fn loses_keyboard(&self) -> bool {
            self.change(|touch| touch.focused = false);
            unsafe { msg_send![super(self), resignFirstResponder] }
        }

        /// The one that hides it paints again by itself.
        #[unsafe(method(viewDidHide))]
        fn hidden(&self) {
            self.ivars().take();
        }
    }
);

impl Quiet {
    pub fn name(&self, label: &str) {
        let label = NSString::from_str(label);
        self.setToolTip(Some(&label));
        self.setAccessibilityLabel(Some(&label));
    }

    pub fn new(
        label: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Slot::default());
        // SAFETY: the signature of NSView's initializer. The target implements the action.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            this.setTarget(Some(target));
            this.setAction(Some(action));
            this
        };
        this.setTitle(ns_string!(""));
        this.setBordered(false);
        this.setFocusRingType(NSFocusRingType::None);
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

    pub fn touch(&self) -> Touch {
        self.ivars().get()
    }

    fn change(&self, change: impl FnOnce(&mut Touch)) {
        let mut touch = self.ivars().get();
        change(&mut touch);
        self.ivars().set(touch);
        repaint(self);
    }
}
