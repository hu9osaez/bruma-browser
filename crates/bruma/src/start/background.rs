//! Draws what is behind the new tab. It is one layer that the system paints, so a gradient takes no memory for its pixels.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_core_graphics::CGColor;
use objc2_foundation::*;
use objc2_quartz_core::{CAGradientLayer, CALayer, kCAGravityResizeAspectFill};

use bruma_core::newtab::background::{Background, Colors};

use super::picture::Picture;

#[derive(Default)]
pub struct Ivars {
    background: Cell<Background>,
    picture: RefCell<Option<Rc<Picture>>>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `Backdrop` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Backdrop;

    impl Backdrop {
        #[unsafe(method_id(makeBackingLayer))]
        fn make_layer(&self) -> Retained<CALayer> {
            let layer = CAGradientLayer::new();
            layer.setStartPoint(NSPoint::new(0.0, 1.0));
            layer.setEndPoint(NSPoint::new(1.0, 0.0));
            layer.setMasksToBounds(true);
            Retained::into_super(layer)
        }

        /// Bruma gives the layer all that it has, so AppKit has nothing to draw in it.
        #[unsafe(method(wantsUpdateLayer))]
        fn wants_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update(&self) {}

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn look_changed(&self) {
            // SAFETY: the signature of NSView's method.
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.paint();
        }
    }
);

impl Backdrop {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setWantsLayer(true);
        this.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::OnSetNeedsDisplay);
        this
    }

    /// `picture` is only for the background of the person.
    pub fn show(&self, background: Background, picture: Option<Rc<Picture>>) {
        self.ivars().background.set(background);
        self.ivars().picture.replace(picture);
        self.paint();
    }

    fn paint(&self) {
        let Some(layer) = self.layer() else {
            return;
        };
        let picture = self.ivars().picture.borrow();
        let colors = self.ivars().background.get().colors(is_dark(self));
        // SAFETY: a layer takes an image, and a gradient takes colors.
        unsafe {
            layer.setContentsGravity(kCAGravityResizeAspectFill);
            layer.setContents(picture.as_ref().map(|picture| picture.contents()));
            if let Some(layer) = layer.downcast_ref::<CAGradientLayer>() {
                let colors = colors.map(|colors| {
                    let colors = colors.map(|color| own_color(color).CGColor());
                    let colors = colors.each_ref().map(|color| {
                        let color: *const CGColor = &raw const **color;
                        &*color.cast::<objc2::runtime::AnyObject>()
                    });
                    NSArray::from_slice(&colors)
                });
                layer.setColors(colors.as_deref().map(|colors| colors.cast_unchecked()));
            }
        }
        // What a layer has is not dynamic, so it takes the color of the look that the view has now.
        let ground = RcBlock::new(move || {
            layer.setBackgroundColor(Some(&NSColor::windowBackgroundColor().CGColor()));
        });
        self.effectiveAppearance()
            .performAsCurrentDrawingAppearance(&ground);
    }
}

pub fn is_dark(view: &NSView) -> bool {
    // SAFETY: constants of AppKit.
    let names = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
    let best = view
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
    best.is_some_and(|best| *best == *names[1])
}

fn own_color(color: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from(color >> shift & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.0)
}

/// How a background looks, for the list to choose from.
pub fn swatch(colors: Colors) -> Retained<NSImage> {
    const SIDE: f64 = 14.0;
    super::tile::drawing(NSSize::new(SIDE, SIDE), move |rect| {
        let circle = NSBezierPath::bezierPathWithOvalInRect(NSInsetRect(rect, 0.5, 0.5));
        let [start, end] = colors.map(own_color);
        let gradient = NSGradient::initWithStartingColor_endingColor(
            <NSGradient as objc2::AnyThread>::alloc(),
            &start,
            &end,
        );
        if let Some(gradient) = gradient {
            gradient.drawInBezierPath_angle(&circle, -45.0);
        }
        NSColor::separatorColor().setStroke();
        circle.stroke();
    })
}
