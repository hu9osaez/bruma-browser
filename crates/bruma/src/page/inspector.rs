//! The web inspector, which is all of WebKit. Bruma only opens and closes it.
//! Its names are private. Without them a person can still inspect the pages of Bruma from Safari.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{msg_send, sel};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

/// Adds "Inspeccionar elemento" to the menu of the pages with this configuration.
pub fn allow(configuration: &WKWebViewConfiguration) {
    let preferences = unsafe { configuration.preferences() };
    if preferences.respondsToSelector(sel!(_setDeveloperExtrasEnabled:)) {
        // SAFETY: it takes a boolean and returns nothing.
        unsafe { msg_send![&preferences, _setDeveloperExtrasEnabled: true] }
    }
}

pub fn is_open(page: &WKWebView) -> bool {
    // SAFETY: it takes nothing and returns a boolean.
    of(page).is_some_and(|inspector| unsafe { msg_send![&inspector, isConnected] })
}

pub fn toggle(page: &WKWebView) -> Result<(), &'static str> {
    let inspector = of(page).ok_or("no inspector")?;
    // SAFETY: both take nothing and return nothing.
    unsafe {
        if is_open(page) {
            let _: () = msg_send![&inspector, close];
        } else {
            let _: () = msg_send![&inspector, show];
        }
    }
    Ok(())
}

fn of(page: &WKWebView) -> Option<Retained<AnyObject>> {
    if !page.respondsToSelector(sel!(_inspector)) {
        return None;
    }
    // SAFETY: it takes nothing and returns the inspector of the page.
    let inspector: Option<Retained<AnyObject>> = unsafe { msg_send![page, _inspector] };
    let has_names = |inspector: &Retained<AnyObject>| {
        let names = [sel!(isConnected), sel!(show), sel!(close)];
        let class = inspector.class();
        names
            .iter()
            .all(|name| class.instance_method(*name).is_some())
    };
    inspector.filter(has_names)
}
