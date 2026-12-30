//! Paints what GPUI wants to show, without the GPU.
//!
//! The renderer of GPUI needs Metal, and a process that draws with Metal keeps tens of megabytes in the driver. The
//! strip of tabs is a few rounded boxes and one line of text per tab, so the processor paints it in less than a frame.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use gpui::{
    AtlasKey, AtlasTextureId, AtlasTile, BorderStyle, Bounds, DevicePixels, Edges, PlatformAtlas,
    Point, PrimitiveBatch, Quad, Result, Rgba, ScaledPixels, Scene, Size, TileId, point,
};

#[derive(Default)]
pub struct Stamps(RefCell<Kept>);

#[derive(Default)]
struct Kept {
    tiles: HashMap<AtlasKey, AtlasTile>,
    pixels: HashMap<u32, Vec<u8>>,
    next: u32,
    removed: bool,
}

/// How many bytes of letters stay for a later frame. One letter has about a thousand.
const MOST: usize = 4_000_000;

impl Stamps {
    /// GPUI never lets go of a letter, and the titles of the pages can bring all the ones that there are. With too many,
    /// only those of `scene` stay, because it can come to the screen again.
    pub fn trim(&self, scene: &Scene) {
        let kept = &mut *self.0.borrow_mut();
        if kept.pixels.values().map(Vec::len).sum::<usize>() <= MOST {
            return;
        }
        let letters = scene
            .monochrome_sprites
            .iter()
            .map(|one| one.tile.tile_id.0);
        let pictures = scene.polychrome_sprites.iter();
        let used: HashSet<_> = letters
            .chain(pictures.map(|one| one.tile.tile_id.0))
            .collect();
        kept.tiles.retain(|key, tile| {
            // GPUI says when it does not need an image any more.
            let stays = used.contains(&tile.tile_id.0) || matches!(key, AtlasKey::Image(_));
            if !stays {
                kept.pixels.remove(&tile.tile_id.0);
                kept.removed |= matches!(key, AtlasKey::Glyph(_));
            }
            stays
        });
    }
}

impl PlatformAtlas for Stamps {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        if let Some(tile) = self.0.borrow().tiles.get(&key) {
            return Ok(Some(*tile));
        }
        let Some((size, pixels)) = build()? else {
            return Ok(None);
        };
        let kept = &mut *self.0.borrow_mut();
        kept.next += 1;
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index: 0,
                kind: key.texture_kind(),
            },
            tile_id: TileId(kept.next),
            padding: 0,
            bounds: Bounds::new(Point::default(), size),
        };
        kept.pixels.insert(kept.next, pixels.into_owned());
        kept.tiles.insert(key, tile);
        Ok(Some(tile))
    }

    fn remove(&self, key: &AtlasKey) {
        self.remove_where(&mut |one| one == key);
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        let kept = &mut *self.0.borrow_mut();
        kept.tiles.retain(|key, tile| {
            let goes = predicate(key);
            if goes {
                kept.pixels.remove(&tile.tile_id.0);
                kept.removed |= matches!(key, AtlasKey::Glyph(_));
            }
            !goes
        });
    }

    fn texture_bytes(&self, _: AtlasTextureId) -> usize {
        self.0.borrow().pixels.values().map(Vec::len).sum()
    }

    fn take_glyphs_invalidated(&self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().removed)
    }
}

/// Blue, green, red and opacity of each pixel, with the opacity already in the colors.
pub struct Pixels<'a> {
    pub width: usize,
    pub height: usize,
    pub row: usize,
    pub data: &'a mut [u8],
}

