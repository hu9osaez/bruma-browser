// One window with one WKWebView: the Rust arm of the language comparison.
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest, ns_string};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};

fn main() {
    let url = std::env::args().nth(1).expect("url");
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let frame = NSRect::new(NSPoint::new(40.0, 60.0), NSSize::new(1280.0, 800.0));
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable;
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false)
    };
    win.setTitle(ns_string!("Rust"));
    let view: Retained<WKWebView> = unsafe {
        let cfg = WKWebViewConfiguration::new(mtm);
        cfg.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &cfg)
    };
    win.setContentView(Some(&view));
    let url = NSURL::URLWithString(&NSString::from_str(&url)).unwrap();
    unsafe { view.loadRequest(&NSURLRequest::requestWithURL(&url)) };
    win.makeKeyAndOrderFront(None);
    app.run();
}
