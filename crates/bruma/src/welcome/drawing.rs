//! What the welcome draws: a sun behind the mist, the dots of the steps and a small window for each place of the tabs.
//!
//! The sky and the sun are layers with a color, so it takes no memory for its pixels.

use block2::{RcBlock, StackBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::{CAGradientLayer, CALayer, CATransaction};

use bruma_core::settings::Side;

use crate::ui::button::HandButton;
use crate::ui::layout::{activate, card};

const SUN: f64 = 132.0;
/// The parts of the sun that the mist lets through, from the bottom: where each one starts and how high it is.
const SEEN: [(f64, f64); 4] = [(0.0, 10.0), (18.0, 13.0), (39.0, 17.0), (64.0, SUN - 64.0)];
const DOT: f64 = 6.0;
const PICTURE: NSSize = NSSize::new(248.0, 148.0);
/// Between the picture and what is around it.
const AIR: f64 = 18.0;

/// The color of the system for each part, and how much of it goes over the ground. From the bottom to the top.
type Colors = [(fn() -> Retained<NSColor>, f64)];

const SKY: &Colors = &[
    (NSColor::systemBlueColor, 0.0),
    (NSColor::systemBlueColor, 0.10),
    (NSColor::systemBlueColor, 0.30),
];
const LIGHT: &Colors = &[
    (NSColor::systemOrangeColor, 0.12),
    (NSColor::systemOrangeColor, 0.55),
];

pub struct Ivars {
    gradient: Retained<CAGradientLayer>,
    colors: &'static Colors,
}

define_class!(
    /// Colors that go from one to the other, for the look that the system has now.
    // SAFETY: NSView has no subclassing requirements, and `Gradient` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Gradient;

    impl Gradient {
        #[unsafe(method(layout))]
        fn layout(&self) {
            let _: () = unsafe { msg_send![super(self), layout] };
            without_animation(|| self.ivars().gradient.setFrame(self.bounds()));
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.paint();
        }

        /// The clicks are for what is around it.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

impl Gradient {
    fn new(colors: &'static Colors, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            gradient: CAGradientLayer::new(),
            colors,
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setWantsLayer(true);
        if let Some(own) = this.layer() {
            own.addSublayer(&this.ivars().gradient);
        }
        this.paint();
        this
    }

    /// As big as what it is in.
    pub fn sky(mtm: MainThreadMarker) -> Retained<Self> {
        let sky = Self::new(SKY, mtm);
        sky.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        sky
    }

    pub fn sun(mtm: MainThreadMarker) -> Retained<Self> {
        let sun = Self::new(LIGHT, mtm);
        let gradient = &sun.ivars().gradient;
        gradient.setCornerRadius(SUN / 2.0);
        let seen = CALayer::new();
        for (start, height) in SEEN {
            let part = CALayer::new();
            let start = NSPoint::new(0.0, start);
            part.setFrame(NSRect::new(start, NSSize::new(SUN, height)));
            part.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
            seen.addSublayer(&part);
        }
        // SAFETY: the mask is of nobody else.
        unsafe { gradient.setMask(Some(&seen)) };
        activate(&[
            sun.widthAnchor().constraintEqualToConstant(SUN),
            sun.heightAnchor().constraintEqualToConstant(SUN),
        ]);
        sun
    }

    /// A layer keeps the color that it got, whatever happens with the look of the system after.
    fn paint(&self) {
        let iv = self.ivars();
        let paint = StackBlock::new(|| {
            let ground = NSColor::windowBackgroundColor();
            let mixed = |(color, part): &(fn() -> Retained<NSColor>, f64)| {
                let mixed = ground.blendedColorWithFraction_ofColor(*part, &color());
                mixed.unwrap_or_else(|| ground.clone())
            };
            let colors: Vec<_> = iv.colors.iter().map(mixed).collect();
            without_animation(|| set_colors(&iv.gradient, &colors));
        });
        self.effectiveAppearance()
            .performAsCurrentDrawingAppearance(&paint);
    }
}

fn set_colors(layer: &CAGradientLayer, colors: &[Retained<NSColor>]) {
    let colors: Vec<_> = colors.iter().map(|color| color.CGColor()).collect();
    let colors: Vec<&AnyObject> = colors.iter().map(|color| (**color).as_ref()).collect();
    // SAFETY: the property takes an array of `CGColor`.
    unsafe { layer.setColors(Some(&NSArray::from_slice(&colors))) };
}

fn without_animation(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

/// One for each step, with a longer one for `step`.
pub fn dots(step: usize, steps: usize, mtm: MainThreadMarker) -> Retained<NSStackView> {
    let all = NSStackView::new(mtm);
    all.setSpacing(DOT);
    for index in 0..steps {
        let dot = NSBox::new(mtm);
        dot.setBoxType(NSBoxType::Custom);
        dot.setBorderWidth(0.0);
        dot.setCornerRadius(DOT / 2.0);
        let (width, color) = if index == step {
            (3.0 * DOT, NSColor::controlAccentColor())
        } else {
            (DOT, NSColor::tertiaryLabelColor())
        };
        dot.setFillColor(&color);
        all.addArrangedSubview(&dot);
        activate(&[
            dot.widthAnchor().constraintEqualToConstant(width),
            dot.heightAnchor().constraintEqualToConstant(DOT),
        ]);
    }
    let label = t!("welcome.step", step = step + 1, steps = steps);
    all.setAccessibilityElement(true);
    // SAFETY: the name is the one of AppKit.
    all.setAccessibilityRole(Some(unsafe { NSAccessibilityImageRole }));
    all.setAccessibilityLabel(Some(&NSString::from_str(&label)));
    all
}

/// A card with a picture of the window and its name, which is a button.
pub fn place_choice(
    side: Side,
    name: &str,
    target: &AnyObject,
    action: Sel,
    mtm: MainThreadMarker,
) -> (Retained<NSBox>, Retained<HandButton>) {
    let button = HandButton::new(name, target, action, mtm);
    button.setButtonType(NSButtonType::Radio);
    button.setBordered(false);
    button.setContentTintColor(Some(&NSColor::labelColor()));
    let picture = picture(side);
    button.setImage(Some(&picture));
    button.setAlternateImage(Some(&picture));
    button.setImagePosition(NSCellImagePosition::ImageAbove);
    button.setImageScaling(NSImageScaling::ScaleProportionallyDown);
    button.setContentCompressionResistancePriority_forOrientation(
        NSLayoutPriorityDefaultLow,
        NSLayoutConstraintOrientation::Horizontal,
    );
    activate(&[button
        .heightAnchor()
        .constraintEqualToConstant(PICTURE.height + 2.0 * AIR + 26.0)]);
    (card(&[&button], mtm), button)
}

/// Marks it as the one that the person has.
pub fn show_place(border: &NSBox, button: &NSButton, is_own: bool) {
    let (color, width) = if is_own {
        (NSColor::controlAccentColor(), 2.0)
    } else {
        (NSColor::separatorColor(), 1.0)
    };
    border.setBorderColor(&color);
    border.setBorderWidth(width);
    button.setState(if is_own {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
}

/// A window with its tabs in that place. AppKit draws it again when the look of the system changes.
fn picture(side: Side) -> Retained<NSImage> {
    let draw = RcBlock::new(move |_: NSRect| {
        let aside = NSAffineTransform::transform();
        aside.translateXBy_yBy(AIR, AIR);
        aside.concat();
        draw_window(side);
        Bool::YES
    });
    // A button has no room around its picture.
    let size = NSSize::new(PICTURE.width + 2.0 * AIR, PICTURE.height + AIR);
    NSImage::imageWithSize_flipped_drawingHandler(size, true, &draw)
}

fn draw_window(side: Side) {
    let rect = |x: f64, y: f64, width: f64, height: f64| {
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    };
    let fill = |rect: NSRect, round: f64, color: &NSColor| {
        color.setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, round, round).fill();
    };
    let (faint, soft, strong) = (
        NSColor::quaternaryLabelColor(),
        NSColor::tertiaryLabelColor(),
        NSColor::secondaryLabelColor(),
    );
    let accent = NSColor::controlAccentColor();
    let (width, height) = (PICTURE.width, PICTURE.height);
    let window = rect(0.5, 0.5, width - 1.0, height - 1.0);
    fill(window, 8.0, &NSColor::windowBackgroundColor());
    let edge = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(window, 8.0, 8.0);
    NSColor::separatorColor().setStroke();
    edge.stroke();
    for index in 0..3 {
        fill(
            rect(10.0 + 9.0 * f64::from(index), 10.0, 5.0, 5.0),
            2.5,
            &soft,
        );
    }
    /// The width of the name of each tab.
    const NAMES: [f64; 4] = [30.0, 22.0, 34.0, 18.0];
    let page = match side {
        Side::Top => {
            for (index, name) in NAMES.iter().take(3).enumerate() {
                let start = 46.0 + 62.0 * index as f64;
                let is_front = index == 0;
                if is_front {
                    fill(rect(start, 6.0, 58.0, 14.0), 5.0, &faint);
                }
                let color = if is_front { &accent } else { &soft };
                fill(rect(start + 5.0, 10.0, 6.0, 6.0), 2.0, color);
                let color = if is_front { &strong } else { &soft };
                fill(rect(start + 15.0, 11.5, *name, 3.0), 1.5, color);
            }
            fill(rect(10.0, 26.0, width - 20.0, 12.0), 6.0, &faint);
            rect(10.0, 46.0, width - 20.0, height - 56.0)
        }
        Side::Left => {
            for (index, name) in NAMES.iter().enumerate() {
                let top = 26.0 + 18.0 * index as f64;
                let is_front = index == 0;
                if is_front {
                    fill(rect(8.0, top, 64.0, 14.0), 5.0, &faint);
                }
                let color = if is_front { &accent } else { &soft };
                fill(rect(13.0, top + 4.0, 6.0, 6.0), 2.0, color);
                let color = if is_front { &strong } else { &soft };
                fill(rect(23.0, top + 5.5, *name, 3.0), 1.5, color);
            }
            fill(rect(82.0, 6.0, width - 92.0, 12.0), 6.0, &faint);
            rect(82.0, 26.0, width - 92.0, height - 36.0)
        }
    };
    fill(page, 5.0, &NSColor::textBackgroundColor());
    NSColor::separatorColor().setStroke();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(page, 5.0, 5.0).stroke();
    let (x, y) = (page.origin.x + 12.0, page.origin.y + 14.0);
    for (index, part) in [0.45, 0.8, 0.7].into_iter().enumerate() {
        let (thick, color) = if index == 0 {
            (5.0, &soft)
        } else {
            (3.0, &faint)
        };
        let line = rect(
            x,
            y + 13.0 * index as f64,
            (page.size.width - 24.0) * part,
            thick,
        );
        fill(line, thick / 2.0, color);
    }
}
