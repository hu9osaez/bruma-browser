//! The icon of a site, for its tab. WebKit asks for the file as the page would, and the process of the page draws it,
//! because the one of Bruma never opens a picture that a site sends.

use std::ptr;
use std::sync::Arc;

use block2::{Block, RcBlock};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{AnyThread, Message, msg_send, sel};
use objc2_app_kit::{
    NSBitmapFormat, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace,
    NSGraphicsContext, NSImage, NSImageInterpolation,
};
use objc2_core_graphics::*;
use objc2_foundation::*;
use objc2_web_kit::WKWebView;

use crate::browser::Browser;
use crate::page::tab::Page;
use crate::sites::blocker;

/// In pixels, for a place of half as many points.
const SIDE: usize = 32;
/// Of a file. Nobody needs more for a picture this small.
const MOST: usize = 1 << 20;
/// Of `_WKLinkIconType`. The others are for a home screen.
const FAVICON: isize = 0;

/// What WebKit wants to know: who takes the file, or null for nobody.
pub type Taker = Block<dyn Fn(*mut Block<dyn Fn(*mut NSData)>)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// The one that gave it. In any other it says nothing.
    pub site: String,
    pub picture: Arc<RenderImage>,
}

impl Icon {
    /// `picture` has only pixels, whatever the file was.
    fn new(site: String, picture: &NSImage) -> Option<Self> {
        let mut pixels = vec![0; SIDE * SIDE * 4];
        // SAFETY: the context ends before the pixels, and its rows have 4 bytes for each pixel.
        unsafe {
            let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
            let context = CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                SIDE,
                SIDE,
                8,
                SIDE * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
            )?;
            let context = NSGraphicsContext::graphicsContextWithCGContext_flipped(&context, false);
            NSGraphicsContext::saveGraphicsState_class();
            NSGraphicsContext::setCurrentContext(Some(&context));
            context.setImageInterpolation(NSImageInterpolation::High);
            picture.drawInRect_fromRect_operation_fraction(
                fit(picture.size()),
                NSRect::ZERO,
                NSCompositingOperation::Copy,
                1.0,
            );
            NSGraphicsContext::restoreGraphicsState_class();
        }
        // GPUI wants the colors without the opacity in them.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]).max(1);
            for part in &mut pixel[..3] {
                *part = (u32::from(*part) * 255 / alpha).min(255) as u8;
            }
        }
        let side = SIDE as u32;
        let pixels = RgbaImage::from_raw(side, side, pixels)?;
        Some(Self {
            site,
            picture: Arc::new(RenderImage::new([Frame::new(pixels)])),
        })
    }

    /// The same for a view of AppKit.
    pub fn image(&self) -> Option<Retained<NSImage>> {
        let pixels = self.picture.as_bytes(0)?;
        let side = SIDE as isize;
        // SAFETY: without planes it makes its own memory, for these measures.
        let picture = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                ptr::null_mut(),
                side,
                side,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                NSBitmapFormat::AlphaNonpremultiplied,
                side * 4,
                32,
            )
        }?;
        // SAFETY: it has 4 bytes for each pixel, as `pixels`, and nobody else has it yet.
        let own = unsafe { std::slice::from_raw_parts_mut(picture.bitmapData(), pixels.len()) };
        let own = own.as_chunks_mut::<4>().0;
        for (to, [blue, green, red, alpha]) in own.iter_mut().zip(pixels.as_chunks::<4>().0) {
            *to = [*red, *green, *blue, *alpha];
        }
        let size = NSSize::new(side as f64 / 2.0, side as f64 / 2.0);
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        image.addRepresentation(&picture);
        Some(image)
    }

    /// The color there, as a page writes it.
    pub fn middle(&self) -> String {
        let pixels = self.picture.as_bytes(0).expect("the only frame");
        let start = (SIDE / 2 * SIDE + SIDE / 2) * 4;
        let [blue, green, red] = [0, 1, 2].map(|part| pixels[start + part]);
        format!("#{red:02x}{green:02x}{blue:02x}")
    }
}

