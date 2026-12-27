//! How a page looked when it went to sleep, for the view that waits in its place. It is only in memory, and encoded: as
//! pixels each one would take a hundred times more.

use std::cell::Cell;
use std::ptr;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSBitmapImageRepPropertyKey, NSImage,
    NSImageCompressionFactor,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::*;
use objc2_web_kit::WKSnapshotConfiguration;

use bruma_core::lasting::Privacy;

use crate::browser::Browser;
use crate::page::tab::Page;

/// Enough to recognize a page under the fog.
const QUALITY: f64 = 0.6;
/// In seconds. A page that does not answer sleeps without its look. On a busy Mac one that WebKit suspended took 3 seconds to
/// run again, and nobody waits for it.
const PATIENCE: f64 = 5.0;

/// The bytes of a JPEG.
pub struct Look(Retained<NSData>);

impl Look {
    fn of(image: &NSImage) -> Option<Self> {
        // SAFETY: the image keeps its size and has no other context to draw in.
        let image =
            unsafe { image.CGImageForProposedRect_context_hints(ptr::null_mut(), None, None) }?;
        let image = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
        let quality = NSNumber::new_f64(QUALITY);
        // SAFETY: the name goes with a number.
        let bytes = unsafe {
            let options = NSDictionary::<NSBitmapImageRepPropertyKey, AnyObject>::from_slices(
                &[NSImageCompressionFactor],
                &[&**quality],
            );
            image.representationUsingType_properties(NSBitmapImageFileType::JPEG, &options)
        };
        bytes.map(Self)
    }

    /// All its pixels, which go away with the image.
    pub fn image(&self) -> Option<Retained<CGImage>> {
        NSBitmapImageRep::imageRepWithData(&self.0)?.CGImage()
    }
}

impl Browser {
    /// How `page` looks now. Nothing for a private one, for one of Bruma, and when it takes too long. `answer` is called once.
    pub fn take_look(&self, page: &Page, answer: impl FnOnce(Option<Look>) + 'static) {
        let points = page.bounds().size.width;
        let is_private = self.privacy_of(page) == Privacy::Private;
        if is_private || self.inner_of(page).is_some() || points < 1.0 {
            return answer(None);
        }
        let first = Rc::new(Cell::new(Some(answer)));
        let late = first.clone();
        let taken = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
            if let Some(answer) = first.take() {
                // SAFETY: WebKit passes a valid object or null.
                answer(unsafe { image.as_ref() }.and_then(Look::of));
            }
        });
        let give_up = RcBlock::new(move |_| {
            if let Some(answer) = late.take() {
                answer(None);
            }
        });
        // One pixel for each point is enough under the fog, also on a screen that has more.
        let width = points / self.window().backingScaleFactor();
        // SAFETY: the main thread schedules the timer and runs it.
        unsafe {
            let how = WKSnapshotConfiguration::new(self.mtm());
            how.setSnapshotWidth(Some(&NSNumber::new_f64(width)));
            // Nobody sees the page, so no update of the screen comes.
            how.setAfterScreenUpdates(false);
            page.takeSnapshotWithConfiguration_completionHandler(Some(&how), &taken);
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(PATIENCE, false, &give_up);
        }
    }
}
