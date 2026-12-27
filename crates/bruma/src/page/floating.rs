//! A video that floats over the other windows, by a command of the person or by a button of the page.
//!
//! The names that allow it and that tell whether there is one are private. Bruma allows it only when it has both, because
//! a tab with a video that it does not know about would go to sleep and take the video away. Without them a page gets the
//! error that it always got.

use block2::RcBlock;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{ClassType, MainThreadOnly, msg_send, sel};
use objc2_app_kit::NSBeep;
use objc2_foundation::{NSError, NSNumber, ns_string};
use objc2_web_kit::{WKFullscreenState, WKWebView, WKWebViewConfiguration};

use crate::browser::Browser;
use crate::page::sleep::world;
use crate::page::tab::{Page, Tab};

pub fn allow(configuration: &WKWebViewConfiguration) {
    let preferences = unsafe { configuration.preferences() };
    let name = sel!(_setAllowsPictureInPictureMediaPlayback:);
    if can_tell() && preferences.respondsToSelector(name) {
        // SAFETY: it takes a boolean and returns nothing.
        unsafe { msg_send![&preferences, _setAllowsPictureInPictureMediaPlayback: true] }
    }
}

fn can_tell() -> bool {
    let name = sel!(_allMediaPresentationsClosed);
    WKWebView::class().instance_method(name).is_some()
}

/// Whether a video of `page` floats.
pub fn has_video(page: &WKWebView) -> bool {
    // One in full screen counts as open for WebKit too.
    let is_full = unsafe { page.fullscreenState() } != WKFullscreenState::NotInFullscreen;
    // SAFETY: it takes nothing and returns a boolean.
    !is_full && can_tell() && unsafe { !msg_send![page, _allMediaPresentationsClosed] }
}

impl Browser {
    /// The tab with a video that floats, which can be any.
    pub fn floating_tab(&self) -> Option<(usize, Page)> {
        let tabs = self.tabs().0;
        let mut pages = tabs.iter().map(Tab::page).enumerate();
        pages.find_map(|(index, page)| Some((index, page.filter(|page| has_video(page))?.clone())))
    }

    /// Takes the video that floats back to its page. Without one, the biggest one that plays in front floats.
    pub fn toggle_floating(&self) {
        if let Some((_, page)) = self.floating_tab() {
            return unsafe { page.closeAllMediaPresentationsWithCompletionHandler(None) };
        }
        let Some(page) = self.front_page() else {
            return NSBeep();
        };
        let answered = RcBlock::new(|floats: *mut AnyObject, _error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            let floats = unsafe { floats.as_ref() }.and_then(|it| it.downcast_ref::<NSNumber>());
            if !floats.is_some_and(NSNumber::as_bool) {
                NSBeep();
            }
        });
        unsafe {
            page.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                ns_string!(include_str!("floating.js")),
                None,
                None,
                &world(self.mtm()),
                Some(&answered),
            );
        }
    }
}
