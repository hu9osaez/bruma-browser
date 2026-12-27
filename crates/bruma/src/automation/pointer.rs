//! A pointer over the page. WebKit only looks at what is under it in the window that has the keyboard, and the one of a hidden run never has it.

use std::cell::Cell;
use std::mem::transmute;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Bool, Imp, Sel};
use objc2::{ClassType, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::{Browser, IS_ASLEEP};

thread_local! {
    /// In the points of the window. `None` until the first time.
    static POINTER: Cell<Option<NSPoint>> = const { Cell::new(None) };
    static WINDOW: Cell<NSInteger> = const { Cell::new(0) };
}

/// Takes the pointer to `point` of the page in front, or out of it.
pub fn hover(browser: &Browser, point: Option<NSPoint>) -> Result<(), &'static str> {
    if let Some(veil) = browser.front_veil() {
        veil.point(point.is_some());
        return Ok(());
    }
    let page = browser.view_of(&browser.front_page().ok_or(IS_ASLEEP)?);
    if POINTER.get().is_none() {
        pretend_to_have_the_keyboard(browser);
    }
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
    Ok(())
}

/// The one that the app wants. The person sees the one of the app in front.
pub fn cursor() -> &'static str {
    let now = NSCursor::currentCursor();
    let names = [
        (NSCursor::arrowCursor(), "arrow"),
        (NSCursor::pointingHandCursor(), "hand"),
        (NSCursor::IBeamCursor(), "text"),
    ];
    let known = names.iter().find(|(cursor, _)| *cursor == now);
    known.map_or("other", |(_, name)| name)
}

type Getter<T> = extern "C-unwind" fn(&NSWindow, Sel) -> T;
type WindowAt = extern "C-unwind" fn(&AnyClass, Sel, NSPoint, NSInteger) -> NSInteger;

/// Only the window says so. The app stays behind, and the person keeps the keyboard and the pointer.
fn pretend_to_have_the_keyboard(browser: &Browser) {
    extern "C-unwind" fn is_key(window: &NSWindow, _: Sel) -> Bool {
        Bool::new(window.windowNumber() == WINDOW.get())
    }
    extern "C-unwind" fn pointer(_: &NSWindow, _: Sel) -> NSPoint {
        POINTER.get().unwrap_or(NSPoint::ZERO)
    }
    extern "C-unwind" fn window_at(_: &AnyClass, _: Sel, _: NSPoint, _: NSInteger) -> NSInteger {
        WINDOW.get()
    }
    let window = browser.window();
    WINDOW.set(window.windowNumber());
    let method = |name| {
        NSWindow::class()
            .instance_method(name)
            .expect("a method of every window")
    };
    let of_class = NSWindow::class()
        .class_method(sel!(windowNumberAtPoint:belowWindowWithWindowNumber:))
        .expect("a method of the class of windows");
    // SAFETY: all have the signature of the method that they take the place of.
    unsafe {
        method(sel!(isKeyWindow)).set_implementation(transmute::<Getter<Bool>, Imp>(is_key));
        method(sel!(mouseLocationOutsideOfEventStream))
            .set_implementation(transmute::<Getter<NSPoint>, Imp>(pointer));
        // A page only changes the cursor when the pointer is in its window.
        of_class.set_implementation(transmute::<WindowAt, Imp>(window_at));
        // WebKit asks the window again when it hears this.
        NSNotificationCenter::defaultCenter()
            .postNotificationName_object(NSWindowDidBecomeKeyNotification, Some(window));
    }
}
