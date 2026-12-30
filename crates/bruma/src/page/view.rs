use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSEvent};
use objc2_foundation::NSRect;
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

use super::tab::Page;

define_class!(
    // SAFETY: WKWebView has no subclassing requirements, and `PageView` does not implement `Drop`.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    struct PageView;

    impl PageView {
        /// WebKit sets the cursor each time the pointer moves. AppKit asks for one whenever something in the window
        /// changes its size, and with no answer it would put the arrow over a link.
        #[unsafe(method(cursorUpdate:))]
        fn keep_cursor(&self, _event: &NSEvent) {}
    }
);

pub fn new(frame: NSRect, configuration: &WKWebViewConfiguration, mtm: MainThreadMarker) -> Page {
    // SAFETY: the signature of WKWebView's designated initializer.
    let view: Retained<PageView> = unsafe {
        msg_send![PageView::alloc(mtm), initWithFrame: frame, configuration: configuration]
    };
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    // SAFETY: a plain setter.
    unsafe { view.setAllowsMagnification(true) };
    view.into_super()
}
