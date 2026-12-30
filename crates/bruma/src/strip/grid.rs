use gpui::{
    Bounds, ContentMask, Quad, ScaledPixels, Scene, hsla, point, px, size, solid_background,
};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSColor, NSView};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize, ns_string};
use objc2_quartz_core::{
    CAFrameRateRange, CAGradientLayer, CAKeyframeAnimation, CALayer, CAMediaTiming,
    CAMediaTimingFunction, CATransaction, kCAMediaTimingFunctionEaseInEaseOut,
};

use bruma_paint::{gpui_port::rasterize, pixels::Stamps};

const WIDTH: u32 = 320;
const SQUARE: u32 = 4;
const PITCH: u32 = 6;
const ROWS: u32 = 6;
const HEIGHT: u32 = (ROWS - 1) * PITCH + SQUARE;
const SAMPLE_SIZE: NSSize = NSSize::new(WIDTH as f64, HEIGHT as f64);
const CELL_ALPHA: f32 = 0.15;
/// Each step of a fade makes macOS compose the screen again, and at the pace of the screen that takes a third of a core
/// for as long as the grid moves. The squares are so faint that fewer steps are enough.
const STEPS_PER_SECOND: f32 = 15.0;

const OPACITY_PAIRS: [(f64, [f32; 7]); 3] = [
    (4.1, [0.12, 1.00, 0.28, 0.86, 0.00, 0.73, 0.12]),
    (4.9, [0.84, 0.00, 0.67, 0.14, 1.00, 0.22, 0.84]),
    (5.8, [0.39, 0.95, 0.00, 0.78, 0.17, 1.00, 0.39]),
];

#[derive(Default)]
pub(super) struct Grid(Option<Layers>);

impl Grid {
    pub(super) fn place(&mut self, free: &NSView, column: bool, dark: bool, still: bool) {
        let Some((frame, window)) = frame(free.bounds().size, column).zip(free.window()) else {
            if let Some(layers) = &mut self.0 {
                layers.hide();
            }
            return;
        };
        let ink = (dark, window.backingScaleFactor());
        let layers = self.0.get_or_insert_with(|| {
            let layers = Layers::new();
            free.setWantsLayer(true);
            if let Some(layer) = free.layer() {
                layer.addSublayer(&layers.field);
            }
            layers
        });
        layers.show(frame, ink, !still);
    }

    pub(super) fn is_moving(&self) -> bool {
        self.0.as_ref().is_some_and(|layers| layers.moving)
    }
}

fn frame(free: NSSize, column: bool) -> Option<NSRect> {
    let width = free.width.floor().min(SAMPLE_SIZE.width);
    let height = SAMPLE_SIZE.height;
    (!column && width >= f64::from(PITCH) && free.height >= height).then(|| {
        NSRect::new(
            NSPoint::new(free.width - width, ((free.height - height) / 2.0).floor()),
            NSSize::new(width, height),
        )
    })
}

struct Layers {
    field: Retained<CALayer>,
    fade: Retained<CAGradientLayer>,
    samples: [Retained<CALayer>; OPACITY_PAIRS.len() * 2],
    frame: Option<NSRect>,
    ink: Option<(bool, f64)>,
    moving: bool,
}

impl Layers {
    fn new() -> Self {
        let field = CALayer::new();
        field.setMasksToBounds(true);
        let fade = CAGradientLayer::new();
        fade.setStartPoint(NSPoint::new(0.0, 0.5));
        fade.setEndPoint(NSPoint::new(1.0, 0.5));
        let clear = NSColor::clearColor().CGColor();
        let opaque = NSColor::blackColor().CGColor();
        // SAFETY: the mask takes an array of CGColors and is not attached anywhere else.
        unsafe {
            fade.setColors(Some(&NSArray::from_slice(&[
                clear.as_ref(),
                opaque.as_ref(),
            ])));
            field.setMask(Some(&fade));
        }
        let samples = std::array::from_fn(|index| {
            let sample = CALayer::new();
            sample.setOpacity(weight(OPACITY_PAIRS[index / 2].1[0], index % 2));
            field.addSublayer(&sample);
            sample
        });
        Self {
            field,
            fade,
            samples,
            frame: None,
            ink: None,
            moving: false,
        }
    }

