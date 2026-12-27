//! Makes the windows of Bruma.

use crate::ui::theme;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;

pub fn resizable(size: NSSize, mtm: MainThreadMarker) -> Retained<NSWindow> {
    let more = NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
    let window = new(size, more, mtm);
    window.center();
    window
}

pub fn fixed(size: NSSize, mtm: MainThreadMarker) -> Retained<NSWindow> {
    new(size, NSWindowStyleMask::empty(), mtm)
}

fn new(size: NSSize, more: NSWindowStyleMask, mtm: MainThreadMarker) -> Retained<NSWindow> {
    // SAFETY: `Retained` owns the window, so closing it must not release it.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, size),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | more,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setRestorable(false);
    // The bar of the title. What is in the window covers the rest.
    window.setBackgroundColor(Some(&theme::color(theme::FRAME)));
    window.setTitlebarAppearsTransparent(true);
    window
}
