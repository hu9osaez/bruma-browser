//! Keeps Bruma from promising passkeys that it cannot use.
//!
//! macOS only lets a browser use them with a permission that Apple gives, and without it every request fails at once, also
//! with a security key or a phone. WebKit takes that into account in the two old questions of a site, but not in
//! `getClientCapabilities`, which says that all of it works. The script makes the new answer follow the old ones, so it
//! changes nothing in a browser with the permission.

use objc2::MainThreadOnly;
use objc2_foundation::ns_string;
use objc2_web_kit::{WKUserContentController, WKUserScript, WKUserScriptInjectionTime};

/// For every document that starts under `controller`.
pub fn tell_the_truth(controller: &WKUserContentController) {
    unsafe {
        controller.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(controller.mtm()),
                ns_string!(include_str!("passkeys.js")),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
            ),
        );
    }
}
