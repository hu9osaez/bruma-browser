//! What the strip is made of: a tab or the chip of a group, and a button that only has a shape under the pointer.

use std::cell::{Cell as Slot, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::palette::{self, Rgb};
use crate::tabs::Color;

const RADIUS: f64 = 8.0;
/// From the edge of a tab or a chip to its text.
const PADDING: f64 = 10.0;
const CHIP_PADDING: f64 = 8.0;
const CHIP_FONT: f64 = 11.0;
const CLOSE: f64 = 18.0;
const CLOSE_INSET: f64 = 5.0;
/// Fainter than the other tabs, and still stronger than a disabled control.
const ASLEEP_ALPHA: f64 = 0.75;
/// A chip is never longer, whatever the name.
const LONGEST_CHIP: f64 = 160.0;
/// The one of a group without a name.
const ROUND_CHIP: f64 = 16.0;

/// How a cell looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub text: Retained<NSString>,
    /// `None` for a tab.
    pub color: Option<Color>,
    pub active: bool,
    pub asleep: bool,
    pub hovered: bool,
    /// It follows the pointer over the others.
    pub lifted: bool,
    /// With a line between it and the one before.
    pub divided: bool,
}

pub struct Ivars {
    face: RefCell<Face>,
    close: Option<Retained<Quiet>>,
    /// Where it is, or where it is going.
    target: Slot<Option<NSRect>>,
}

define_class!(
    /// A button for the keyboard and VoiceOver. The strip takes the clicks, because they can be the start of a drag.
    // SAFETY: NSButton has no subclassing requirements, and `Cell` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Cell;

    unsafe impl NSObjectProtocol for Cell {}

    impl Cell {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            let face = self.ivars().face.borrow().clone();
            match face.color {
                Some(color) => self.draw_chip(&face, color),
                None => self.draw_tab(&face),
            }
        }

        /// The title bar would mix the color of a chip with what is behind it, and its text has to be read.
        #[unsafe(method(allowsVibrancy))]
        fn allows_vibrancy(&self) -> bool {
            false
        }

        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus(&self) {
            fill(self.bounds(), RADIUS);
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
            self.place_close();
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
            face: RefCell::default(),
            close,
            target: Slot::default(),
        });
        // SAFETY: the signature of NSView's initializer. The target implements the action.
        let this: Retained<Self> = unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            this.setTarget(Some(target));
            this.setAction(Some(sel!(pressCell:)));
            this
        };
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

    /// Where its close button is, for a tab that shows it at `frame`.
    pub fn close_in(&self, frame: NSRect) -> Option<NSRect> {
        let close = self.ivars().close.as_ref()?;
        let mut own = close_frame(frame.size);
        own.origin.x += frame.origin.x;
        own.origin.y += frame.origin.y;
        (!close.isHidden()).then_some(own)
    }

    pub fn wear(&self, face: Face) {
        if *self.ivars().face.borrow() == face {
            return;
        }
        self.setAlphaValue(if face.asleep { ASLEEP_ALPHA } else { 1.0 });
        if let Some(close) = &self.ivars().close {
            close.setHidden(!(face.active || face.hovered));
            // SAFETY: assistive apps expect a number as the value of a tab.
            unsafe { self.setAccessibilityValue(Some(&NSNumber::new_bool(face.active))) };
        }
        self.ivars().face.replace(face);
        NSView::setNeedsDisplay(self, true);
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

    /// Goes to `frame` in the time of the animation in course, if there is one. A new one is there at once.
    pub fn go(&self, frame: NSRect) {
        if self.ivars().target.replace(Some(frame)) != Some(frame) || self.isHidden() {
            if self.isHidden() || self.frame().size.width == 0.0 {
                self.setHidden(false);
                self.setFrame(frame);
            } else {
                self.animator().setFrame(frame);
            }
        }
    }

    fn place_close(&self) {
        if let Some(close) = &self.ivars().close {
            close.setFrame(close_frame(self.bounds().size));
        }
    }

    fn draw_tab(&self, face: &Face) {
        let bounds = self.bounds();
        if face.lifted {
            NSColor::windowBackgroundColor().setFill();
            fill(bounds, RADIUS);
        }
        if face.active {
            tint(0.1, 0.18).setFill();
            fill(bounds, RADIUS);
        } else if face.hovered || face.lifted {
            tint(0.05, 0.08).setFill();
            fill(bounds, RADIUS);
        }
        if face.divided {
            NSColor::tertiaryLabelColor().setFill();
            NSBezierPath::fillRect(NSRect::new(
                NSPoint::new(0.0, 7.0),
                NSSize::new(1.0, bounds.size.height - 14.0),
            ));
        }
        let color = if face.active {
            NSColor::labelColor()
        } else {
            NSColor::secondaryLabelColor()
        };
        let has_close = face.active || face.hovered;
        let end = if has_close {
            CLOSE + CLOSE_INSET + 2.0
        } else {
            PADDING
        };
        let mut room = bounds;
        room.origin.x += PADDING;
        room.size.width = (bounds.size.width - PADDING - end).max(0.0);
        write(&face.text, &tab_font(), &color, room);
    }

    fn draw_chip(&self, face: &Face, color: Color) {
        let bounds = self.bounds();
        chip_color(color).setFill();
        fill(bounds, bounds.size.height.min(bounds.size.width) / 2.0);
        if face.hovered {
            ink_color(color).colorWithAlphaComponent(0.12).setFill();
            fill(bounds, bounds.size.height.min(bounds.size.width) / 2.0);
        }
        let mut room = bounds;
        room.origin.x += CHIP_PADDING;
        room.size.width = (room.size.width - 2.0 * CHIP_PADDING).max(0.0);
        write(&face.text, &chip_font(), &ink_color(color), room);
    }
}