    fn show(&mut self, frame: NSRect, ink: (bool, f64), moving: bool) {
        if self.frame == Some(frame) && self.ink == Some(ink) && self.moving == moving {
            return;
        }
        without_actions(|| {
            if self.frame != Some(frame) {
                self.field.setHidden(false);
                self.field.setFrame(frame);
                self.fade.setFrame(NSRect::new(NSPoint::ZERO, frame.size));
                let origin = NSPoint::new(frame.size.width - SAMPLE_SIZE.width, 0.0);
                for layer in &self.samples {
                    layer.setFrame(NSRect::new(origin, SAMPLE_SIZE));
                }
                self.frame = Some(frame);
            }
            if self.ink != Some(ink) {
                let (dark, scale) = ink;
                let stamps = Stamps::default();
                let pixels =
                    size(px(WIDTH as f32), px(HEIGHT as f32)).to_device_pixels(scale as f32);
                self.fade.setContentsScale(scale);
                for (seed, layer) in self.samples.iter().enumerate() {
                    let scene = sample(seed as u32, dark, scale as f32);
                    let image = rasterize(pixels, &scene, &stamps);
                    layer.setContentsScale(scale);
                    // SAFETY: the layer's contents are a CGImage.
                    unsafe { layer.setContents(image.as_deref().map(AsRef::as_ref)) };
                }
                self.ink = Some(ink);
            }
            self.motion(moving);
        });
    }

    fn hide(&mut self) {
        if self.frame.take().is_some() {
            without_actions(|| {
                self.field.setHidden(true);
                self.motion(false);
            });
        }
    }

    fn motion(&mut self, moving: bool) {
        if self.moving == moving {
            return;
        }
        self.moving = moving;
        let key = ns_string!("opacity");
        if !moving {
            for layer in &self.samples {
                layer.removeAnimationForKey(key);
            }
            return;
        }
        let shared_start = objc2_quartz_core::CACurrentMediaTime();
        // SAFETY: a system timing function name.
        let ease =
            CAMediaTimingFunction::functionWithName(unsafe { kCAMediaTimingFunctionEaseInEaseOut });
        let easing = NSArray::from_slice(&[&*ease; OPACITY_PAIRS[0].1.len() - 1]);
        let (pairs, _) = self.samples.as_chunks::<2>();
        for (pair, (duration, curve)) in pairs.iter().zip(OPACITY_PAIRS) {
            for (index, layer) in pair.iter().enumerate() {
                let values = curve.map(|level| NSNumber::new_f32(weight(level, index)));
                let values = values.each_ref().map(|number| -> &AnyObject { number });
                let animation = CAKeyframeAnimation::animationWithKeyPath(Some(key));
                // SAFETY: opacity takes numeric values.
                unsafe { animation.setValues(Some(&NSArray::from_slice(&values))) };
                animation.setTimingFunctions(Some(&easing));
                animation.setDuration(duration);
                animation.setBeginTime(layer.convertTime_fromLayer(shared_start, None));
                animation.setRepeatCount(f32::INFINITY);
                animation.setPreferredFrameRateRange(CAFrameRateRange {
                    minimum: STEPS_PER_SECOND,
                    maximum: STEPS_PER_SECOND,
                    preferred: STEPS_PER_SECOND,
                });
                layer.addAnimation_forKey(&animation, Some(key));
            }
        }
    }
}

fn weight(level: f32, index: usize) -> f32 {
    if index == 0 { level } else { 1.0 - level }
}

