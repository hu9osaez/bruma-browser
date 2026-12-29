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
    NSBitmapFormat, NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation,
    NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSImageInterpolation,
};
use objc2_core_graphics::*;
use objc2_foundation::*;
use objc2_web_kit::WKWebView;

use bruma_core::history;
use bruma_core::session::{TAB_ICON_SIDE as SIDE, TabIconPixels};

use crate::browser::Browser;
use crate::page::tab::{self, Page};
use crate::start::SiteIcon;

const TILE_SIDE: usize = 64;
/// Of a file. Nobody needs more for a picture this small.
const MOST: usize = 1 << 20;
/// Of `_WKLinkIconType`. The others are for a home screen.
const FAVICON: isize = 0;

/// What WebKit wants to know: who takes the file, or null for nobody.
pub type Taker = Block<dyn Fn(*mut Block<dyn Fn(*mut NSData)>)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    origin: Origin,
    pub picture: Arc<RenderImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    secure: bool,
    host: String,
    port: isize,
}

impl Origin {
    fn of(address: Option<&NSURL>) -> Option<Self> {
        let address = address?;
        let (secure, port) = match address.scheme()?.to_string().as_str() {
            "http" => (false, 80),
            "https" => (true, 443),
            _ => return None,
        };
        Some(Self {
            secure,
            host: address.host()?.to_string().to_ascii_lowercase(),
            port: address.port().map_or(port, |port| port.integerValue()),
        })
    }
}

impl Icon {
    /// `picture` has only pixels, whatever the file was.
    fn new(origin: Origin, picture: &NSImage) -> Option<Self> {
        let (mut pixels, ()) = draw(picture, SIDE, |_| ())?;
        // GPUI wants the colors without the opacity in them.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]).max(1);
            for part in &mut pixel[..3] {
                *part = (u32::from(*part) * 255 / alpha).min(255) as u8;
            }
        }
        Self::from_pixels(origin, pixels)
    }

    pub fn from_saved(address: &NSURL, pixels: &TabIconPixels) -> Option<Self> {
        Self::from_pixels(Origin::of(Some(address))?, pixels.to_vec())
    }

    fn from_pixels(origin: Origin, pixels: Vec<u8>) -> Option<Self> {
        let side = SIDE as u32;
        let pixels = RgbaImage::from_raw(side, side, pixels)?;
        Some(Self {
            origin,
            picture: Arc::new(RenderImage::new([Frame::new(pixels)])),
        })
    }

    pub fn is_for(&self, address: Option<&NSURL>) -> bool {
        Origin::of(address).as_ref() == Some(&self.origin)
    }

    pub fn pixels(&self) -> Option<Box<TabIconPixels>> {
        self.picture.as_bytes(0)?.try_into().ok().map(Box::new)
    }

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

/// The pixels of `picture` in a square, and what `finish` takes from them.
fn draw<T>(
    picture: &NSImage,
    side: usize,
    finish: impl FnOnce(&CGContext) -> T,
) -> Option<(Vec<u8>, T)> {
    let mut pixels = vec![0; side * side * 4];
    // SAFETY: the context ends before the pixels, and its rows have 4 bytes for each pixel.
    let finished = unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let bitmap = CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            side,
            side,
            8,
            side * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
        )?;
        let context = NSGraphicsContext::graphicsContextWithCGContext_flipped(&bitmap, false);
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        context.setImageInterpolation(NSImageInterpolation::High);
        picture.drawInRect_fromRect_operation_fraction(
            fit(picture.size(), side as f64),
            NSRect::ZERO,
            NSCompositingOperation::Copy,
            1.0,
        );
        NSGraphicsContext::restoreGraphicsState_class();
        finish(&bitmap)
    };
    Some((pixels, finished))
}

/// A file with the pixels of `picture`, no bigger than it was.
fn to_png(picture: &NSImage) -> Option<Vec<u8>> {
    let side = width(picture, TILE_SIDE);
    let (_, image) = draw(picture, side, |context| {
        CGBitmapContextCreateImage(Some(context))
    })?;
    let image = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &*image?);
    // SAFETY: no property goes with a type that it should not have.
    let png = unsafe {
        image.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    };
    png.map(|png| png.to_vec())
}