/// As big as it can be in the middle of the square, with its own shape.
fn fit(size: NSSize) -> NSRect {
    let side = SIDE as f64;
    let scale = side / size.width.max(size.height).max(1.0);
    let size = NSSize::new(size.width * scale, size.height * scale);
    let corner = NSPoint::new((side - size.width) / 2.0, (side - size.height) / 2.0);
    NSRect::new(corner, size)
}

pub fn listen(page: &WKWebView, browser: &Browser) {
    let can = |name| page.respondsToSelector(name);
    if can(sel!(_setIconLoadingDelegate:))
        && can(sel!(_decodeImageData:preferredSize:completionHandler:))
    {
        // SAFETY: `Browser` implements the only method that WebKit calls, and lives as long as the app.
        unsafe { msg_send![page, _setIconLoadingDelegate: browser] }
    }
}

impl Browser {
    /// WebKit found an icon in a page, and it asks once for each.
    pub fn icon_found(&self, page: &WKWebView, icon: &AnyObject, taker: &Taker) {
        // SAFETY: `_WKLinkIconParameters` has it.
        let kind: isize = unsafe { msg_send![icon, iconType] };
        let Some(site) = blocker::site(self.url_of(page).as_deref()).filter(|_| kind == FAVICON)
        else {
            return taker.call((ptr::null_mut(),));
        };
        let (this, page) = (self.retain(), page.retain());
        let take = RcBlock::new(move |file: *mut NSData| {
            // SAFETY: WebKit passes a valid object or null.
            let file = unsafe { file.as_ref() };
            if let Some(file) = file.filter(|file| (1..=MOST).contains(&file.length())) {
                this.draw_icon(&page, site.clone(), file);
            }
        });
        taker.call((RcBlock::as_ptr(&take),));
    }

    /// The one that an open tab has for the site of `url`. A private one keeps it to itself.
    pub fn icon_of(&self, url: &NSURL) -> Option<Retained<NSImage>> {
        let site = blocker::site(Some(url))?;
        let tabs = self.tabs().0.into_iter().filter(|tab| !tab.is_private());
        let mut icons = tabs.filter_map(|tab| tab.icon);
        icons.find(|icon| icon.site == site)?.image()
    }

    fn draw_icon(&self, page: &Page, site: String, file: &NSData) {
        let (this, own) = (self.retain(), page.clone());
        let drawn = RcBlock::new(move |picture: *mut NSImage, _error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            let Some(picture) = (unsafe { picture.as_ref() }) else {
                return;
            };
            // Somebody may have gone to another site since.
            if blocker::site(this.url_of(&own).as_deref()).as_ref() == Some(&site) {
                this.take_icon(&own, site.clone(), picture);
            }
        });
        let side = SIDE as f64;
        // SAFETY: it copies the size.
        let size = unsafe { NSValue::valueWithSize(NSSize::new(side, side)) };
        // SAFETY: the types of the method, which calls the block once.
        unsafe {
            msg_send![page, _decodeImageData: file, preferredSize: &*size, completionHandler: &*drawn]
        }
    }

    /// A page can have several. The last one stays, unless one before had more pixels of the ones that are seen.
    fn take_icon(&self, page: &WKWebView, site: String, picture: &NSImage) {
        let width = (picture.size().width as usize).min(SIDE);
        let is_better = self.awake(page, |awake| {
            let document = awake.document.as_mut()?;
            (width >= document.icon).then(|| document.icon = width)
        });
        if is_better.flatten().is_some()
            && let Some(icon) = Icon::new(site, picture)
        {
            self.change_icon(page, icon);
            self.sync();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_icon_is_as_wide_as_the_square_and_in_its_middle() {
        let rect = fit(NSSize::new(16.0, 8.0));
        assert_eq!(
            rect,
            NSRect::new(NSPoint::new(0.0, 8.0), NSSize::new(32.0, 16.0))
        );
    }
}