fn without_actions(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

fn sample(seed: u32, dark: bool, scale: f32) -> Scene {
    let mut scene = Scene::default();
    let lightness = if dark { 1.0 } else { 0.0 };
    let scaled = |points: u32| ScaledPixels(points as f32 * scale);
    let square = size(scaled(SQUARE), scaled(SQUARE));
    for row in 0..ROWS {
        for column in 0..WIDTH / PITCH {
            let x = WIDTH - (column + 1) * PITCH;
            let bounds = Bounds::new(point(scaled(x), scaled(row * PITCH)), square);
            scene.quads.push(Quad {
                bounds,
                content_mask: ContentMask { bounds },
                background: solid_background(hsla(0.0, 0.0, lightness, alpha(seed, row, column))),
                ..Quad::default()
            });
        }
    }
    scene
}

fn alpha(seed: u32, row: u32, column: u32) -> f32 {
    let mut n = (row << 8) | column;
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846ca68b);
    n ^= n >> 16;
    // A second pair varies the fade without averaging away the main curve.
    // Leave some cells on one curve so they can disappear completely.
    let [main, tone, other, mix] = n.to_le_bytes();
    let samples = OPACITY_PAIRS.len() as u32 * 2;
    let primary = u32::from(main) % samples;
    let next_pair = (primary / 2 + 1) * 2;
    let secondary = (next_pair + u32::from(other) % (samples - 2)) % samples;
    let blend = f32::from(mix.saturating_sub(64)) / 512.0;
    let peak = CELL_ALPHA * (0.65 + 0.35 * f32::from(tone) / 255.0);
    if seed == primary {
        peak * (1.0 - blend)
    } else if seed == secondary {
        peak * blend
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_motion_keeps_the_texture_without_running_animations() {
        let mut layers = Layers::new();
        let frame = NSRect::new(NSPoint::ZERO, SAMPLE_SIZE);
        let ink = (true, 2.0);
        let animating =
            |layer: &CALayer| layer.animationKeys().is_some_and(|keys| !keys.is_empty());
        layers.show(frame, ink, true);
        for layer in &layers.samples {
            // SAFETY: nobody changes the animation that this gives.
            let fade = unsafe { layer.animationForKey(ns_string!("opacity")) };
            let rate = fade.expect("it moves").preferredFrameRateRange();
            assert_eq!(rate.maximum, STEPS_PER_SECOND, "not the pace of the screen");
        }
        layers.show(frame, ink, false);
        assert!(!layers.field.isHidden());
        for layer in &layers.samples {
            assert!(!animating(layer));
            // SAFETY: each sample holds a CGImage while it is displayed.
            assert!(unsafe { layer.contents() }.is_some());
            assert!(layer.opacity() > 0.0);
        }
        layers.show(frame, ink, true);
        assert!(layers.samples.iter().all(|layer| animating(layer)));
        layers.hide();
        assert!(layers.field.isHidden());
        assert!(!layers.samples.iter().any(|layer| animating(layer)));
    }

    #[test]
    fn grid_only_uses_the_trailing_part_of_the_horizontal_free_area() {
        let narrow = NSSize::new(37.5, 36.0);
        let wide = NSSize::new(620.0, 36.0);
        assert_eq!(
            frame(narrow, false),
            Some(NSRect::new(NSPoint::new(0.5, 1.0), NSSize::new(37.0, 34.0)))
        );
        assert_eq!(
            frame(wide, false),
            Some(NSRect::new(NSPoint::new(300.0, 1.0), SAMPLE_SIZE))
        );
        assert_eq!(frame(wide, true), None);
        assert_eq!(frame(NSSize::new(5.0, 36.0), false), None);
    }

    #[test]
    fn animated_cells_get_lighter_and_darker_without_an_opacity_pulse() {
        let levels = OPACITY_PAIRS.map(|(_, curve)| {
            assert_eq!(curve.first(), curve.last(), "the loop must close");
            [curve[0], curve[1]]
        });
        let mut lighter = 0;
        let mut darker = 0;
        let mut vanished = 0;
        let mut drift = 0.0;
        for row in 0..ROWS {
            for column in 0..WIDTH / PITCH {
                let opacity = [0, 1].map(|key| {
                    let mut transparency = 1.0;
                    for (pair, level) in levels.iter().enumerate() {
                        let level = level[key];
                        assert_eq!(weight(level, 0) + weight(level, 1), 1.0);
                        for index in 0..2 {
                            let seed = (pair * 2 + index) as u32;
                            transparency *= 1.0 - weight(level, index) * alpha(seed, row, column);
                        }
                    }
                    1.0 - transparency
                });
                assert!(opacity.iter().all(|alpha| (0.0..=0.15).contains(alpha)));
                let delta = opacity[1] - opacity[0];
                lighter += u32::from(delta > 0.05);
                darker += u32::from(delta < -0.05);
                vanished += u32::from(opacity[0] > 0.05 && opacity[1] == 0.0);
                drift += delta;
            }
        }
        let cells = ROWS * (WIDTH / PITCH);
        assert!(
            lighter > cells / 5 && darker > cells / 5 && vanished > 0,
            "{lighter} lighter, {darker} darker, {vanished} vanished out of {cells}"
        );
        assert!(drift.abs() / (cells as f32) < 0.005);
        for (duration, curve) in OPACITY_PAIRS {
            assert!(duration / (curve.len() - 1) as f64 <= 1.0);
        }
    }
}
