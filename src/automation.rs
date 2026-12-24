//! Drives the browser from standard input, one answer per line.

use std::io::{self, Write};
use std::sync::{Arc, mpsc};
use std::thread;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSError, NSPoint, NSProcessInfo, NSString, ns_string};
use serde_json::{Value, json};

use crate::browser::{self, Browser};
use crate::command::Request;

pub fn start(browser: Retained<Browser>) {
    let mtm = browser.mtm();
    let browser = Arc::new(MainThreadBound::new(browser, mtm));
    thread::spawn(move || {
        // An error means that nobody reads the answers any more.
        let _ = serve(&browser);
        DispatchQueue::main().exec_async(|| {
            let mtm = MainThreadMarker::new().expect("the main queue");
            NSApplication::sharedApplication(mtm).terminate(None);
        });
    });
}

fn serve(browser: &Arc<MainThreadBound<Retained<Browser>>>) -> io::Result<()> {
    let mut out = io::stdout();
    writeln!(out, "{}", json!({ "ready": true }))?;
    for line in io::stdin().lines() {
        let line = line?;
        let (reply, answer) = mpsc::channel();
        let browser = Arc::clone(browser);
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue");
            answer_line(browser.get(mtm), &line, reply);
        });
        let answer = answer
            .recv()
            .unwrap_or_else(|_| json!({ "error": "no answer" }));
        writeln!(out, "{answer}")?;
    }
    Ok(())
}

fn answer_line(browser: &Browser, line: &str, reply: mpsc::Sender<Value>) {
    let answer = match Request::parse(line) {
        Ok(Request::Do(command)) => match browser.run(command) {
            Ok(()) => json!({ "ok": true }),
            Err(error) => json!({ "error": error }),
        },
        Ok(Request::State) => state(browser),
        Ok(Request::Js(code)) => return evaluate(browser, &code, reply),
        Ok(Request::Click { x, y, command }) => {
            click(browser, NSPoint::new(x, y), command);
            json!({ "ok": true })
        }
        Err(error) => json!({ "error": error }),
    };
    let _ = reply.send(answer);
}

/// Goes straight to the page, because a window that is not active would swallow its first click.
fn click(browser: &Browser, point: NSPoint, command: bool) {
    let (pages, active) = browser.pages();
    let page = &pages[active];
    let keys = if command {
        NSEventModifierFlags::Command
    } else {
        NSEventModifierFlags::empty()
    };
    let event = |kind| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            page.convertPoint_toView(point, None),
            keys,
            NSProcessInfo::processInfo().systemUptime(),
            browser.window().windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .expect("a mouse event")
    };
    page.mouseDown(&event(NSEventType::LeftMouseDown));
    page.mouseUp(&event(NSEventType::LeftMouseUp));
}

fn state(browser: &Browser) -> Value {
    let (pages, active) = browser.pages();
    let tabs: Vec<Value> = pages
        .iter()
        .map(|page| {
            json!({
                "url": browser::url(page).to_string(),
                "title": unsafe { page.title() }.map_or_else(String::new, |title| title.to_string()),
                "loading": unsafe { page.isLoading() },
            })
        })
        .collect();
    json!({
        "tabs": tabs,
        "active": active,
        "canGoBack": unsafe { pages[active].canGoBack() },
        "canGoForward": unsafe { pages[active].canGoForward() },
        "address": browser.address_text(),
    })
}

fn evaluate(browser: &Browser, code: &str, reply: mpsc::Sender<Value>) {
    let done = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        // SAFETY: WebKit passes valid objects or null.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        let _ = reply.send(match error {
            Some(error) => json!({ "error": exception(error) }),
            None => json!({ "js": value.map_or_else(|| "undefined".into(), text) }),
        });
    });
    let (pages, active) = browser.pages();
    unsafe {
        pages[active].evaluateJavaScript_completionHandler(&NSString::from_str(code), Some(&done));
    }
}

fn exception(error: &NSError) -> String {
    error
        .userInfo()
        .objectForKey(ns_string!("WKJavaScriptExceptionMessage"))
        .map_or_else(
            || error.localizedDescription().to_string(),
            |message| text(&message),
        )
}

fn text(value: &AnyObject) -> String {
    match value.downcast_ref::<NSString>() {
        Some(string) => string.to_string(),
        None => {
            // SAFETY: every object WebKit passes is an NSObject.
            let description: Retained<NSString> = unsafe { msg_send![value, description] };
            description.to_string()
        }
    }
}
