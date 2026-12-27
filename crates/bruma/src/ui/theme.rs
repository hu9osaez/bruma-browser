//! The colors and the letters of `bruma_core::theme`, as AppKit and GPUI take them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;

use block2::RcBlock;
pub use bruma_core::theme::*;
use gpui::{Hsla, rgba};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_foundation::*;

pub fn is_dark(look: &NSAppearance) -> bool {
    // SAFETY: names of the system.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let best = look.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]));
    best.is_some_and(|name| *name == *dark)
}

/// What the person asked of macOS now. Every window is drawn again when it changes.
pub fn sight() -> Sight {
    let screen = NSWorkspace::sharedWorkspace();
    Sight {
        more_contrast: screen.accessibilityDisplayShouldIncreaseContrast(),
        less_transparency: screen.accessibilityDisplayShouldReduceTransparency(),
        without_color: screen.accessibilityDisplayShouldDifferentiateWithoutColor(),
    }
}

/// A color that follows the look of whatever draws it.
pub fn color(ink: Ink) -> Retained<NSColor> {
    thread_local!(static MADE: RefCell<HashMap<Ink, Retained<NSColor>>> = RefCell::default());
    let new = || new_color(move |sight| ink.seen(sight));
    MADE.with_borrow_mut(|made| made.entry(ink).or_insert_with(new).clone())
}

/// For the border of a shape filled with `ink`. Only who asks for more contrast sees it.
pub fn rim(ink: Ink) -> Retained<NSColor> {
    new_color(move |sight| if sight.more_contrast { EDGE } else { ink })
}

fn new_color(ink: impl Fn(Sight) -> Ink + 'static) -> Retained<NSColor> {
    let choose = RcBlock::new(move |look: NonNull<NSAppearance>| {
        // SAFETY: AppKit passes a valid appearance.
        let rgba = ink(sight()).of(is_dark(unsafe { look.as_ref() }));
        let part = |shift: u32| f64::from(rgba >> shift & 0xff) / 255.0;
        let color =
            NSColor::colorWithSRGBRed_green_blue_alpha(part(24), part(16), part(8), part(0));
        NonNull::new(Retained::autorelease_return(color)).expect("a color")
    });
    // SAFETY: the block returns a color.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &choose) }
}

pub fn text() -> Retained<NSColor> {
    color(TEXT)
}

pub fn second() -> Retained<NSColor> {
    color(SECOND)
}

pub fn third() -> Retained<NSColor> {
    color(THIRD)
}

pub fn line() -> Retained<NSColor> {
    color(LINE)
}

pub fn danger() -> Retained<NSColor> {
    color(DANGER)
}

pub fn accent() -> Retained<NSColor> {
    color(ACCENT)
}

pub fn on_accent() -> Retained<NSColor> {
    color(ON_ACCENT)
}

pub fn paper() -> Retained<NSColor> {
    color(PAPER)
}

pub fn bold(size: f64) -> Retained<NSFont> {
    // SAFETY: a constant of AppKit.
    NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightSemibold })
}

pub fn medium(size: f64) -> Retained<NSFont> {
    // SAFETY: a constant of AppKit.
    NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightMedium })
}

pub fn label(text: &NSString, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(text, mtm);
    label.setTextColor(Some(&self::text()));
    label
}

/// What went wrong, for who cannot tell it by its color.
pub fn mistake(text: &str) -> Retained<NSString> {
    let sign = if sight().without_color {
        "\u{26a0}\u{fe0e} "
    } else {
        ""
    };
    NSString::from_str(&format!("{sign}{text}"))
}

/// Everything in `view`, for a change that AppKit does not tell the views.
pub fn draw_again(view: &NSView) {
    view.viewDidChangeEffectiveAppearance();
    view.setNeedsDisplay(true);
    for inside in view.subviews() {
        draw_again(&inside);
    }
}

/// A box with one color and nothing else.
pub fn filled(ink: Ink, radius: f64, mtm: MainThreadMarker) -> Retained<NSBox> {
    let filled = NSBox::new(mtm);
    fill(&filled, ink);
    filled.setCornerRadius(radius);
    filled
}

pub fn fill(area: &NSBox, ink: Ink) {
    area.setBoxType(NSBoxType::Custom);
    area.setBorderWidth(0.0);
    area.setContentViewMargins(NSSize::ZERO);
    area.setFillColor(&color(ink));
}

/// The shadow of what floats over a page.
pub fn float(card: &NSView) {
    let shadow = NSShadow::new();
    shadow.setShadowColor(Some(&color(SHADOW)));
    shadow.setShadowBlurRadius(24.0);
    shadow.setShadowOffset(NSSize::new(0.0, -8.0));
    card.setWantsLayer(true);
    card.setShadow(Some(&shadow));
}

/// For GPUI, which does not follow the look by itself.
pub fn hsla(ink: Ink, sight: Sight, dark: bool) -> Hsla {
    rgba(ink.seen(sight).of(dark)).into()
}

/// A line that somebody else gives a place to.
pub fn thin_line(mtm: MainThreadMarker) -> Retained<NSBox> {
    filled(LINE, 0.0, mtm)
}

/// A line in a layout, as wide as the layout says.
pub fn tall_line(mtm: MainThreadMarker) -> Retained<NSBox> {
    let line = thin_line(mtm);
    line.heightAnchor()
        .constraintEqualToConstant(1.0)
        .setActive(true);
    line
}
