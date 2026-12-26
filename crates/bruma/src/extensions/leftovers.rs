//! What the pages of an extension kept, like its local storage and its databases. WebKit has no records of it, so only a
//! page with the address of the extension can delete it. This one is empty: nothing of the extension runs in it.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_extensions::package::Id;

use crate::page::tab::EXTENSION_SCHEME;

/// How long the page can live, in seconds. It needs less than one.
const PATIENCE: f64 = 10.0;

/// Each kind on its own, so that one that fails does not keep the others.
const DELETE: &str = "
    const each = [
        async () => localStorage.clear(),
        async () => {
            for (const { name } of await indexedDB.databases())
                await new Promise(done => {
                    const request = indexedDB.deleteDatabase(name);
                    request.onsuccess = request.onerror = done;
                });
        },
        async () => { for (const name of await caches.keys()) await caches.delete(name); },
        async () => {
            const root = await navigator.storage.getDirectory();
            for await (const name of root.keys()) await root.removeEntry(name, { recursive: true });
        },
    ];
    await Promise.allSettled(each.map(one => one()));
";

struct Work {
    page: Retained<WKWebView>,
    done: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Cleaner` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Option<Work>>]
    struct Cleaner;

    unsafe impl NSObjectProtocol for Cleaner {}

    /// Without it WebKit drops the load and tells nobody.
    unsafe impl WKURLSchemeHandler for Cleaner {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn answer(&self, _page: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let Some(url) = (unsafe { task.request().URL() }) else {
                return;
            };
            let response =
                NSURLResponse::initWithURL_MIMEType_expectedContentLength_textEncodingName(
                    NSURLResponse::alloc(),
                    &url,
                    Some(ns_string!("text/html")),
                    0,
                    None,
                );
            unsafe {
                task.didReceiveResponse(&response);
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _page: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }

    unsafe impl WKNavigationDelegate for Cleaner {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, page: &WKWebView, _navigation: Option<&WKNavigation>) {
            // What is deleted from a database stays in its file until nobody has it open. Then WebKit removes the file, so
            // this page has to end as soon as it can.
            let this = self.retain();
            let done = RcBlock::new(move |_, _| this.end());
            unsafe {
                page.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(DELETE),
                    None,
                    None,
                    &WKContentWorld::defaultClientWorld(self.mtm()),
                    Some(&done),
                );
            }
        }
    }
);

impl Cleaner {
    /// Only the first time does something.
    fn end(&self) {
        if let Some(Work { page, done }) = self.ivars().take() {
            drop(page);
            done();
        }
    }
}

/// The extension is not loaded, or it would write again. Calls `done` when nothing is left, or when it takes too long.
pub fn delete(
    id: &Id,
    store: &WKWebsiteDataStore,
    mtm: MainThreadMarker,
    done: impl Fn() + 'static,
) {
    let url = format!("{EXTENSION_SCHEME}://{}/", id.as_str());
    let url = NSURL::URLWithString(&NSString::from_str(&url)).expect("letters make a valid host");
    let this = Cleaner::alloc(mtm).set_ivars(RefCell::new(None));
    // SAFETY: the signature of NSObject's initializer.
    let this: Retained<Cleaner> = unsafe { msg_send![super(this), init] };
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration.setWebsiteDataStore(store);
        configuration.setURLSchemeHandler_forURLScheme(
            Some(ProtocolObject::from_ref(&*this)),
            &NSString::from_str(EXTENSION_SCHEME),
        );
        let page = WKWebView::initWithFrame_configuration(
            WKWebView::alloc(mtm),
            NSRect::ZERO,
            &configuration,
        );
        page.setNavigationDelegate(Some(ProtocolObject::from_ref(&*this)));
        page.loadRequest(&NSURLRequest::requestWithURL(&url));
        this.ivars().replace(Some(Work {
            page,
            done: Box::new(done),
        }));
        // The page has this as its handler, so each keeps the other until the timer.
        let end = RcBlock::new(move |_| this.end());
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(PATIENCE, false, &end);
    }
}
