// extension <unpacked-extension-dir> <page-url>: load a Chrome extension from Rust and print what it did to a page.
use block2::RcBlock;
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_foundation::*;
use objc2_web_kit::*;

fn spin(seconds: f64) { NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds)); }

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let frame = NSRect::new(NSPoint::new(900.0, 40.0), NSSize::new(900.0, 600.0));
    unsafe {
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None::<Retained<WKWebExtension>>));
        let s = slot.clone();
        let done = RcBlock::new(move |e: *mut WKWebExtension, err: *mut NSError| {
            let Some(ext) = Retained::retain(e) else {
                eprintln!("load error: {}", err.as_ref().map_or("no reason".into(), |err| err.localizedDescription().to_string()));
                std::process::exit(1);
            };
            *s.borrow_mut() = Some(ext);
        });
        WKWebExtension::extensionWithResourceBaseURL_completionHandler(&NSURL::fileURLWithPath(&NSString::from_str(&a[1])), &done, mtm);
        while slot.borrow().is_none() { spin(0.05); }
        let ext = slot.borrow_mut().take().unwrap();
        let ctx = WKWebExtensionContext::contextForExtension(&ext);
        ctx.setHasAccessToPrivateData(true);
        let ok = WKWebExtensionContextPermissionStatus::GrantedExplicitly;
        for p in ext.requestedPermissions().iter() { ctx.setPermissionStatus_forPermission(ok, &p); }
        for p in ext.allRequestedMatchPatterns().iter() { ctx.setPermissionStatus_forMatchPattern(ok, &p); }
        let conf = WKWebExtensionControllerConfiguration::nonPersistentConfiguration(mtm);
        let ctl = WKWebExtensionController::initWithConfiguration(WKWebExtensionController::alloc(mtm), &conf);
        ctl.loadExtensionContext_error(&ctx).expect("context");
        let cfg = WKWebViewConfiguration::new(mtm);
        cfg.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        cfg.setWebExtensionController(Some(&ctl));
        let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &cfg);
        let win = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, NSWindowStyleMask::Titled, NSBackingStoreType::Buffered, false);
        win.setContentView(Some(&view)); win.orderFront(None);
        spin(10.0);
        view.loadRequest(&NSURLRequest::requestWithURL(&NSURL::URLWithString(&NSString::from_str(&a[2])).unwrap()));
        spin(2.0);
        let said = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
        let run = |js: &str| {
            let said = said.clone();
            view.evaluateJavaScript_completionHandler(&NSString::from_str(js), Some(&RcBlock::new(move |v: *mut AnyObject, err: *mut NSError| {
                if let Some(err) = err.as_ref() { eprintln!("script error: {}", err.localizedDescription()); std::process::exit(1); }
                if let Some(s) = v.as_ref().and_then(|v| v.downcast_ref::<NSString>()) { *said.borrow_mut() = Some(s.to_string()); }
            })));
        };
        run("probe().then(r=>window.r=JSON.stringify(r));null");
        // The page tries two scripts one after the other, and gives six seconds to each.
        for _ in 0..30 { spin(0.5); if said.borrow().is_some() { break; } run("window.r"); }
        match &*said.borrow() {
            Some(said) => println!("{said}"),
            None => { eprintln!("the page did not answer in 15 s"); std::process::exit(1); }
        }
    }
}
