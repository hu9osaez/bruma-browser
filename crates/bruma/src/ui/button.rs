//! Controls that show the hand while the mouse is over them, as a link does.

use crate::ui::shape;
use crate::ui::theme;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;

/// Makes a class that is the same as `$parent`, with the hand while it is enabled.
macro_rules! with_hand {
    ($(#[$text:meta])* $name:ident: $parent:ty) => {
        define_class!(
            $(#[$text])*
            // SAFETY: the parent has no subclassing requirements, and the class does not implement `Drop`.
            #[unsafe(super($parent))]
            #[thread_kind = MainThreadOnly]
            pub struct $name;

            impl $name {
                #[unsafe(method(resetCursorRects))]
                fn hand(&self) {
                    if self.isEnabled() {
                        show_hand(self);
                    }
                }

                #[unsafe(method(becomeFirstResponder))]
                fn gets_keyboard(&self) -> bool {
                    NSView::setNeedsDisplay(self, true);
                    unsafe { msg_send![super(self), becomeFirstResponder] }
                }

                #[unsafe(method(resignFirstResponder))]
                fn loses_keyboard(&self) -> bool {
                    NSView::setNeedsDisplay(self, true);
                    unsafe { msg_send![super(self), resignFirstResponder] }
                }

                #[unsafe(method(setEnabled:))]
                fn enable(&self, enabled: bool) {
                    let changes = self.isEnabled() != enabled;
                    let _: () = unsafe { msg_send![super(self), setEnabled: enabled] };
                    if changes && let Some(window) = self.window() {
                        window.invalidateCursorRectsForView(self);
                    }
                }
            }
        );

        impl $name {
            pub fn empty(mtm: MainThreadMarker) -> Retained<Self> {
                let new: Allocated<Self> = Self::alloc(mtm);
                // SAFETY: the signature of NSView's designated initializer.
                unsafe { msg_send![new, initWithFrame: NSRect::ZERO] }
            }
        }
    };
}

with_hand!(HandButton: NSButton);
with_hand!(HandSwitch: NSSwitch);
with_hand!(HandPopUp: NSPopUpButton);
with_hand!(HandSegments: NSSegmentedControl);

/// For the `resetCursorRects` of whatever can be pressed.
pub fn show_hand(view: &NSView) {
    view.addCursorRect_cursor(view.visibleRect(), &NSCursor::pointingHandCursor());
}

impl HandButton {
    pub fn new(
        title: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let button = Self::empty(mtm);
        button.setTitle(&NSString::from_str(title));
        button.setBezelStyle(NSBezelStyle::Push);
        button.aim(target, action);
        button
    }

    /// The one that most people want: Return presses it, and it has the color of the system.
    pub fn main(
        title: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let button = Self::new(title, target, action, mtm);
        button.setKeyEquivalent(ns_string!("\r"));
        button
    }

    /// Text without a border, with the color of a link.
    pub fn link(
        title: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let button = Self::new(title, target, action, mtm);
        button.setBordered(false);
        button.setContentTintColor(Some(&theme::accent()));
        button
    }

    /// As a line of a menu: the text at the left, and a border while the mouse is over it.
    pub fn wide(
        title: &str,
        image: Option<&NSImage>,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let button = Self::empty(mtm);
        shape::veil(&button);
        button.setTitle(&NSString::from_str(title));
        button.aim(target, action);
        button.setBezelStyle(NSBezelStyle::Toolbar);
        button.setShowsBorderOnlyWhileMouseInside(true);
        button.setAlignment(NSTextAlignment::Left);
        button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        button.setContentTintColor(Some(&theme::text()));
        if let Some(image) = image {
            button.setImage(Some(image));
            button.setImagePosition(NSCellImagePosition::ImageLeading);
            button.setImageHugsTitle(true);
        }
        for (priority, set) in [NSLayoutPriorityDefaultLow; 2].into_iter().zip([
            NSView::setContentHuggingPriority_forOrientation,
            NSView::setContentCompressionResistancePriority_forOrientation,
        ]) {
            set(&button, priority, NSLayoutConstraintOrientation::Horizontal);
        }
        button
    }

    /// Only a symbol, which `label` names for who does not see it.
    pub fn symbol(
        symbol: &str,
        label: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let button = Self::empty(mtm);
        button.become_symbol(symbol, label, target, action);
        button
    }

    /// For one that existed before its target.
    pub fn become_symbol(&self, symbol: &str, label: &str, target: &AnyObject, action: Sel) {
        let button = self;
        shape::veil(button);
        button.setContentTintColor(Some(&theme::text()));
        let label = NSString::from_str(label);
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            Some(&label),
        );
        button.setImage(image.as_deref());
        button.setTitle(&NSString::new());
        button.setImagePosition(NSCellImagePosition::ImageOnly);
        button.setBezelStyle(NSBezelStyle::Toolbar);
        button.setShowsBorderOnlyWhileMouseInside(true);
        button.setToolTip(Some(&label));
        button.setAccessibilityLabel(Some(&label));
        button.aim(target, action);
    }

    pub fn checkbox(
        title: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        Self::choice(NSButtonType::Switch, title, target, action, mtm)
    }

    /// Turning it on turns off the others with the same action in the same view.
    pub fn radio(
        title: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        Self::choice(NSButtonType::Radio, title, target, action, mtm)
    }

    fn choice(
        kind: NSButtonType,
        title: &str,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let button = Self::empty(mtm);
        button.setButtonType(kind);
        button.setTitle(&NSString::from_str(title));
        button.aim(target, action);
        button
    }

    /// `target` has to implement `action`.
    pub fn aim(&self, target: &AnyObject, action: Sel) {
        // SAFETY: who makes the button says that `target` implements `action`.
        unsafe {
            self.setTarget(Some(target));
            self.setAction(Some(action));
        }
    }
}

impl HandSwitch {
    /// `label` says what it turns on.
    pub fn new(
        label: &str,
        on: bool,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let switch = Self::empty(mtm);
        switch.setControlSize(NSControlSize::Small);
        switch.setState(if on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        switch.setAccessibilityLabel(Some(&NSString::from_str(label)));
        // SAFETY: as in `HandButton`.
        unsafe {
            switch.setTarget(Some(target));
            switch.setAction(Some(action));
        }
        switch
    }
}

impl HandSegments {
    pub fn new(
        labels: &[&str],
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let control = Self::empty(mtm);
        control.setSegmentCount(labels.len() as NSInteger);
        for (index, label) in labels.iter().enumerate() {
            control.setLabel_forSegment(&NSString::from_str(label), index as NSInteger);
        }
        control.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
        // SAFETY: as in `HandButton`.
        unsafe {
            control.setTarget(Some(target));
            control.setAction(Some(action));
        }
        control
    }
}

impl HandPopUp {
    pub fn new(
        titles: impl IntoIterator<Item = impl AsRef<str>>,
        target: &AnyObject,
        action: Sel,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let choice = Self::empty(mtm);
        for title in titles {
            choice.addItemWithTitle(&NSString::from_str(title.as_ref()));
        }
        // SAFETY: as in `HandButton`.
        unsafe {
            choice.setTarget(Some(target));
            choice.setAction(Some(action));
        }
        choice
    }
}
