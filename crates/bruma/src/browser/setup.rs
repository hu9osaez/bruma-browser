//! Makes the window, the pages and the folders that a browser starts with.

use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::sites::{Rule, Sites};
use bruma_extensions::package::Id;

use super::BUTTONS;
use crate::automation::{self, Config};
use crate::extensions;
use crate::page::tab::Page;
use crate::page::{floating, inspector, passkeys, sleep, view};
use crate::ui::theme;
use crate::ui::window;
use crate::window::bar::BarButton;

pub(super) fn new_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    let window = window::resizable(NSSize::new(1280.0, 800.0), mtm);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setContentMinSize(NSSize::new(480.0, 240.0));
    window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    window
}

pub(super) fn new_progress(content: &NSView, mtm: MainThreadMarker) -> Retained<NSBox> {
    let bar = theme::filled(theme::ACCENT, 0.0, mtm);
    bar.setAccessibilityElement(true);
    // SAFETY: a constant of AppKit.
    bar.setAccessibilityRole(Some(unsafe { NSAccessibilityProgressIndicatorRole }));
    content.addSubview(&bar);
    bar
}

/// Between the bar and a page of the web, over the page.
pub(super) fn new_line(content: &NSView, mtm: MainThreadMarker) -> Retained<NSBox> {
    let line = theme::thin_line(mtm);
    let all = content.bounds().size;
    line.setFrame(NSRect::new(
        NSPoint::new(0.0, all.height - 1.0),
        NSSize::new(all.width, 1.0),
    ));
    line.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
    );
    line.setHidden(true);
    content.addSubview(&line);
    line
}

/// `site` is the one that the button is about.
pub(super) fn dress(button: &BarButton, index: usize, site: Option<&str>) {
    let (symbol, label, _) = &BUTTONS[index];
    let label = match site {
        Some(site) => say!("bar.on_site", what = t!(*label), site = site),
        None => say!(*label),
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

/// What Bruma calls itself, the same for every site.
///
/// `Version` and `Safari` say which WebKit it has. Without them WhatsApp, Slack and Canva refuse it. They stay as Safari
/// has them, because WhatsApp also refuses a name between them or after them.
pub fn user_agent() -> Retained<NSString> {
    let safari = NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))
        .and_then(|safari| {
            safari.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
        })
        .and_then(|version| version.downcast::<NSString>().ok())
        .map_or_else(|| "26.0".into(), |version| version.to_string());
    NSString::from_str(&format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7; Bruma/{}) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{safari} Safari/605.1.15",
        env!("CARGO_PKG_VERSION"),
    ))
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
        passkeys::tell_the_truth(&controller);
        if extension.is_some() {
            extensions::add_what_chrome_has(&controller);
        }
        configuration.setUserContentController(&controller);
        inspector::allow(configuration);
        floating::allow(configuration);
        let page = view::new(frame, configuration, mtm);
        if extension.is_none() {
            page.setCustomUserAgent(Some(&user_agent()));
        }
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
