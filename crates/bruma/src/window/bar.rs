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
    NSAttributedString, NSDictionary, NSEdgeInsets, NSNotification, NSNotificationCenter,
    NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString, ns_string,
};

use crate::browser::Browser;
use crate::ui::button::HandButton;
use crate::ui::layout::{activate, popover_background};
use crate::ui::shape::VeilCell;
use crate::ui::theme;

pub const HEIGHT: f64 = 40.0;
const MARGIN: f64 = 8.0;
const GAP: f64 = 4.0;
const INTO_BAR: f64 = 8.0;
const BUTTON: NSSize = NSSize::new(28.0, 28.0);
const BADGE_HEIGHT: f64 = 16.0;
/// An extension can write anything in its badge.
const LONGEST_BADGE: f64 = 44.0;
const AROUND_BADGE: f64 = 4.0;
/// The symbol of a button leaves room around it, and the badge takes some.
const BADGE_OVER: f64 = 6.0;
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ring {
    Unknown,
    /// From 0 to 1.
    Part(f64),
}

#[derive(Default)]
pub struct Ivars {
    badge: RefCell<String>,
    ring: Cell<Option<Ring>>,
    is_open: Cell<bool>,
    /// The color of the symbol while nothing happens to the button. `TEXT` without one.
    rest: Cell<Option<theme::Ink>>,
}

define_class!(
    /// The symbol stays in its place when the button is wider for its badge.
    // SAFETY: NSButtonCell has no subclassing requirements, and `BarCell` does not implement `Drop`.
    #[unsafe(super(VeilCell))]
    #[thread_kind = MainThreadOnly]
    struct BarCell;

    impl BarCell {
        #[unsafe(method(drawImage:withFrame:inView:))]
        fn draw_image(&self, image: &NSImage, mut frame: NSRect, view: &NSView) {
            frame.origin.x = (BUTTON.width - frame.size.width) / 2.0;
            unsafe { msg_send![super(self), drawImage: image, withFrame: frame, inView: view] }
        }
    }
);

