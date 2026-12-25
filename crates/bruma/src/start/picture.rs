//! The picture that a person puts behind the new tab. Bruma keeps a copy as big as the screen, already dark enough for the
//! text over it, and only has it in memory while some new tab shows it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, class, msg_send};
use objc2_app_kit::*;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::*;
use objc2_foundation::*;

use bruma_core::disk;
use bruma_core::newtab::background::{Background, shade};

use crate::browser::Browser;

const FILE: &str = "newtab-picture.jpg";
/// Parts of a side, to look for the lightest one.
const PARTS: usize = 16;
const QUALITY: f64 = 0.85;

pub struct Picture(CFRetained<CGImage>);

impl Picture {
    pub fn contents(&self) -> &AnyObject {
        // SAFETY: a type of Core Foundation is an object, which a layer takes as it is.
        unsafe { &*ptr::from_ref::<CGImage>(&self.0).cast() }
    }
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static NSString;
    static kCGImageSourceCreateThumbnailWithTransform: &'static NSString;
    static kCGImageSourceThumbnailMaxPixelSize: &'static NSString;
    static kCGImagePropertyPixelWidth: &'static NSString;
    static kCGImagePropertyPixelHeight: &'static NSString;

    fn CGImageSourceCreateWithURL(url: &NSURL, options: *const NSDictionary) -> *mut AnyObject;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: &AnyObject,
        index: usize,
        options: *const NSDictionary,
    ) -> *mut NSDictionary<NSString, AnyObject>;
    fn CGImageSourceCreateImageAtIndex(
        source: &AnyObject,
        index: usize,
        options: *const NSDictionary,
    ) -> *mut CGImage;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: &AnyObject,
        index: usize,
        options: *const NSDictionary<NSString, AnyObject>,
    ) -> *mut CGImage;
}

/// Makes `panel` offer only pictures.
pub fn only_pictures(panel: &NSOpenPanel) {
    // SAFETY: both methods exist since macOS 11, with these types.
    unsafe {
        let kind: Option<Retained<AnyObject>> =
            msg_send![class!(UTType), typeWithIdentifier: ns_string!("public.image")];
        if let Some(kind) = kind {
            let kinds = NSArray::from_retained_slice(&[kind]);
            let _: () = msg_send![panel, setAllowedContentTypes: &*kinds];
        }
    }
}

fn open(file: &Path) -> Option<Retained<AnyObject>> {
    let url = NSURL::from_file_path(file)?;
    // SAFETY: the function returns an object that the caller owns, or null.
    unsafe { Retained::from_raw(CGImageSourceCreateWithURL(&url, ptr::null())) }
}

/// SAFETY: `image` has to be null or an image that the caller owns.
unsafe fn owned(image: *mut CGImage) -> Option<CFRetained<CGImage>> {
    NonNull::new(image).map(|image| unsafe { CFRetained::from_raw(image) })
}

/// The picture of `file` in no more pixels than it needs to fill `screen`. Only those are ever in memory.
fn reduced(file: &Path, screen: NSSize) -> Option<CFRetained<CGImage>> {
    let source = open(file)?;
    // SAFETY: the function returns a dictionary that the caller owns, or null.
    let facts =
        unsafe { Retained::from_raw(CGImageSourceCopyPropertiesAtIndex(&source, 0, ptr::null())) }?;
    let side = |name: &NSString| {
        let side = facts.objectForKey(name)?.downcast::<NSNumber>().ok()?;
        Some(side.as_f64()).filter(|side| *side >= 1.0)
    };
    // SAFETY: constants of the system.
    let (width, height) = unsafe {
        (
            side(kCGImagePropertyPixelWidth)?,
            side(kCGImagePropertyPixelHeight)?,
        )
    };
    // A photo can be on its side, so the scale has to be enough both ways.
    let (long, short) = (width.max(height), width.min(height));
    let most = screen.width.max(screen.height);
    let scale = (most / short).min(1.0);
    let longest = (long * scale).min(2.0 * most).ceil();
    let (yes, longest) = (NSNumber::new_bool(true), NSNumber::new_f64(longest));
    // SAFETY: the names go with these types, and the function returns an image that the caller owns, or null.
    unsafe {
        let options = NSDictionary::<NSString, AnyObject>::from_slices(
            &[
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ],
            &[&**yes, &**yes, &**longest],
        );
        owned(CGImageSourceCreateThumbnailAtIndex(&source, 0, &*options))
    }
}

