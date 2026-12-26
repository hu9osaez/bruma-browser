//! A pointer over the page. WebKit only looks at what is under it in the window that has the keyboard, and the one of a hidden run never has it.

use std::cell::Cell;
use std::mem::transmute;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{Bool, Imp, Sel};
use objc2::{ClassType, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::Browser;

thread_local! {
    /// In the points of the window. `None` until the first time.
    static POINTER: Cell<Option<NSPoint>> = const { Cell::new(None) };
    static WINDOW: Cell<NSInteger> = const { Cell::new(0) };
}

/// Takes the pointer to `point` of the page in front, or out of it.
pub fn hover(browser: &Browser, point: Option<NSPoint>) {
    if POINTER.get().is_none() {
        pretend_to_have_the_keyboard(browser);
    }
    let page = browser.view_of(&browser.page());
    let place = page.convertPoint_toView(point.unwrap_or(NSPoint::new(-20.0, -20.0)), None);
    POINTER.set(Some(place));
    let area = page
        .trackingAreas()
        .into_iter()
        .find(|area| area.options().contains(NSTrackingAreaOptions::MouseMoved))
        .expect("a page that follows the pointer");
    let owner = area.owner().expect("an area with an owner");
    let keys = NSEventModifierFlags::empty();
    let now = NSProcessInfo::processInfo().systemUptime();
    let window = browser.window().windowNumber();
    // SAFETY: AppKit sends the same to the owner of the area. It numbers an area by its address.
    unsafe {
        if point.is_some() {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::MouseMoved, place, keys, now, window, None, 0, 0, 0.0,
            );
            let _: () = msg_send![&*owner, mouseMoved: &*event.expect("a mouse event")];
        } else {
            let event = NSEvent::enterExitEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_trackingNumber_userData(
                NSEventType::MouseExited, place, keys, now, window, None, 0, Retained::as_ptr(&area) as NSInteger, ptr::null_mut(),
            );
            let _: () = msg_send![&*owner, mouseExited: &*event.expect("a mouse event")];
        }
    }
}

type Getter<T> = extern "C-unwind" fn(&NSWindow, Sel) -> T;

/// Only the window says so. The app stays behind, and the person keeps the keyboard and the pointer.
fn pretend_to_have_the_keyboard(browser: &Browser) {
    extern "C-unwind" fn is_key(window: &NSWindow, _: Sel) -> Bool {
        Bool::new(window.windowNumber() == WINDOW.get())
    }
    extern "C-unwind" fn pointer(_: &NSWindow, _: Sel) -> NSPoint {
        POINTER.get().unwrap_or(NSPoint::ZERO)
    }
    let window = browser.window();
    WINDOW.set(window.windowNumber());
    let method = |name| {
        NSWindow::class()
            .instance_method(name)
            .expect("a method of every window")
    };
    // SAFETY: both have the signature of the method that they take the place of.
    unsafe {
        method(sel!(isKeyWindow)).set_implementation(transmute::<Getter<Bool>, Imp>(is_key));
        method(sel!(mouseLocationOutsideOfEventStream))
            .set_implementation(transmute::<Getter<NSPoint>, Imp>(pointer));
        // WebKit asks the window again when it hears this.
        NSNotificationCenter::defaultCenter()
            .postNotificationName_object(NSWindowDidBecomeKeyNotification, Some(window));
    }
}