/// How many pixels of `picture` somebody would see in a square of `side`.
fn width(picture: &NSImage, side: usize) -> usize {
    (picture.size().width as usize).clamp(1, side)
}

/// As big as it can be in the middle of the square, with its own shape.
fn fit(size: NSSize, side: f64) -> NSRect {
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
        // The tab can be on its way to another site, and the icon is of the page that is there.
        let shown = tab::url_on_screen(page);
        let Some(origin) = Origin::of(shown.as_deref()).filter(|_| kind == FAVICON) else {
            return taker.call((ptr::null_mut(),));
        };
        let (this, page) = (self.retain(), page.retain());
        let take = RcBlock::new(move |file: *mut NSData| {
            // SAFETY: WebKit passes a valid object or null.
            let file = unsafe { file.as_ref() };
            if let Some(file) = file.filter(|file| (1..=MOST).contains(&file.length())) {
                this.draw_icon(&page, origin.clone(), file);
                this.keep_tile_icon(&page, shown.as_deref(), file);
            }
        });
        taker.call((RcBlock::as_ptr(&take),));
    }

    pub fn icon_of(&self, url: &NSURL) -> Option<Retained<NSImage>> {
        let origin = Origin::of(Some(url))?;
        let tabs = self.tabs().0.into_iter().filter(|tab| !tab.is_private());
        let mut icons = tabs.filter_map(|tab| tab.icon);
        icons.find(|icon| icon.origin == origin)?.image()
    }

    fn draw_icon(&self, page: &Page, origin: Origin, file: &NSData) {
        let (this, own) = (self.retain(), page.clone());
        decode(page, file, SIDE, move |picture| {
            if Origin::of(this.url_of(&own).as_deref()).as_ref() == Some(&origin) {
                this.take_icon(&own, origin.clone(), picture);
            }
        });
    }

    /// The new tab shows it when no page of the site is open. What a private tab visits is not kept.
    fn keep_tile_icon(&self, page: &Page, shown: Option<&NSURL>, file: &NSData) {
        let address = shown.and_then(|url| url.absoluteString());
        let address = address.and_then(|url| history::address_to_keep(&url.to_string()));
        let site = address.map(|address| history::site(&address).to_owned());
        let site = site.and_then(|site| self.privacy_of(page).lasting(site));
        let Some(site) = site.filter(|site| self.needs_icon(site, TILE_SIDE)) else {
            return;
        };
        let this = self.retain();
        decode(page, file, TILE_SIDE, move |picture| {
            let width = width(picture, TILE_SIDE);
            if this.needs_icon(&site, width)
                && let Some(picture) = to_png(picture)
            {
                let site = site.clone();
                this.keep_icon(SiteIcon {
                    site,
                    width,
                    picture,
                });
            }
        });
    }

    /// A page can have several. The last one stays, unless one before had more pixels of the ones that are seen.
    fn take_icon(&self, page: &WKWebView, origin: Origin, picture: &NSImage) {
        let width = width(picture, SIDE);
        let is_better = self.awake(page, |awake| {
            let document = awake.document.as_mut()?;
            (width >= document.icon).then(|| document.icon = width)
        });
        if is_better.flatten().is_some()
            && let Some(icon) = Icon::new(origin, picture)
        {
            self.change_icon(page, icon);
            self.sync();
        }
    }
}

/// Asks the process of `page` for the picture in `file`, which nobody here opens.
fn decode(page: &WKWebView, file: &NSData, side: usize, done: impl Fn(&NSImage) + 'static) {
    let drawn = RcBlock::new(move |picture: *mut NSImage, _error: *mut NSError| {
        // SAFETY: WebKit passes a valid object or null.
        if let Some(picture) = unsafe { picture.as_ref() } {
            done(picture);
        }
    });
    let side = side as f64;
    // SAFETY: it copies the size.
    let size = unsafe { NSValue::valueWithSize(NSSize::new(side, side)) };
    // SAFETY: the types of the method, which calls the block once.
    unsafe {
        msg_send![page, _decodeImageData: file, preferredSize: &*size, completionHandler: &*drawn]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_icon_is_as_wide_as_the_square_and_in_its_middle() {
        let rect = fit(NSSize::new(16.0, 8.0), 32.0);
        assert_eq!(
            rect,
            NSRect::new(NSPoint::new(0.0, 8.0), NSSize::new(32.0, 16.0))
        );
    }
}
