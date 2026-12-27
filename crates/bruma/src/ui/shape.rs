//! The shapes of the buttons that are not of the system.

use std::ptr;

use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;

use super::theme;

/// What the arrow of a `PlateCell` takes after its text.
pub const ARROW: f64 = 18.0;

fn fill(rect: NSRect, radius: f64, color: &NSColor) {
    color.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
}

fn radius_of(rect: NSRect) -> f64 {
    if rect.size.height < 28.0 {
        theme::SMALL_RADIUS
    } else {
        theme::RADIUS
    }
}

/// Inside `rect`, around what has the keyboard.
pub fn draw_ring(rect: NSRect, radius: f64) {
    let half = theme::RING / 2.0;
    let rect = NSInsetRect(rect, half, half);
    let ring =
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius - half, radius - half);
    ring.setLineWidth(theme::RING);
    theme::accent().setStroke();
    ring.stroke();
}

pub fn has_keyboard(view: &NSView) -> bool {
    let first = view.window().and_then(|window| window.firstResponder());
    first.is_some_and(|first| ptr::addr_eq(&*first, view))
}

define_class!(
    /// The shape of a button that only has one under the mouse.
    // SAFETY: NSButtonCell has no subclassing requirements, and `VeilCell` does not implement `Drop`.
    #[unsafe(super(NSButtonCell))]
    #[thread_kind = MainThreadOnly]
    pub struct VeilCell;

    impl VeilCell {
        #[unsafe(method(drawBezelWithFrame:inView:))]
        fn draw_bezel(&self, frame: NSRect, _view: &NSView) {
            let ink = if self.isHighlighted() { theme::PRESSED } else { theme::VEIL };
            fill(frame, radius_of(frame), &theme::color(ink));
        }

        #[unsafe(method(drawWithFrame:inView:))]
        fn draw(&self, frame: NSRect, view: &NSView) {
            let _: () = unsafe { msg_send![super(self), drawWithFrame: frame, inView: view] };
            if has_keyboard(view) {
                draw_ring(frame, radius_of(frame));
            }
        }
    }
);

define_class!(
    /// The shape of a button that opens a menu inside something that has another shape, so it is always there.
    // SAFETY: NSButtonCell has no subclassing requirements, and `PlateCell` does not implement `Drop`.
    #[unsafe(super(NSButtonCell))]
    #[thread_kind = MainThreadOnly]
    struct PlateCell;

    impl PlateCell {
        #[unsafe(method(drawBezelWithFrame:inView:))]
        fn draw_bezel(&self, frame: NSRect, _view: &NSView) {
            let ink = if self.isHighlighted() { theme::PRESSED } else { theme::VEIL };
            fill(frame, theme::SMALL_RADIUS, &theme::color(ink));
        }

        #[unsafe(method(drawWithFrame:inView:))]
        fn draw(&self, frame: NSRect, view: &NSView) {
            fill(frame, theme::SMALL_RADIUS, &theme::color(theme::CARD));
            let _: () = unsafe { msg_send![super(self), drawWithFrame: frame, inView: view] };
            draw_arrow(frame, view.isFlipped());
            if has_keyboard(view) {
                draw_ring(frame, theme::SMALL_RADIUS);
            }
        }

        /// A text that does not fit ends before the arrow.
        #[unsafe(method(drawTitle:withFrame:inView:))]
        fn draw_title(&self, title: &NSAttributedString, mut frame: NSRect, view: &NSView) -> NSRect {
            let end = view.bounds().size.width - ARROW;
            frame.size.width = frame.size.width.min(end - frame.origin.x);
            unsafe { msg_send![super(self), drawTitle: title, withFrame: frame, inView: view] }
        }
    }
);

/// Down, at the end of `rect`.
fn draw_arrow(rect: NSRect, is_flipped: bool) {
    let middle = NSPoint::new(
        rect.origin.x + rect.size.width - ARROW + 5.0,
        rect.origin.y + rect.size.height / 2.0,
    );
    let tall = if is_flipped { 1.5 } else { -1.5 };
    let arrow = NSBezierPath::bezierPath();
    for (index, (x, y)) in [(-3.0, -tall), (0.0, tall), (3.0, -tall)]
        .into_iter()
        .enumerate()
    {
        let point = NSPoint::new(middle.x + x, middle.y + y);
        match index {
            0 => arrow.moveToPoint(point),
            _ => arrow.lineToPoint(point),
        }
    }
    arrow.setLineWidth(1.5);
    arrow.setLineCapStyle(NSLineCapStyle::Round);
    arrow.setLineJoinStyle(NSLineJoinStyle::Round);
    theme::text().setStroke();
    arrow.stroke();
}

/// Has to come before anything else that the button gets, because all of it lives in its cell.
pub fn veil(button: &NSButton) {
    // SAFETY: the signature of NSCell's initializer for text.
    let cell: Retained<VeilCell> =
        unsafe { msg_send![VeilCell::alloc(button.mtm()), initTextCell: ns_string!("")] };
    button.setCell(Some(&cell));
    button.setFocusRingType(NSFocusRingType::None);
}

/// As `veil`.
pub fn plate(button: &NSButton) {
    // SAFETY: the signature of NSCell's initializer for text.
    let cell: Retained<PlateCell> =
        unsafe { msg_send![PlateCell::alloc(button.mtm()), initTextCell: ns_string!("")] };
    button.setCell(Some(&cell));
    button.setFocusRingType(NSFocusRingType::None);
}
