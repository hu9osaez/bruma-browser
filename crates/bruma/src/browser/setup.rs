//! Makes the window, the pages and the folders that a browser starts with.

use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::sites::{Rule, Sites};
use bruma_extensions::package::Id;

use super::BUTTONS;
use crate::automation::{self, Config};
use crate::extensions;
use crate::page::tab::Page;
use crate::page::{floating, inspector, sleep};
use crate::window::bar::BarButton;

pub(super) fn new_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1280.0, 800.0));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: `Ivars` owns the window, so closing it must not release it.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setContentMinSize(NSSize::new(480.0, 240.0));
    window.setRestorable(false);
    window.center();
    window
}

pub(super) fn new_progress(content: &NSView, mtm: MainThreadMarker) -> Retained<NSBox> {
    let bar = NSBox::new(mtm);
    bar.setBoxType(NSBoxType::Custom);
    bar.setBorderWidth(0.0);
    bar.setFillColor(&NSColor::controlAccentColor());
    content.addSubview(&bar);
    bar
}

/// `site` is the one that the button is about.
pub(super) fn dress(button: &BarButton, index: usize, site: Option<&str>) {
    let (symbol, label, _) = &BUTTONS[index];
    let label = match site {
        Some(site) => NSString::from_str(&format!("{label} en {site}")),
        None => NSString::from_str(label),
    };
    if button.toolTip().as_ref() == Some(&label) {
        return;
    }
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&label),
    );
    button.dress(image.as_deref(), &label);
    button.setTag(index as NSInteger);
}

pub fn new_configuration(mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        let agent = format!("Version/{} Safari/605.1.15", safari_version());
        configuration.setApplicationNameForUserAgent(Some(&NSString::from_str(&agent)));
        let preferences = configuration.preferences();
        // `open_window` decides. WebKit would block the ones that come late without a word.
        preferences.setJavaScriptCanOpenWindowsAutomatically(true);
        preferences.setElementFullscreenEnabled(true);
        configuration
    }
}

pub fn use_proxy(store: &WKWebsiteDataStore, port: Option<u16>) {
    if let Some(port) = port {
        let proxies = NSArray::from_retained_slice(&[automation::proxy(port)]);
        // SAFETY: the property takes an array of proxy configurations.
        let _: () = unsafe { msg_send![store, setProxyConfigurations: &*proxies] };
    }
}

/// Where what a run leaves for the next one is. `None` for one that leaves nothing.
pub fn profile(config: Option<&Config>) -> Option<PathBuf> {
    config.map_or_else(|| Some(support_folder()), |config| config.profile.clone())
}

/// Where the app keeps what is not a setting.
pub(super) fn support_folder() -> PathBuf {
    let support = user_folder(NSSearchPathDirectory::ApplicationSupportDirectory)
        .expect("a user has an Application Support folder");
    support.join("app.bruma.Bruma")
}

/// The sites without blocking of the first versions, which kept them somewhere else.
pub(super) fn old_sites() -> Sites {
    let key = ns_string!("sitesWithoutBlocking");
    let old = NSUserDefaults::standardUserDefaults().stringArrayForKey(key);
    let names = old.iter().flatten();
    Sites::new(
        names
            .map(|name| (name.to_string(), Rule::ShowsAds))
            .collect(),
    )
}

pub(super) fn user_folder(kind: NSSearchPathDirectory) -> Option<PathBuf> {
    let user = NSSearchPathDomainMask::UserDomainMask;
    NSFileManager::defaultManager()
        .URLForDirectory_inDomain_appropriateForURL_create_error(kind, user, None, true)
        .ok()?
        .to_file_path()
}

/// Sites serve their Safari version to a browser that looks like the Safari of this system.
pub(super) fn safari_version() -> String {
    NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))
        .and_then(|safari| {
            safari.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
        })
        .and_then(|version| version.downcast::<NSString>().ok())
        .map_or_else(|| "26.0".into(), |version| version.to_string())
}

/// `extension` is the one that the configuration comes from.
pub(super) fn new_page(
    configuration: &WKWebViewConfiguration,
    extension: Option<&Id>,
    frame: NSRect,
    mtm: MainThreadMarker,
) -> Page {
    unsafe {
        // What a page blocks depends on its site. Pop-ups come with the controller of their opener.
        let controller = WKUserContentController::new(mtm);
        sleep::watch_edits(&controller);
        if extension.is_some() {
            extensions::add_what_chrome_has(&controller);
        }
        configuration.setUserContentController(&controller);
        inspector::allow(configuration);
        floating::allow(configuration);
        let page =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, configuration);
        page.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        page.setAllowsBackForwardNavigationGestures(true);
        page.setAllowsMagnification(true);
        page.setInspectable(true);
        page
    }
}
