//! Whether the links of the other apps come to Bruma. Only the button of the welcome changes it, and macOS asks first.

use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSError, NSString, NSURL, ns_string};

use bruma_core::address::inner::Inner;

use crate::browser::Browser;

impl Browser {
    pub(super) fn is_default(&self) -> bool {
        let link = NSURL::URLWithString(ns_string!("https://bruma.invalid/"));
        let own =
            link.and_then(|link| NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&link));
        let path = own.and_then(|own| own.path());
        path.is_some_and(|path| path == NSBundle::mainBundle().bundlePath())
    }

    /// An automated run never changes the settings of the system.
    pub(super) fn make_default(&self) {
        if !self.is_automated() {
            let this = Arc::new(MainThreadBound::new(self.retain(), self.mtm()));
            open_with_bruma(this, &["http", "https"]);
        }
    }
}

/// One after the other: macOS asks for the first one, and the second one only follows a yes.
fn open_with_bruma(browser: Arc<MainThreadBound<Retained<Browser>>>, schemes: &'static [&str]) {
    let Some((scheme, rest)) = schemes.split_first() else {
        return;
    };
    let done = RcBlock::new(move |error: *mut NSError| {
        let browser = Arc::clone(&browser);
        let is_done = error.is_null();
        // It comes in any thread.
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue");
            browser.get(mtm).inner_changed(Inner::Welcome);
            if is_done {
                open_with_bruma(browser, rest);
            }
        });
    });
    NSWorkspace::sharedWorkspace()
        .setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
            &NSBundle::mainBundle().bundleURL(),
            &NSString::from_str(scheme),
            Some(&done),
        );
}
