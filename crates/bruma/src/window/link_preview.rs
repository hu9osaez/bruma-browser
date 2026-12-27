//! The address of the link under the pointer, in a corner at the bottom of the page. It is in the window only meanwhile.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::WKWebView;

use bruma_core::address::{with_end_of_host, without_password};

use crate::browser::Browser;
use crate::page::tab;
use crate::ui::layout::label;

const HEIGHT: f64 = 22.0;
const PADDING: f64 = 6.0;
const RADIUS: f64 = 6.0;
/// Of an address, in characters. A page can write megabytes in a link, and nobody sees more than this.
const LONGEST: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Corner {
    Left,
    Right,
}

define_class!(
    /// The text of its label is all that it knows.
    // SAFETY: NSView has no subclassing requirements, and `LinkPreview` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<NSTextField>]
    pub struct LinkPreview;

    impl LinkPreview {
        /// Only the sides that are inside of the page have a border, and only the corner between them is round.
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            let NSSize { width, height } = self.bounds().size;
            let left = match self.corner() {
                Corner::Left => -RADIUS,
                Corner::Right => 0.5,
            };
            let shape = NSRect::new(
                NSPoint::new(left, -RADIUS),
                NSSize::new(width + RADIUS - 0.5, height + RADIUS - 0.5),
            );
            let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(shape, RADIUS, RADIUS);
            NSColor::windowBackgroundColor().setFill();
            shape.fill();
            NSColor::separatorColor().setStroke();
            shape.stroke();
        }

        /// The mouse is for the page.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

impl LinkPreview {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let text = label("", &NSFont::systemFontOfSize(11.0), mtm);
        text.setAccessibilityElement(false);
        let this = Self::alloc(mtm).set_ivars(text);
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setClipsToBounds(true);
        this.setAccessibilityElement(false);
        this.addSubview(this.ivars());
        this
    }

    /// `page` and `pointer` are in the points of `around`, which holds the page.
    fn show(&self, address: &str, around: &NSView, page: NSRect, pointer: NSPoint) {
        let text = self.ivars();
        let widest = (page.size.width * 2.0 / 3.0).floor() - 2.0 * PADDING;
        let write = |address: &str| {
            text.setStringValue(&NSString::from_str(address));
            // The intrinsic size leaves out the margins of the label.
            text.sizeToFit();
            text.frame().size
        };
        let cut = with_end_of_host(address, |start| write(start).width <= widest);
        let NSSize { width, height } = write(cut.as_deref().unwrap_or(address));
        let width = width.min(widest).ceil();
        let (frame, corner) = place(page, width + 2.0 * PADDING, pointer);
        let side = match corner {
            Corner::Left => NSAutoresizingMaskOptions::ViewMaxXMargin,
            Corner::Right => NSAutoresizingMaskOptions::ViewMinXMargin,
        };
        self.setAutoresizingMask(side | NSAutoresizingMaskOptions::ViewMaxYMargin);
        self.setFrame(frame);
        let bottom = ((HEIGHT - height) / 2.0).floor();
        text.setFrame(NSRect::new(
            NSPoint::new(PADDING, bottom),
            NSSize::new(width, height),
        ));
        self.setNeedsDisplay(true);
        // SAFETY: nobody keeps the view above.
        if unsafe { self.superview() }.is_none() {
            around.addSubview(self);
        }
    }

    fn corner(&self) -> Corner {
        let moves = NSAutoresizingMaskOptions::ViewMinXMargin;
        if self.autoresizingMask().contains(moves) {
            Corner::Right
        } else {
            Corner::Left
        }
    }

    /// For an automated run: what it says, and whether it is at the right. `None` while it is not in the window.
    pub fn shown(&self) -> Option<(String, bool)> {
        // SAFETY: as above.
        unsafe { self.superview() }?;
        let text = self.ivars().stringValue().to_string();
        Some((text, self.corner() == Corner::Right))
    }
}

/// At the left, unless the pointer is there: it would be on what the person is looking at.
fn place(page: NSRect, width: f64, pointer: NSPoint) -> (NSRect, Corner) {
    let mut frame = NSRect::new(page.origin, NSSize::new(width, HEIGHT));
    let is_over = (frame.min().x..=frame.max().x).contains(&pointer.x)
        && (frame.min().y..=frame.max().y).contains(&pointer.y);
    if !is_over {
        return (frame, Corner::Left);
    }
    frame.origin.x = page.max().x - width;
    (frame, Corner::Right)
}

impl Browser {
    /// WebKit says it whenever the pointer moves in a page or in an article. `element` is what is under it.
    pub fn pointer_moved(&self, view: &WKWebView, element: &AnyObject) {
        // SAFETY: `_WKHitTestResult` has it.
        let link: Option<Retained<NSURL>> = unsafe { msg_send![element, absoluteLinkURL] };
        // It may come late, from a tab that is not in front any more.
        let front = self.front_page().map(|page| self.view_of(&page));
        if front.as_deref() != Some(view) {
            return;
        }
        let around = self.column().page_area();
        // In full screen WebKit has the page in a window of its own.
        // SAFETY: nobody keeps the view above.
        let is_here = unsafe { view.superview() }.is_some_and(|above| *above == *around);
        let Some(link) = link.filter(|_| is_here) else {
            return self.hide_link();
        };
        let address = without_password(&tab::text(Some(&link)).to_string());
        let address: String = address.chars().take(LONGEST).collect();
        let pointer = self.window().mouseLocationOutsideOfEventStream();
        let pointer = around.convertPoint_fromView(pointer, None);
        let preview = self
            .link_preview()
            .get_or_init(|| LinkPreview::new(self.mtm()));
        preview.show(&address, around, view.frame(), pointer);
    }

    pub fn hide_link(&self) {
        if let Some(preview) = self.link_preview().get() {
            preview.removeFromSuperview();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_away_from_the_pointer_and_stays_in_the_page() {
        // The inspector is below the page, and a column at its left.
        let page = NSRect::new(NSPoint::new(100.0, 50.0), NSSize::new(600.0, 400.0));
        let at = |x, y| {
            let (frame, corner) = place(page, 200.0, NSPoint::new(x, y));
            assert_eq!(frame.size, NSSize::new(200.0, HEIGHT));
            (frame.origin.x, frame.origin.y, corner)
        };
        let (left, right) = ((100.0, 50.0, Corner::Left), (500.0, 50.0, Corner::Right));
        assert_eq!(at(400.0, 300.0), left);
        assert_eq!(at(150.0, 60.0), right);
        // Next to it, and over what it would cover at the other side.
        assert_eq!(at(150.0, 73.0), left);
        assert_eq!(at(301.0, 60.0), left);
        assert_eq!(at(600.0, 60.0), left);
    }
}
