//! The row with the address and its buttons.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::{
    NSEdgeInsets, NSNotification, NSNotificationCenter, NSObjectProtocol, NSPoint, NSRect,
    NSRectEdge, NSSize, NSString,
};

use crate::browser::Browser;
use crate::ui::button::show_hand;
use crate::ui::shape;
use crate::ui::theme;

pub const HEIGHT: f64 = 40.0;
const MARGIN: f64 = 8.0;
const GAP: f64 = 4.0;
/// How much of a popover is over the bar.
const INTO_BAR: f64 = 8.0;
const BUTTON: NSSize = NSSize::new(28.0, 28.0);
const BADGE_HEIGHT: f64 = 16.0;
/// Around the symbol of a button.
const RING_RADIUS: f64 = 8.5;
const RING_LINE: f64 = 2.0;

/// The views stay in the order that they have in `show`.
pub struct Bar(Retained<NSStackView>);

impl Bar {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let row = NSStackView::new(mtm);
        row.setSpacing(GAP);
        row.setEdgeInsets(NSEdgeInsets {
            top: 0.0,
            left: MARGIN,
            bottom: 0.0,
            right: MARGIN,
        });
        row.setFrameSize(NSSize::new(0.0, HEIGHT));
        let height = row.heightAnchor().constraintEqualToConstant(HEIGHT);
        height.setActive(true);
        Self(row)
    }

    pub fn view(&self) -> &NSView {
        &self.0
    }

    /// Only touches what changes, because the address may be in use.
    pub fn show(&self, views: &[Retained<NSView>]) {
        for old in self.0.arrangedSubviews() {
            if !views.contains(&old) {
                old.removeFromSuperview();
            }
        }
        for (index, view) in views.iter().enumerate() {
            if !self.0.arrangedSubviews().containsObject(view) {
                self.0.insertArrangedSubview_atIndex(view, index as isize);
            }
        }
    }
}

/// How far something is, around the symbol of a button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ring {
    /// Nobody knows how much there is.
    Unknown,
    /// From 0 to 1.
    Part(f64),
}

#[derive(Default)]
pub struct Ivars {
    badge: RefCell<String>,
    ring: Cell<Option<Ring>>,
    /// While its popover is open.
    is_open: Cell<bool>,
}

define_class!(
    // SAFETY: NSButton has no subclassing requirements, and `BarButton` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct BarButton;

    unsafe impl NSObjectProtocol for BarButton {}

    impl BarButton {
        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) {
            if self.ivars().is_open.get() {
                theme::color(theme::PRESSED).setFill();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), theme::RADIUS, theme::RADIUS).fill();
            }
            let _: () = unsafe { msg_send![super(self), drawRect: dirty] };
            self.draw_ring();
            self.draw_badge();
        }

        #[unsafe(method(intrinsicContentSize))]
        fn size(&self) -> NSSize {
            BUTTON
        }

        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            if self.isEnabled() {
                show_hand(self);
            }
        }

        #[unsafe(method(setEnabled:))]
        fn enable(&self, enabled: bool) {
            let changes = self.isEnabled() != enabled;
            let _: () = unsafe { msg_send![super(self), setEnabled: enabled] };
            if changes {
                let ink = if enabled { theme::TEXT } else { theme::OFF };
                self.setContentTintColor(Some(&theme::color(ink)));
            }
            if changes && let Some(window) = self.window() {
                window.invalidateCursorRectsForView(self);
            }
        }
    }
);