impl Pixels<'_> {
    pub fn paint(&mut self, scene: &Scene, stamps: &Stamps) {
        let kept = stamps.0.borrow();
        for batch in scene.batches() {
            match batch {
                PrimitiveBatch::Quads(range) => {
                    scene.quads[range].iter().for_each(|quad| self.fill(quad))
                }
                PrimitiveBatch::MonochromeSprites { range, .. } => {
                    for sprite in &scene.monochrome_sprites[range] {
                        let Some(pixels) = kept.pixels.get(&sprite.tile.tile_id.0) else {
                            continue;
                        };
                        let color = Rgba::from(sprite.color);
                        let stamp = Stamp::new(sprite.tile.bounds.size, sprite.bounds, 1);
                        self.each(sprite.bounds, sprite.content_mask.bounds, |x, y, pixel| {
                            blend(pixel, color, stamp.at(pixels, x, y, 0) * color.a);
                        });
                    }
                }
                PrimitiveBatch::PolychromeSprites { range, .. } => {
                    for sprite in &scene.polychrome_sprites[range] {
                        let Some(pixels) = kept.pixels.get(&sprite.tile.tile_id.0) else {
                            continue;
                        };
                        let stamp = Stamp::new(sprite.tile.bounds.size, sprite.bounds, 4);
                        self.each(sprite.bounds, sprite.content_mask.bounds, |x, y, pixel| {
                            let [b, g, r, a] =
                                [0, 1, 2, 3].map(|part| stamp.at(pixels, x, y, part));
                            blend(pixel, Rgba { r, g, b, a: 1.0 }, a * sprite.opacity);
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn fill(&mut self, quad: &Quad) {
        let background = quad
            .background
            .as_solid()
            .map(Rgba::from)
            .filter(|color| color.a > 0.0);
        let width = quad.border_widths.top;
        let border = (width.as_f32() > 0.0
            && quad.border_widths == Edges::all(width)
            && quad.border_style == BorderStyle::Solid
            && quad.border_color.a > 0.0)
            .then(|| Rgba::from(quad.border_color));
        if background.is_none() && border.is_none() {
            return;
        }
        let radii = &quad.corner_radii;
        let half = quad.bounds.size.map(|side| side.as_f32() / 2.0);
        let center = point(
            quad.bounds.origin.x.as_f32() + half.width,
            quad.bounds.origin.y.as_f32() + half.height,
        );
        let radii = [
            radii.top_left,
            radii.top_right,
            radii.bottom_left,
            radii.bottom_right,
        ]
        .map(|radius| radius.as_f32());
        self.each(quad.bounds, quad.content_mask.bounds, |x, y, pixel| {
            let (x, y) = (x as f32 + 0.5 - center.x, y as f32 + 0.5 - center.y);
            let radius = radii[usize::from(x > 0.0) + 2 * usize::from(y > 0.0)];
            let (out_x, out_y) = (
                x.abs() - half.width + radius,
                y.abs() - half.height + radius,
            );
            // How far the center of the pixel is outside the edge.
            let distance =
                out_x.max(out_y).min(0.0) + out_x.max(0.0).hypot(out_y.max(0.0)) - radius;
            let outer = (0.5 - distance).clamp(0.0, 1.0);
            if let Some(color) = background {
                blend(pixel, color, color.a * outer);
            }
            if let Some(color) = border {
                let inner = (0.5 - distance - width.as_f32()).clamp(0.0, 1.0);
                blend(pixel, color, color.a * (outer - inner));
            }
        });
    }

    /// Runs `one` for each pixel with its center in `bounds` and in `clip`, so two boxes side by side never share one.
    fn each(
        &mut self,
        bounds: Bounds<ScaledPixels>,
        clip: Bounds<ScaledPixels>,
        mut one: impl FnMut(usize, usize, &mut [u8; 4]),
    ) {
        let seen = bounds.intersect(&clip);
        let first =
            |edge: ScaledPixels, limit: usize| ((edge.as_f32() - 0.5).ceil() as usize).min(limit);
        let (left, right) = (
            first(seen.left(), self.width),
            first(seen.right(), self.width),
        );
        for y in first(seen.top(), self.height)..first(seen.bottom(), self.height) {
            let row = &mut self.data[y * self.row..][left * 4..right.max(left) * 4];
            for (x, pixel) in row.as_chunks_mut().0.iter_mut().enumerate() {
                one(left + x, y, pixel);
            }
        }
    }
}

/// How the pixels of a stamp fall on the picture. Letters are the same size on both. A symbol can be bigger than its place.
struct Stamp {
    left: f32,
    top: f32,
    scale: (f32, f32),
    size: (usize, usize),
    parts: usize,
}

impl Stamp {
    fn new(size: Size<DevicePixels>, bounds: Bounds<ScaledPixels>, parts: usize) -> Self {
        let size = (size.width.0 as usize, size.height.0 as usize);
        Self {
            left: bounds.origin.x.as_f32(),
            top: bounds.origin.y.as_f32(),
            scale: (
                size.0 as f32 / bounds.size.width.as_f32(),
                size.1 as f32 / bounds.size.height.as_f32(),
            ),
            size,
            parts,
        }
    }

    /// The mean of what falls on the pixel, from 0 to 1.
    fn at(&self, pixels: &[u8], x: usize, y: usize, part: usize) -> f32 {
        let along = |at: usize, start: f32, scale: f32, len: usize| {
            let from = (((at as f32 - start) * scale).round() as usize).min(len);
            from..((from as f32 + scale).round() as usize)
                .max(from + 1)
                .min(len)
        };
        let (columns, rows) = (
            along(x, self.left, self.scale.0, self.size.0),
            along(y, self.top, self.scale.1, self.size.1),
        );
        let count = columns.len() * rows.len();
        if count == 0 {
            return 0.0;
        }
        let sum: u32 = rows
            .flat_map(|row| {
                columns
                    .clone()
                    .map(move |column| (row * self.size.0 + column) * self.parts + part)
            })
            .map(|index| u32::from(pixels[index]))
            .sum();
        sum as f32 / (255 * count) as f32
    }
}

fn blend(pixel: &mut [u8; 4], color: Rgba, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    for (old, new) in pixel.iter_mut().zip([color.b, color.g, color.r, 1.0]) {
        *old = (new * alpha * 255.0 + f32::from(*old) * (1.0 - alpha) + 0.5) as u8;
    }
}

#[cfg(test)]
mod tests {
    use gpui::{ContentMask, Corners, MonochromeSprite, hsla, size, solid_background};

    use super::*;

    const SIDE: usize = 20;

    fn scaled(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
        let all = ScaledPixels;
        Bounds::new(point(all(x), all(y)), size(all(width), all(height)))
    }

    fn all() -> Bounds<ScaledPixels> {
        scaled(0.0, 0.0, SIDE as f32, SIDE as f32)
    }

    fn quad(
        bounds: Bounds<ScaledPixels>,
        clip: Bounds<ScaledPixels>,
        radius: f32,
        alpha: f32,
    ) -> Quad {
        Quad {
            bounds,
            content_mask: ContentMask { bounds: clip },
            background: solid_background(hsla(0.0, 1.0, 0.5, alpha)),
            corner_radii: Corners::all(ScaledPixels(radius)),
            ..Quad::default()
        }
    }

    fn painted(scene: &Scene, stamps: &Stamps) -> Vec<[u8; 4]> {
        let mut data = vec![0; SIDE * SIDE * 4];
        Pixels {
            width: SIDE,
            height: SIDE,
            row: SIDE * 4,
            data: &mut data,
        }
        .paint(scene, stamps);
        data.as_chunks().0.to_vec()
    }

    fn with_quads(quads: Vec<Quad>) -> Vec<[u8; 4]> {
        let mut scene = Scene::default();
        scene.quads = quads;
        painted(&scene, &Stamps::default())
    }

    #[test]
    fn a_box_has_its_color_and_round_corners() {
        let pixels = with_quads(vec![quad(scaled(2.0, 2.0, 12.0, 12.0), all(), 5.0, 1.0)]);
        let red = [0, 0, 255, 255];
        assert_eq!(pixels[8 * SIDE + 8], red);
        assert_eq!(pixels[2 * SIDE + 8], red);
        assert_eq!(pixels[2 * SIDE + 2], [0; 4]);
        assert_eq!(pixels[8 * SIDE + 1], [0; 4]);
        assert!(
            pixels.iter().any(|pixel| (1..255).contains(&pixel[3])),
            "the corners are soft"
        );
    }

    #[test]
    fn a_box_painted_by_parts_has_no_seams() {
        let bounds = scaled(1.3, 1.0, 16.0, 16.0);
        let whole = with_quads(vec![quad(bounds, all(), 4.0, 0.2)]);
        let halves = [scaled(0.0, 0.0, 7.4, 20.0), scaled(7.4, 0.0, 12.6, 20.0)];
        let parts = with_quads(halves.map(|clip| quad(bounds, clip, 4.0, 0.2)).to_vec());
        assert_eq!(whole, parts);
    }

    #[test]
    fn a_rounded_outline_leaves_the_middle_and_corners_transparent() {
        let mut outline = quad(scaled(2.0, 2.0, 12.0, 12.0), all(), 5.0, 0.0);
        outline.border_color = hsla(0.0, 1.0, 0.5, 1.0);
        outline.border_widths = Edges::all(ScaledPixels(1.0));
        let pixels = with_quads(vec![outline]);
        assert_eq!(pixels[2 * SIDE + 8], [0, 0, 255, 255]);
        assert_eq!(pixels[3 * SIDE + 8], [0; 4]);
        assert_eq!(pixels[8 * SIDE + 8], [0; 4]);
        assert_eq!(pixels[2 * SIDE + 2], [0; 4]);
        assert!(pixels.iter().any(|pixel| (1..255).contains(&pixel[3])));
    }

    fn stamped(size: i32, pixels: &[u8], bounds: Bounds<ScaledPixels>) -> Vec<[u8; 4]> {
        let stamps = Stamps::default();
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index: 0,
                kind: gpui::AtlasTextureKind::Monochrome,
            },
            tile_id: TileId(1),
            padding: 0,
            bounds: Bounds::new(
                Point::default(),
                gpui::size(DevicePixels(size), DevicePixels(size)),
            ),
        };
        stamps.0.borrow_mut().pixels.insert(1, pixels.to_vec());
        let sprite = MonochromeSprite {
            order: 0,
            animation: Default::default(),
            tile,
            bounds,
            content_mask: ContentMask { bounds: all() },
            color: hsla(0.0, 0.0, 1.0, 1.0),
            transformation: Default::default(),
        };
        let mut scene = Scene::default();
        scene.monochrome_sprites = vec![sprite];
        painted(&scene, &stamps)
    }

    #[test]
    fn with_too_many_letters_only_the_ones_on_the_screen_stay() {
        let stamps = Stamps::default();
        let size = gpui::size(DevicePixels(1000), DevicePixels(1000));
        let add = |key: AtlasKey| {
            let mut build = || Ok(Some((size, Cow::Owned(vec![0; 1_000_000]))));
            stamps.get_or_insert_with(key, &mut build).unwrap().unwrap()
        };
        let symbol = |name: &str| {
            let path = name.to_string().into();
            AtlasKey::Svg(gpui::RenderSvgParams { path, size })
        };
        let letter = AtlasKey::Glyph(gpui::RenderGlyphParams {
            font_id: gpui::FontId(0),
            glyph_id: gpui::GlyphId(0),
            font_size: gpui::px(13.0),
            subpixel_variant: Point::default(),
            scale_factor: 2.0,
            is_emoji: false,
            subpixel_rendering: false,
            dilation: 0,
        });
        let tiles = ["a", "b", "c", "d"].map(|name| add(symbol(name)));
        let mut scene = Scene::default();
        scene.monochrome_sprites = vec![MonochromeSprite {
            order: 0,
            animation: Default::default(),
            tile: tiles[1],
            bounds: all(),
            content_mask: ContentMask { bounds: all() },
            color: hsla(0.0, 0.0, 1.0, 1.0),
            transformation: Default::default(),
        }];
        stamps.trim(&scene);
        assert_eq!(stamps.0.borrow().pixels.len(), 4, "there is room for these");
        add(letter);
        stamps.trim(&scene);
        assert!(stamps.take_glyphs_invalidated());
        assert!(!stamps.take_glyphs_invalidated(), "it says it once");
        assert_eq!(add(symbol("b")).tile_id.0, tiles[1].tile_id.0);
        let kept = stamps.0.borrow();
        assert_eq!(kept.tiles.len(), 1);
        assert!(kept.pixels.contains_key(&tiles[1].tile_id.0));
    }

    #[test]
    fn a_letter_keeps_its_pixels_and_a_bigger_symbol_gets_smaller() {
        let letter = stamped(2, &[0, 255, 51, 0], scaled(3.0, 4.0, 2.0, 2.0));
        assert_eq!(
            [
                letter[4 * SIDE + 3][3],
                letter[4 * SIDE + 4][3],
                letter[5 * SIDE + 3][3]
            ],
            [0, 255, 51]
        );

        let symbol = stamped(
            4,
            &[255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 255, 0, 0, 0, 0, 255],
            scaled(0.0, 0.0, 2.0, 2.0),
        );
        assert_eq!(
            [
                symbol[0][3],
                symbol[1][3],
                symbol[SIDE][3],
                symbol[SIDE + 1][3]
            ],
            [255, 0, 0, 128]
        );
    }
}