/// `file` as it goes behind the new tab: with the shape of the screen, and dark.
fn prepare(file: &Path, screen: NSSize) -> Option<Retained<NSData>> {
    let image = reduced(file, screen)?;
    let (width, height) = (
        CGImage::width(Some(&image)) as f64,
        CGImage::height(Some(&image)) as f64,
    );
    let scale = (screen.width / width).max(screen.height / height);
    // A small picture stays small: the screen makes it bigger without taking memory.
    let shrink = scale.min(1.0);
    let part = NSSize::new(
        (screen.width / scale * shrink).round().max(1.0),
        (screen.height / scale * shrink).round().max(1.0),
    );
    let whole = NSSize::new(width * shrink, height * shrink);
    let corner = NSPoint::new(
        (part.width - whole.width) / 2.0,
        (part.height - whole.height) / 2.0,
    );
    let (columns, rows) = (part.width as usize, part.height as usize);
    let mut pixels = vec![0_u8; columns * rows * 4];
    // SAFETY: the context ends before the pixels, and its rows have 4 bytes for each pixel.
    let image = unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let context = CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            columns,
            rows,
            8,
            columns * 4,
            Some(&space),
            CGImageAlphaInfo::NoneSkipLast.0,
        )?;
        CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::High);
        CGContext::draw_image(Some(&context), NSRect::new(corner, whole), Some(&image));
        let black = shade(lightest(
            std::slice::from_raw_parts(pixels.as_ptr(), pixels.len()),
            columns,
        ));
        CGContext::set_rgb_fill_color(Some(&context), 0.0, 0.0, 0.0, black);
        CGContext::fill_rect(Some(&context), NSRect::new(NSPoint::ZERO, part));
        CGBitmapContextCreateImage(Some(&context))?
    };
    let image = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    let quality = NSNumber::new_f64(QUALITY);
    // SAFETY: the name goes with a number.
    unsafe {
        let look = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSImageCompressionFactor],
            &[&**quality],
        );
        image.representationUsingType_properties(NSBitmapImageFileType::JPEG, &look)
    }
}

/// How light the lightest part of a picture is, from 0 to 1.
fn lightest(pixels: &[u8], columns: usize) -> f64 {
    let rows = pixels.len() / 4 / columns;
    let mut parts = [(0_u64, 0_u64); PARTS * PARTS];
    for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (row, column) = (index / columns, index % columns);
        let (sum, count) = &mut parts[row * PARTS / rows * PARTS + column * PARTS / columns];
        let [red, green, blue, _] = pixel.map(u64::from);
        *sum += 213 * red + 715 * green + 72 * blue;
        *count += 1;
    }
    let light = parts.iter().filter(|(_, count)| *count > 0);
    light
        .map(|(sum, count)| *sum as f64 / *count as f64 / 255_000.0)
        .fold(0.0, f64::max)
}

impl Browser {
    fn picture_file(&self) -> Option<PathBuf> {
        Some(self.start().folder.as_ref()?.join(FILE))
    }

    /// The one that the new tabs share.
    pub(super) fn picture(&self) -> Option<Rc<Picture>> {
        let shared = &self.start().picture;
        if let Some(picture) = shared.borrow().upgrade() {
            return Some(picture);
        }
        let source = open(&self.picture_file()?)?;
        // SAFETY: the function returns an image that the caller owns, or null.
        let image = unsafe { owned(CGImageSourceCreateImageAtIndex(&source, 0, ptr::null())) }?;
        let picture = Rc::new(Picture(image));
        shared.replace(Rc::downgrade(&picture));
        Some(picture)
    }

    pub(super) fn keep_picture(&self, file: &Path) -> Result<(), &'static str> {
        let own = self.picture_file().ok_or("nowhere to keep it")?;
        let picture = prepare(
            file,
            biggest_screen(self.window(), objc2::MainThreadOnly::mtm(self)),
        );
        let picture = picture.ok_or("not a picture")?;
        disk::replace(&own, picture.to_vec()).map_err(|_: io::Error| "it could not be kept")?;
        self.start().picture.take();
        self.start()
            .kept()
            .change(|now| now.background = Background::Picture);
        Ok(())
    }

    /// Nobody needs the copy any more.
    pub(super) fn forget_picture(&self) {
        self.start().picture.take();
        if let Some(file) = self.picture_file() {
            let _ = fs::remove_file(file);
        }
    }
}

/// In pixels.
fn biggest_screen(window: &NSWindow, mtm: MainThreadMarker) -> NSSize {
    let sizes = NSScreen::screens(mtm).to_vec().into_iter().map(|screen| {
        let (size, scale) = (screen.frame().size, screen.backingScaleFactor());
        NSSize::new(size.width * scale, size.height * scale)
    });
    let area = |size: &NSSize| size.width * size.height;
    let biggest = sizes.max_by(|one, other| area(one).total_cmp(&area(other)));
    biggest.unwrap_or_else(|| window.frame().size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_corner_counts_as_much_as_a_light_picture() {
        let (columns, rows) = (64, 32);
        let mut pixels = vec![0_u8; columns * rows * 4];
        assert_eq!(lightest(&pixels, columns), 0.0);
        for row in 0..2 {
            for column in 0..4 {
                let start = (row * columns + column) * 4;
                pixels[start..start + 3].fill(255);
            }
        }
        assert!(lightest(&pixels, columns) > 0.99);
    }
}