define_class!(
    // SAFETY: `HandButton` has no subclassing requirements, and `BarButton` does not implement `Drop`.
    #[unsafe(super(HandButton))]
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
            let badge = match self.badge_width() {
                0.0 => 0.0,
                width => width + 2.0 * AROUND_BADGE - BADGE_OVER,
            };
            NSSize::new(BUTTON.width + badge, BUTTON.height)
        }

        #[unsafe(method(setEnabled:))]
        fn enable(&self, enabled: bool) {
            let changes = self.isEnabled() != enabled;
            let _: () = unsafe { msg_send![super(self), setEnabled: enabled] };
            if changes {
                self.tint();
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
            let cell: Retained<BarCell> =
                msg_send![BarCell::alloc(mtm), initTextCell: ns_string!("")];
            this.setCell(Some(&cell));
            this.setTarget(target);
            this.setAction(Some(action));
            this
        };
        this.setFocusRingType(NSFocusRingType::None);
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

    /// With a symbol of the system. Nothing changes while the label is the same.
    pub fn dress_with(&self, symbol: &str, label: &NSString) {
        if self.toolTip().as_deref() == Some(label) {
            return;
        }
        let symbol = NSString::from_str(symbol);
        let image =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&symbol, Some(label));
        self.dress(image.as_deref(), label);
    }

    pub fn set_badge(&self, text: &str) {
        if self.ivars().badge.replace(text.into()) != text {
            let value = (!text.is_empty()).then(|| NSString::from_str(text));
            // SAFETY: the value of an element can be a string.
            unsafe { self.setAccessibilityValue(value.as_deref().map(AsRef::as_ref)) };
            self.invalidateIntrinsicContentSize();
            NSView::setNeedsDisplay(self, true);
        }
    }

    pub fn badge(&self) -> String {
        self.ivars().badge.borrow().clone()
    }

    fn set_open(&self, is_open: bool) {
        self.ivars().is_open.set(is_open);
        self.tint();
        NSView::setNeedsDisplay(self, true);
    }

    pub fn set_rest(&self, ink: theme::Ink) {
        if self.ivars().rest.replace(Some(ink)) != Some(ink) {
            self.tint();
        }
    }

    fn tint(&self) {
        let iv = self.ivars();
        let ink = if iv.is_open.get() {
            theme::ACCENT
        } else if self.isEnabled() {
            iv.rest.get().unwrap_or(theme::TEXT)
        } else {
            theme::OFF
        };
        self.setContentTintColor(Some(&theme::color(ink)));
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
        let center = NSPoint::new(BUTTON.width / 2.0, bounds.height / 2.0);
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

    fn written_badge(&self) -> Option<Retained<NSAttributedString>> {
        let text = self.ivars().badge.borrow();
        let font = theme::bold(theme::NOTE);
        // SAFETY: the values have the types that these keys ask for.
        let attributes = unsafe {
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font.as_ref(), theme::on_accent().as_ref() as &AnyObject],
            )
        };
        if text.is_empty() {
            return None;
        }
        let width = |shown: &str| {
            // SAFETY: as above.
            unsafe {
                NSAttributedString::new_with_attributes(&NSString::from_str(shown), &attributes)
            }
            .size()
            .width
        };
        let limit = LONGEST_BADGE - 8.0;
        let mut shown = text.clone();
        if width(&shown) > limit {
            let chars: Vec<char> = text.chars().collect();
            let mut keep = chars.len().saturating_sub(1);
            loop {
                let candidate: String = chars[..keep].iter().collect();
                shown = format!("{candidate}…");
                if keep == 0 || width(&shown) <= limit {
                    break;
                }
                keep -= 1;
            }
        }
        // SAFETY: as above.
        Some(unsafe {
            NSAttributedString::new_with_attributes(&NSString::from_str(&shown), &attributes)
        })
    }

    fn badge_width(&self) -> f64 {
        self.written_badge().map_or(0.0, |text| {
            (text.size().width + 8.0)
                .ceil()
                .clamp(BADGE_HEIGHT, LONGEST_BADGE)
        })
    }

    fn draw_badge(&self) {
        let Some(text) = self.written_badge() else {
            return;
        };
        let (bounds, written) = (self.bounds().size, text.size());
        let width = self.badge_width();
        let place = NSPoint::new(
            bounds.width - AROUND_BADGE - width,
            (bounds.height - BADGE_HEIGHT) / 2.0,
        );
        let rect = NSRect::new(place, NSSize::new(width, BADGE_HEIGHT));
        let radius = BADGE_HEIGHT / 2.0;
        theme::color(theme::ACCENT).setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
        let left = (width - written.width) / 2.0;
        let top = (BADGE_HEIGHT - written.height) / 2.0;
        let place = NSPoint::new(place.x + left, place.y + top);
        text.drawAtPoint(place);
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

/// Makes `content` what `popover` shows, `width` wide.
pub fn put_in(popover: &NSPopover, content: &NSView, width: f64, browser: &Browser) {
    let mtm = browser.mtm();
    let back = popover_background(mtm);
    back.addSubview(content);
    activate(&[
        content
            .topAnchor()
            .constraintEqualToAnchor(&back.topAnchor()),
        content
            .leadingAnchor()
            .constraintEqualToAnchor(&back.leadingAnchor()),
        content.widthAnchor().constraintEqualToConstant(width),
    ]);
    let controller = NSViewController::new(mtm);
    controller.setView(&back);
    popover.setContentViewController(Some(&controller));
    popover.setBehavior(closes_with(browser));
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

pub fn open_at(popover: &NSPopover, place: NSRect, view: &NSView) {
    let edge = if view.isFlipped() {
        NSRectEdge::MaxY
    } else {
        NSRectEdge::MinY
    };
    let screen = NSWorkspace::sharedWorkspace();
    popover.setAnimates(!screen.accessibilityDisplayShouldReduceMotion());
    popover.showRelativeToRect_ofView_preferredEdge(place, view, edge);
}