fn close_frame(tab: NSSize) -> NSRect {
    let left = tab.width - CLOSE - CLOSE_INSET;
    let top = ((tab.height - CLOSE) / 2.0).floor();
    NSRect::new(NSPoint::new(left, top), NSSize::new(CLOSE, CLOSE))
}

/// The size of a chip with this text.
pub fn chip_size(text: &NSString, height: f64) -> NSSize {
    if text.is_empty() {
        return NSSize::new(ROUND_CHIP, ROUND_CHIP);
    }
    // SAFETY: the value has the type that the key asks for.
    let attributes = unsafe {
        NSDictionary::from_slices(
            &[NSFontAttributeName],
            &[chip_font().as_ref() as &AnyObject],
        )
    };
    let written = unsafe { text.sizeWithAttributes(Some(&attributes)) };
    let len = (written.width + 2.0 * CHIP_PADDING).ceil() + 1.0;
    NSSize::new(len.clamp(height, LONGEST_CHIP), height)
}

/// The color of a group, which follows the look of the window.
pub fn chip_color(color: Color) -> Retained<NSColor> {
    dynamic(move |dark| palette::color(color, dark))
}

/// For the text on that color.
pub fn ink_color(color: Color) -> Retained<NSColor> {
    dynamic(move |dark| palette::ink(palette::color(color, dark)))
}

/// Makes what is behind darker in a light window, and lighter in a dark one. The fills of the system are lost in a title bar.
fn tint(light: f64, dark: f64) -> Retained<NSColor> {
    shaded(move |is_dark| {
        if is_dark {
            (Rgb([1.0; 3]), dark)
        } else {
            (Rgb([0.0; 3]), light)
        }
    })
}

fn dynamic(rgb: impl Fn(bool) -> Rgb + 'static) -> Retained<NSColor> {
    shaded(move |dark| (rgb(dark), 1.0))
}

/// With its opacity.
fn shaded(rgb: impl Fn(bool) -> (Rgb, f64) + 'static) -> Retained<NSColor> {
    let provider = RcBlock::new(move |look: std::ptr::NonNull<NSAppearance>| {
        // SAFETY: AppKit passes a valid appearance, and the names are its own.
        let dark = unsafe {
            let names = NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]);
            let best = look.as_ref().bestMatchFromAppearancesWithNames(&names);
            best.is_some_and(|name| *name == *NSAppearanceNameDarkAqua)
        };
        let (Rgb([r, g, b]), alpha) = rgb(dark);
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, alpha);
        std::ptr::NonNull::new(Retained::autorelease_return(color)).expect("a color")
    });
    // SAFETY: the block returns a color.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
}

fn tab_font() -> Retained<NSFont> {
    NSFont::systemFontOfSize(12.0)
}

fn chip_font() -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(CHIP_FONT, unsafe { NSFontWeightSemibold })
}

fn fill(rect: NSRect, radius: f64) {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
}

/// One line in the middle of the height, cut with dots.
fn write(text: &NSString, font: &NSFont, color: &NSColor, mut room: NSRect) {
    let style = NSMutableParagraphStyle::new();
    style.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    // SAFETY: the values have the types that these keys ask for.
    unsafe {
        let attributes = NSDictionary::from_slices(
            &[
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSParagraphStyleAttributeName,
            ],
            &[font.as_ref() as &AnyObject, color.as_ref(), style.as_ref()],
        );
        let height = text.sizeWithAttributes(Some(&attributes)).height;
        room.origin.y += ((room.size.height - height) / 2.0).floor();
        room.size.height = height;
        text.drawInRect_withAttributes(room, Some(&attributes));
    }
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
        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) {
            if self.ivars().hovered.get() {
                tint(0.08, 0.12).setFill();
                let bounds = self.bounds();
                fill(bounds, RADIUS.min(bounds.size.height / 2.0));
            }
            NSGraphicsContext::saveGraphicsState_class();
            if !self.title().is_empty() {
                // The symbol starts where the text of a tab does.
                let inset = NSAffineTransform::transform();
                inset.translateXBy_yBy(PADDING, 0.0);
                inset.concat();
            }
            let _: () = unsafe { msg_send![super(self), drawRect: dirty] };
            NSGraphicsContext::restoreGraphicsState_class();
        }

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

        #[unsafe(method(viewDidHide))]
        fn hidden(&self) {
            self.hover(false);
        }
    }
);

impl Quiet {
    pub fn new(
        symbol: &str,
        label: &str,
        points: f64,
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
        let label = NSString::from_str(label);
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            Some(&label),
        );
        this.setImage(image.as_deref());
        this.setSymbolConfiguration(Some(
            &NSImageSymbolConfiguration::configurationWithPointSize_weight(points, unsafe {
                NSFontWeightSemibold
            }),
        ));
        this.set_text(None);
        this.setBordered(false);
        this.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        this.setToolTip(Some(&label));
        this.setAccessibilityLabel(Some(&label));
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

    /// With a text after the symbol, from the left edge, or only with the symbol.
    pub fn set_text(&self, text: Option<&str>) {
        self.setTitle(&NSString::from_str(text.unwrap_or_default()));
        self.setFont(Some(&tab_font()));
        self.setImageHugsTitle(true);
        let (place, side) = match text {
            Some(_) => (NSCellImagePosition::ImageLeading, NSTextAlignment::Left),
            None => (NSCellImagePosition::ImageOnly, NSTextAlignment::Center),
        };
        self.setImagePosition(place);
        self.setAlignment(side);
    }

    fn hover(&self, hovered: bool) {
        self.ivars().hovered.set(hovered);
        NSView::setNeedsDisplay(self, true);
    }
}
