//! The shapes of the buttons that are not of the system.

use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;

use super::theme;

fn fill(rect: NSRect, radius: f64, color: &NSColor) {
    color.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
}

define_class!(
    /// The shape of a button that only has one under the mouse.
    // SAFETY: NSButtonCell has no subclassing requirements, and `VeilCell` does not implement `Drop`.
    #[unsafe(super(NSButtonCell))]
    #[thread_kind = MainThreadOnly]
    struct VeilCell;

    impl VeilCell {
        #[unsafe(method(drawBezelWithFrame:inView:))]
        fn draw_bezel(&self, frame: NSRect, _view: &NSView) {
            let ink = if self.isHighlighted() { theme::PRESSED } else { theme::VEIL };
            fill(frame, theme::RADIUS, &theme::color(ink));
        }
    }
);

define_class!(
    /// The shape of a button inside something that has another one, so it is always there.
    // SAFETY: NSButtonCell has no subclassing requirements, and `PlateCell` does not implement `Drop`.
    #[unsafe(super(NSButtonCell))]
    #[thread_kind = MainThreadOnly]
    struct PlateCell;

    impl PlateCell {
        #[unsafe(method(drawBezelWithFrame:inView:))]
        fn draw_bezel(&self, frame: NSRect, _view: &NSView) {
            fill(frame, theme::SMALL_RADIUS, &theme::color(theme::CARD));
            if self.isHighlighted() {
                fill(frame, theme::SMALL_RADIUS, &theme::color(theme::PRESSED));
            }
        }
    }
);

/// Has to come before anything else that the button gets, because all of it lives in its cell.
pub fn veil(button: &NSButton) {
    // SAFETY: the signature of NSCell's initializer for text.
    let cell: Retained<VeilCell> =
        unsafe { msg_send![VeilCell::alloc(button.mtm()), initTextCell: ns_string!("")] };
    button.setCell(Some(&cell));
}

/// As `veil`.
pub fn plate(button: &NSButton) {
    // SAFETY: the signature of NSCell's initializer for text.
    let cell: Retained<PlateCell> =
        unsafe { msg_send![PlateCell::alloc(button.mtm()), initTextCell: ns_string!("")] };
    button.setCell(Some(&cell));
}