impl BarButton {
    pub fn new(target: Option<&AnyObject>, action: Sel, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        // SAFETY: the signature of NSView's initializer. The target implements the action.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            shape::veil(&this);
            this.setTarget(target);
            this.setAction(Some(action));
            this
        };
        this.setBezelStyle(NSBezelStyle::Toolbar);
        this.setShowsBorderOnlyWhileMouseInside(true);
        this.setImagePosition(NSCellImagePosition::ImageOnly);
        this.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        this.setContentTintColor(Some(&theme::color(theme::TEXT)));
        this
    }

    pub fn dress(&self, image: Option<&NSImage>, label: &NSString) {
        self.setImage(image);
        self.setToolTip(Some(label));
        self.setAccessibilityLabel(Some(label));
    }

    /// Nothing for an empty text.
    pub fn set_badge(&self, text: &str) {
        if self.ivars().badge.replace(text.into()) != text {
            NSView::setNeedsDisplay(self, true);
        }
    }

    pub fn badge(&self) -> String {
        self.ivars().badge.borrow().clone()
    }

    fn set_open(&self, is_open: bool) {
        self.ivars().is_open.set(is_open);
        let ink = if is_open { theme::ACCENT } else { theme::TEXT };
        self.setContentTintColor(Some(&theme::color(ink)));
        NSView::setNeedsDisplay(self, true);
    }

    /// The symbol of the button has to fit in it.
    pub fn set_ring(&self, ring: Option<Ring>) {
        if self.ivars().ring.replace(ring) != ring {
            NSView::setNeedsDisplay(self, true);
        }
    }

    fn draw_ring(&self) {
        let Some(ring) = self.ivars().ring.get() else {
            return;
        };
        let bounds = self.bounds().size;
        let center = NSPoint::new(bounds.width / 2.0, bounds.height / 2.0);
        let arc = |part: f64, color: &NSColor| {
            let path = NSBezierPath::bezierPath();
            // The button counts from the top, so this starts there and goes as a clock.
            path.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle(
                center,
                RING_RADIUS,
                -90.0,
                -90.0 + 360.0 * part,
            );
            path.setLineWidth(RING_LINE);
            path.setLineCapStyle(NSLineCapStyle::Round);
            color.setStroke();
            path.stroke();
        };
        arc(1.0, &theme::color(theme::LINE));
        if let Ring::Part(part) = ring {
            arc(part.clamp(0.02, 1.0), &theme::accent());
        }
    }

    fn draw_badge(&self) {
        let text = self.ivars().badge.borrow();
        if text.is_empty() {
            return;
        }
        let font = theme::bold(theme::NOTE);
        let text = NSString::from_str(&text);
        // SAFETY: the values have the types that these keys ask for.
        let attributes = unsafe {
            objc2_foundation::NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font.as_ref(), theme::on_accent().as_ref() as &AnyObject],
            )
        };
        let bounds = self.bounds().size;
        let written = unsafe { text.sizeWithAttributes(Some(&attributes)) };
        // The button can be narrower than any badge.
        let width = (written.width + 6.0).max(BADGE_HEIGHT).min(bounds.width);
        let place = NSPoint::new(bounds.width - width, 0.0);
        let rect = NSRect::new(place, NSSize::new(width, BADGE_HEIGHT));
        let radius = BADGE_HEIGHT / 2.0;
        theme::color(theme::ACCENT).setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
        let left = (width - written.width) / 2.0;
        let top = (BADGE_HEIGHT - written.height) / 2.0;
        let place = NSPoint::new(place.x + left, place.y + top);
        unsafe { text.drawAtPoint_withAttributes(place, Some(&attributes)) };
    }
}

/// What closes a popover of `browser`: any other place that a person touches, but no other app in an automated run.
pub fn closes_with(browser: &Browser) -> NSPopoverBehavior {
    if browser.is_automated() {
        NSPopoverBehavior::ApplicationDefined
    } else {
        NSPopoverBehavior::Transient
    }
}

/// Opens `popover` under a button. One that has just come has no size until the window places it, and AppKit opens nothing
/// under a button without a size.
pub fn open_under(popover: &NSPopover, button: &NSView) {
    if let Some(window) = button.window() {
        window.layoutIfNeeded();
    }
    let mut place = button.bounds();
    if let Some(button) = button.downcast_ref::<BarButton>() {
        // The tip goes into the bar, where no page can draw.
        place.size.height -= INTO_BAR;
        if !button.isFlipped() {
            place.origin.y += INTO_BAR;
        }
        button.set_open(true);
        let button = button.retain();
        let token = Rc::new(RefCell::new(None::<Retained<AnyObject>>));
        let own = token.clone();
        let closed = RcBlock::new(move |_: NonNull<NSNotification>| {
            button.set_open(false);
            if let Some(token) = own.take() {
                // SAFETY: the center gave it.
                unsafe { NSNotificationCenter::defaultCenter().removeObserver(&token) };
            }
        });
        // SAFETY: AppKit says it in the main thread.
        let watch = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSPopoverDidCloseNotification),
                Some(popover),
                None,
                &closed,
            )
        };
        // SAFETY: every observer is an object.
        token.replace(Some(unsafe { Retained::cast_unchecked(watch) }));
    }
    open_at(popover, place, button);
}

/// Opens `popover` under a place of `view`.
pub fn open_at(popover: &NSPopover, place: NSRect, view: &NSView) {
    let edge = if view.isFlipped() {
        NSRectEdge::MaxY
    } else {
        NSRectEdge::MinY
    };
    popover.showRelativeToRect_ofView_preferredEdge(place, view, edge);
}
