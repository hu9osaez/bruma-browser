//! Drives the browser from standard input, one answer per line. Such a run leaves nothing behind, except in the folders that it gets.

pub mod bookmarks;
pub mod inner;
mod pointer;
pub mod strip;
pub mod texts;

use std::env;
use std::ffi::{CString, c_char};
use std::io::{self, Write};
use std::path::PathBuf;
use std::ptr::{self, NonNull};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAlert, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationDelegate, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType,
    NSModalResponseCancel, NSTextField, NSTextInputClient, NSWindowStyleMask,
};
use objc2_core_foundation::{
    CFRunLoop, CFRunLoopActivity, CFRunLoopObserver, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{CGEvent, CGEventField, CGWindowLevelForKey, CGWindowLevelKey};
use objc2_foundation::{
    NSArray, NSBundle, NSDate, NSDefaultRunLoopMode, NSDictionary, NSError, NSNotFound, NSNumber,
    NSPoint, NSProcessInfo, NSRange, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer,
    NSURL, NSUserDefaults, ns_string,
};
use objc2_web_kit::{WKContentWorld, WKWebViewConfiguration};
use serde_json::{Value, json};

use bruma_core::language::Language;
use bruma_extensions::store::Hash;

use crate::browser::command::{Act, Command, Key, Request, Side};
use crate::browser::{Browser, IS_ASLEEP};
use crate::downloads::row::describe;
use crate::downloads::{self, Download, Reason};
use crate::extensions;
use crate::extensions::store::Store;
use crate::page::sleep;
use crate::page::sound;
use crate::page::tab::Page;
use crate::page::veil::Veil;
use crate::sites::blocker::{Source, Status};
use crate::window::bar::BarButton;
use crate::window::suggestions::Suggested;

/// What `--automation` takes.
pub struct Config {
    /// Local port of an HTTP CONNECT proxy for everything that pages ask for.
    pub proxy: Option<u16>,
    pub blocking: Option<Source>,
    /// How long an unused tab stays awake, whatever the settings say.
    pub idle: Option<Duration>,
    /// How long a hidden page runs before WebKit suspends it. In whole seconds.
    pub suspends: Option<Duration>,
    /// How long the button of the downloads stays after the last one ends.
    pub stays: Option<Duration>,
    /// How long the list of the downloads shows itself when a file comes. Without it, it does not.
    pub shows: Option<Duration>,
    /// Folder of the installed extensions. Without one there are none.
    pub extensions: Option<PathBuf>,
    /// The store that extensions come from and who signs its packages, instead of the one of Chrome.
    pub store: Option<Store>,
    /// Folder for what the run keeps for the next one. Without one it keeps nothing.
    pub profile: Option<PathBuf>,
    /// Whether the pages keep their data in the home folder, where extensions have theirs, as in a person's run.
    pub keeps_data: bool,
    /// Whether it opens in front, as in a person's run. Without it nobody sees its windows and it never takes the
    /// keyboard, and its pages count as seen even so: a page that nobody sees gets no camera and no full screen.
    pub front: bool,
    /// Local port of the server that answers what Bruma asks on its own. Without one nobody does.
    pub answers: Option<u16>,
    /// Whether somebody new sees the welcome, as in a person's run.
    pub welcome: bool,
    /// Whether it copies to the clipboard of the Mac, as in a person's run. Without it the run has one of its own.
    pub clipboard: bool,
    /// Where this Mac says that it is: how far north and how far east. Without one it does not say.
    pub place: Option<(f64, f64)>,
    /// The language of the system. The tests look for Spanish names when they do not say it.
    pub language: Language,
}

impl Config {
    pub fn parse(json: &str) -> Option<Self> {
        let config: Value = serde_json::from_str(json).ok()?;
        let text = |value: &Value| value.as_str().map(String::from);
        let texts = |value: &Value| value.as_array()?.iter().map(text).collect::<Option<_>>();
        let source = |blocking: &Value| {
            Some(Source {
                folder: blocking["store"].as_str()?.into(),
                urls: texts(&blocking["lists"])?,
                scriptlets: texts(&blocking["scriptlets"]).unwrap_or_default(),
            })
        };
        // Nobody runs this on the real home folder.
        let has_own_home = env::var_os("CFFIXED_USER_HOME").is_some();
        Some(Self {
            proxy: match config.get("proxy") {
                Some(port) => Some(port.as_u64()?.try_into().ok()?),
                None => None,
            },
            blocking: match config.get("blocking") {
                Some(blocking) => Some(source(blocking)?),
                None => None,
            },
            idle: match config.get("memory") {
                Some(memory) => Some(Duration::from_millis(memory["idle_ms"].as_u64()?)),
                None => None,
            },
            suspends: match config.get("suspends_s") {
                Some(seconds) => Some(Duration::from_secs(seconds.as_u64()?)),
                None => None,
            },
            stays: match config["downloads"].get("stays_ms") {
                Some(time) => Some(Duration::from_millis(time.as_u64()?)),
                None => None,
            },
            shows: match config["downloads"].get("shows_ms") {
                Some(time) => Some(Duration::from_millis(time.as_u64()?)),
                None => None,
            },
            extensions: match config.get("extensions") {
                // WebKit keeps their data in the home folder.
                Some(folder) if has_own_home => Some(folder.as_str()?.into()),
                Some(_) => return None,
                None => None,
            },
            store: match config.get("store") {
                Some(store) => {
                    let publisher = read_hash(store["publisher"].as_str()?)?;
                    Some(Store::new(store["origin"].as_str()?, publisher)?)
                }
                None => None,
            },
            profile: match config.get("profile") {
                Some(folder) => Some(folder.as_str()?.into()),
                None => None,
            },
            keeps_data: has_own_home && config["keeps_data"] == true,
            front: config["front"] == true,
            welcome: config["welcome"] == true,
            clipboard: config["clipboard"] == true,
            place: match config.get("place") {
                Some(place) => Some((place[0].as_f64()?, place[1].as_f64()?)),
                None => None,
            },
            language: match config.get("language") {
                Some(language) => Language::named(language.as_str()?)?,
                None => Language::Spanish,
            },
            answers: match config.get("answers") {
                Some(port) => Some(port.as_u64()?.try_into().ok()?),
                None => None,
            },
        })
    }
}

fn read_hash(text: &str) -> Option<Hash> {
    let bytes = (0..text.len()).step_by(2);
    let bytes = bytes.map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok());
    bytes.collect::<Option<Vec<_>>>()?.try_into().ok()
}

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> *mut AnyObject;
    fn nw_proxy_config_create_http_connect(
        endpoint: *mut AnyObject,
        tls: *mut AnyObject,
    ) -> *mut AnyObject;
}

/// The pages of an automated run get a camera and a microphone of WebKit that do not exist, never the ones of the person.
pub fn mock_devices(configuration: &WKWebViewConfiguration) {
    let preferences = unsafe { configuration.preferences() };
    let (devices, prompt) = (
        sel!(_setMockCaptureDevicesEnabled:),
        sel!(_setMockCaptureDevicesPromptEnabled:),
    );
    if preferences.respondsToSelector(devices) && preferences.respondsToSelector(prompt) {
        // SAFETY: both take a boolean and return nothing.
        unsafe {
            let _: () = msg_send![&preferences, _setMockCaptureDevicesEnabled: true];
            let _: () = msg_send![&preferences, _setMockCaptureDevicesPromptEnabled: false];
        }
    }
}

fn is_private_and_empty(browser: &Browser) -> bool {
    browser.front_inner().is_some() && browser.front().is_private()
}

/// An element for `proxyConfigurations` of a data store.
pub fn proxy(port: u16) -> Retained<AnyObject> {
    let port = CString::new(port.to_string()).expect("digits have no null");
    // SAFETY: both functions return an object that the caller owns. A null TLS configuration means plain HTTP.
    unsafe {
        let endpoint = Retained::from_raw(nw_endpoint_create_host(
            c"127.0.0.1".as_ptr(),
            port.as_ptr(),
        ));
        let endpoint = endpoint.expect("an endpoint for a port");
        let proxy = nw_proxy_config_create_http_connect(
            Retained::as_ptr(&endpoint).cast_mut(),
            ptr::null_mut(),
        );
        Retained::from_raw(proxy).expect("a proxy for an endpoint")
    }
}

/// Before the app exists: macOS decides then whether it comes to the front, by what the bundle says, and
/// `setActivationPolicy` is too late.
pub fn leave_the_keyboard() {
    let info = NSBundle::mainBundle().infoDictionary();
    let (yes, name) = (ns_string!("1"), ns_string!("LSUIElement"));
    // SAFETY: the dictionary of the main bundle is a mutable one, and nobody else reads it yet.
    let _: () = unsafe { msg_send![&info.expect("a bundle"), setObject: yes, forKey: name] };
}

/// Every window under the picture of the desktop. Some open on their own, so it looks at them on each turn of the run loop.
pub fn hide_windows(app: &Retained<NSApplication>) {
    // While a window grows as it opens, a click lands beside its place.
    let still = NSDictionary::from_slices(
        &[ns_string!("NSAutomaticWindowAnimationsEnabled")],
        &[&*NSNumber::new_bool(false) as &AnyObject],
    );
    // SAFETY: the value is of the type that AppKit reads.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&still) };
    let level = CGWindowLevelForKey(CGWindowLevelKey::DesktopWindowLevelKey) as isize - 1;
    let app = app.clone();
    let lower = RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| {
        for window in app.windows() {
            if window.level() != level {
                window.setLevel(level);
            }
        }
    });
    // A busy run loop does not wait.
    let each_turn = CFRunLoopActivity::BeforeSources | CFRunLoopActivity::BeforeWaiting;
    // SAFETY: the block matches the signature, and it runs on the main run loop, where the windows live.
    let observer =
        unsafe { CFRunLoopObserver::with_handler(None, each_turn.0, true, 0, Some(&lower)) };
    let main = CFRunLoop::main().expect("a main run loop");
    // SAFETY: a constant of the system.
    main.add_observer(observer.as_deref(), unsafe { kCFRunLoopCommonModes });
}

pub fn start(browser: Retained<Browser>) {
    let mtm = browser.mtm();
    let browser = Arc::new(MainThreadBound::new(browser, mtm));
    thread::spawn(move || {
        // An error means that nobody reads the answers any more.
        let _ = serve(&browser);
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue");
            browser.get(mtm).leave_without_asking();
        });
    });
}

fn serve(browser: &Arc<MainThreadBound<Retained<Browser>>>) -> io::Result<()> {
    let mut out = io::stdout();
    writeln!(
        out,
        "{}",
        json!({ "ready": true, "pid": std::process::id() })
    )?;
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
        Ok(Request::Usage) => usage(browser),
        Ok(Request::CloseUsage) => {
            let window = browser.usage_window().borrow().clone();
            if let Some(window) = window {
                window.window().performClose(None);
            }
            json!({ "ok": true })
        }
        Ok(Request::History(text)) => history(browser, &text),
        Ok(Request::Inner(act)) => {
            let done = match act {
                Act::Look => Ok(()),
                Act::Press(name) => inner::press(browser, &name),
                Act::Write(text) => inner::write(browser, &text),
                Act::Accept => inner::accept(browser),
                Act::Choose(name, item) => inner::choose(browser, &name, &item),
            };
            match done {
                Ok(()) => inner::shown(browser),
                Err(error) => json!({ "error": error }),
            }
        }
        Ok(Request::Texts(name)) => match name.map(|name| texts::press(browser, &name)) {
            Some(Err(error)) => json!({ "error": error }),
            _ => texts::shown(browser),
        },
        Ok(Request::PageMenu(point)) => {
            if let Some((x, y)) = point {
                browser.last_page_menu().take();
                click_right(browser, NSPoint::new(x, y));
            }
            json!({ "menu": *browser.last_page_menu().borrow() })
        }
        Ok(Request::ExtensionsMenu(name)) => extensions_menu(browser, name.as_deref()),
        Ok(Request::Bookmarks(text)) => bookmarks::answer(browser, &text),
        Ok(Request::SiteData) => {
            return browser.find_data_sites(move |sites| {
                let _ = reply.send(json!({ "sites": sites }));
            });
        }
        Ok(Request::Clipboard(text)) => {
            if !text.is_empty() {
                browser.copy(&NSString::from_str(&text));
            }
            let text = |copied: Option<Retained<NSString>>| copied.map(|text| text.to_string());
            json!({ "text": text(browser.copied_text()), "html": text(browser.copied_html()) })
        }
        Ok(Request::AddressMenu(title)) => address_menu(browser, title.as_deref()),
        Ok(Request::HideApp) => {
            NSApplication::sharedApplication(browser.mtm()).hide(None);
            json!({ "ok": true })
        }
        Ok(Request::Pressure(shortage)) => {
            browser.pretend_memory(shortage);
            json!({ "ok": true })
        }
        Ok(Request::Js(code)) => match browser.front_page() {
            Some(page) => {
                let done = answer_with_result(reply);
                let code = NSString::from_str(&code);
                unsafe { page.evaluateJavaScript_completionHandler(&code, Some(&done)) };
                return;
            }
            None => json!({ "error": IS_ASLEEP }),
        },
        Ok(Request::Reader(code)) => match browser.front_page().filter(|_| browser.is_reading()) {
            Some(page) => {
                let done = answer_with_result(reply);
                let (view, code) = (browser.view_of(&page), NSString::from_str(&code));
                unsafe { view.evaluateJavaScript_completionHandler(&code, Some(&done)) };
                return;
            }
            None => json!({ "error": "nobody is reading" }),
        },
        Ok(Request::Popup(code)) => match browser.open_popup() {
            Some(page) => {
                let world = unsafe { WKContentWorld::pageWorld(page.mtm()) };
                return call(&page, &world, &code, reply);
            }
            None => json!({ "error": "no pop-up is open" }),
        },
        Ok(Request::OwnWorld(code)) => match browser.front_page() {
            Some(page) => return call(&page, &sleep::world(browser.mtm()), &code, reply),
            None => json!({ "error": IS_ASLEEP }),
        },
        Ok(Request::Find(text)) => {
            browser.finder().write(&text);
            json!({ "ok": true })
        }
        Ok(Request::Open(url)) => {
            let app = NSApplication::sharedApplication(browser.mtm());
            let url = NSURL::URLWithString(&NSString::from_str(&url));
            app.delegate().zip(url).map_or_else(
                || json!({ "error": "open <url>" }),
                |(delegate, url)| {
                    delegate.application_openURLs(&app, &NSArray::from_retained_slice(&[url]));
                    json!({ "ok": true })
                },
            )
        }
        Ok(Request::Size(width, height)) => {
            let window = browser.window();
            let least = window.contentMinSize();
            let size = NSSize::new(width.max(least.width), height.max(least.height));
            window.setContentSize(size);
            window.layoutIfNeeded();
            let size = window.contentLayoutRect().size;
            json!({ "width": size.width })
        }
        Ok(Request::ClosePopup) => {
            browser.close_popup();
            json!({ "ok": true })
        }
        Ok(Request::Notice { press, key }) => {
            browser.press_notice(&key, press);
            json!({ "ok": true })
        }
        Ok(Request::Answer(title)) => {
            let buttons = browser.open_alert().map(|alert| alert.buttons().to_vec());
            let mut buttons = buttons.unwrap_or_default().into_iter();
            match buttons.find(|button| button.title().to_string() == title) {
                Some(button) if button.isEnabled() => {
                    // SAFETY: the button takes any sender.
                    unsafe { button.performClick(None) };
                    json!({ "ok": true })
                }
                _ => json!({ "error": "no such button" }),
            }
        }
        Ok(Request::Fill(words)) => {
            let view = browser.open_alert().and_then(|alert| alert.accessoryView());
            let fields = view
                .map(|view| view.subviews().to_vec())
                .unwrap_or_default();
            let fields = fields
                .iter()
                .filter_map(|view| view.downcast_ref::<NSTextField>());
            for (field, word) in fields.zip(words) {
                field.setStringValue(&NSString::from_str(&word));
            }
            json!({ "ok": true })
        }
        Ok(Request::CloseSheet) => {
            if let Some(sheet) = browser.window().attachedSheet() {
                browser
                    .window()
                    .endSheet_returnCode(&sheet, NSModalResponseCancel);
            }
            json!({ "ok": true })
        }
        Ok(Request::Click { x, y, command }) => {
            browser.person_pressed();
            click(browser, NSPoint::new(x, y), command);
            json!({ "ok": true })
        }
        Ok(Request::Hover(point)) => {
            match pointer::hover(browser, point.map(|(x, y)| NSPoint::new(x, y))) {
                Ok(()) => json!({ "ok": true }),
                Err(error) => json!({ "error": error }),
            }
        }
        Ok(Request::PressAddress { x, y, to }) => {
            press_address(browser, NSPoint::new(x, y), to);
            typing(browser)
        }
        Ok(Request::Typing) => typing(browser),
        Ok(Request::Mouse { mouse, x, y }) => {
            browser.person_acted();
            strip::act(browser.strip(), mouse, NSPoint::new(x, y));
            json!({ "ok": true })
        }
        Ok(Request::Side { button, x, y }) => {
            press_side(browser, button, NSPoint::new(x, y));
            json!({ "ok": true })
        }
        Ok(Request::Menu { x, y, title }) => {
            strip::menu(browser.strip(), NSPoint::new(x, y), title.as_deref())
        }
        Ok(Request::Paint { x, y }) => {
            json!({ "paint": browser.strip().color_at(NSPoint::new(x, y)) })
        }
        Ok(Request::Look { dark }) => {
            // SAFETY: the names are the ones of AppKit.
            let name = unsafe {
                if dark {
                    NSAppearanceNameDarkAqua
                } else {
                    NSAppearanceNameAqua
                }
            };
            let app = NSApplication::sharedApplication(browser.mtm());
            app.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
            browser.window().orderFrontRegardless();
            json!({ "ok": true })
        }
        Ok(Request::FullScreen) => {
            browser.window().toggleFullScreen(None);
            json!({ "ok": true })
        }
        Ok(Request::Key { key, command }) => {
            press(browser, key, command);
            typing(browser)
        }
        Ok(Request::Type(text)) => {
            type_text(browser, &text);
            typing(browser)
        }
        Err(error) => json!({ "error": error }),
    };
    let _ = reply.send(answer);
}

/// WebKit makes the menu later. Such a run keeps its texts and does not open it, because it would wait for a person.
fn click_right(browser: &Browser, point: NSPoint) {
    let Some(page) = browser.front_page().map(|page| browser.view_of(&page)) else {
        return;
    };
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::RightMouseDown,
        page.convertPoint_toView(point, None),
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        browser.window().windowNumber(),
        None,
        0,
        1,
        1.0,
    );
    page.rightMouseDown(&event.expect("a mouse event"));
}

/// Goes straight to the page, because a window that is not active would swallow its first click.
fn click(browser: &Browser, point: NSPoint, command: bool) {
    if let Some(inner) = browser.front_inner() {
        return inner::click(browser, inner.view(), point, flags(command));
    }
    if let Some(veil) = browser.front_veil() {
        return inner::click(browser, &veil, point, flags(command));
    }
    let Some(page) = browser.front_page().map(|page| browser.view_of(&page)) else {
        return;
    };
    let event = |kind| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            page.convertPoint_toView(point, None),
            flags(command),
            NSProcessInfo::processInfo().systemUptime(),
            browser.window().windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .expect("a mouse event")
    };
    // The buttons over a PDF are a view of their own, and only take a click after the pointer moved.
    for view in page.subviews() {
        view.mouseMoved(&event(NSEventType::MouseMoved));
    }
    page.mouseDown(&event(NSEventType::LeftMouseDown));
    page.mouseUp(&event(NSEventType::LeftMouseUp));
}

/// Goes through the app like the events of a real mouse, because Bruma listens there and not in a view.
fn press_side(browser: &Browser, button: Side, point: NSPoint) {
    let content = browser.content();
    let point = NSPoint::new(point.x, content.bounds().size.height - point.y);
    let place = content.convertPoint_toView(point, None);
    let number = match button {
        Side::Back => 3,
        Side::Forward => 4,
    };
    for kind in [NSEventType::OtherMouseDown, NSEventType::OtherMouseUp] {
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            place,
            flags(false),
            NSProcessInfo::processInfo().systemUptime(),
            browser.window().windowNumber(),
            None,
            0,
            1,
            1.0,
        );
        // AppKit makes no event with the number of a button.
        let event = event
            .and_then(|event| event.CGEvent())
            .expect("a mouse event");
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::MouseEventButtonNumber,
            number,
        );
        let event = NSEvent::eventWithCGEvent(&event).expect("a mouse event");
        NSApplication::sharedApplication(browser.mtm()).sendEvent(&event);
    }
}

/// Does what the window does with a click, because one that is not active would swallow it.
fn press_address(browser: &Browser, from: NSPoint, to: f64) {
    let window = browser.window();
    let capsule = browser.address_field().capsule_on_screen().origin;
    let event = |kind, x| {
        let place = NSPoint::new(capsule.x + x, capsule.y + from.y);
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            window.convertPointFromScreen(place),
            flags(false),
            NSProcessInfo::processInfo().systemUptime(),
            window.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .expect("a mouse event")
    };
    let down = event(NSEventType::LeftMouseDown, from.x);
    let (drag, up) = (NSEventType::LeftMouseDragged, NSEventType::LeftMouseUp);
    let moves = (to != from.x).then(|| (0.05, event(drag, to)));
    // A finger takes a while, and whoever takes the click follows the mouse until it goes up.
    for (wait, event) in moves.into_iter().chain([(0.1, event(up, to))]) {
        let app = NSApplication::sharedApplication(browser.mtm());
        let post = RcBlock::new(move |_: NonNull<NSTimer>| app.postEvent_atStart(&event, false));
        // SAFETY: the block runs here, in the main thread.
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(wait, false, &post);
            NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        }
    }
    let content = window.contentView().expect("the window has a view");
    // SAFETY: the view of the window holds the one with the content.
    let frame = unsafe { content.superview() }.unwrap_or(content);
    if let Some(view) = frame.hitTest(down.locationInWindow()) {
        // The focus comes first, so whoever takes the click already has it.
        if view.acceptsFirstResponder() {
            window.makeFirstResponder(Some(&view));
        }
        view.mouseDown(&down);
        // Nobody followed the mouse if it is still on its way.
        let app = NSApplication::sharedApplication(browser.mtm());
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.15);
        // SAFETY: the name is the one of Foundation.
        let mode = unsafe { NSDefaultRunLoopMode };
        let up = NSEventMask::LeftMouseUp;
        if let Some(up) =
            app.nextEventMatchingMask_untilDate_inMode_dequeue(up, Some(&soon), mode, true)
        {
            view.mouseUp(&up);
        }
    }
}

/// Goes straight to what has the focus, because no window of an app in the background gets the keyboard.
fn press(browser: &Browser, key: Key, command: bool) {
    let (code, text) = match key {
        Key::Down => (125, ns_string!("\u{f701}")),
        Key::Up => (126, ns_string!("\u{f700}")),
        Key::Return => (36, ns_string!("\r")),
        Key::Escape => (53, ns_string!("\u{1b}")),
        Key::Delete => (51, ns_string!("\u{7f}")),
        Key::Space => (49, ns_string!(" ")),
        Key::Plus => (24, ns_string!("+")),
        Key::Minus => (27, ns_string!("-")),
        Key::Zero => (29, ns_string!("0")),
    };
    let usage = browser.usage_window().borrow().clone();
    let usage = usage.map(|usage| usage.window().retain());
    let usage = usage.filter(|window| window.isVisible());
    let marks = browser.bookmarks().window.borrow().clone();
    let marks = marks.map(|marks| marks.window().retain());
    let window = browser.switcher_window().or(usage).or(marks);
    let window = window.unwrap_or_else(|| browser.window().retain());
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::ZERO,
        flags(command),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        text,
        text,
        false,
        code,
    )
    .expect("a key event");
    if browser.strip().lifted().is_some() {
        // The strip listens to the app, because the page has the focus.
        return NSApplication::sharedApplication(browser.mtm()).sendEvent(&event);
    }
    if command
        && matches!(key, Key::Plus | Key::Minus | Key::Zero)
        && NSApplication::sharedApplication(browser.mtm())
            .mainMenu()
            .is_some_and(|menu| menu.performKeyEquivalent(&event))
    {
        return;
    }
    if command && window.performKeyEquivalent(&event) {
        return;
    }
    if let Some(focus) = window.firstResponder() {
        focus.keyDown(&event);
    }
}

fn type_text(browser: &Browser, text: &str) {
    let switcher = browser.switcher_window();
    let editor = switcher.and_then(|window| window.firstResponder()?.downcast().ok());
    if editor.is_none() && browser.address_editor().is_none() {
        browser.address_field().edit();
    }
    let editor = editor.or_else(|| browser.address_editor());
    let editor = editor.expect("the panel or the address has the focus");
    let here = NSRange::new(NSNotFound as usize, 0);
    for letter in text.chars() {
        // SAFETY: the method takes a string.
        unsafe {
            editor.insertText_replacementRange(&NSString::from_str(&letter.to_string()), here)
        };
    }
}

fn address_menu(browser: &Browser, title: Option<&str>) -> Value {
    browser.address_field().edit();
    let editor = browser.address_editor().expect("the address has the focus");
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::RightMouseDown,
        editor.convertPoint_toView(NSPoint::new(4.0, 4.0), None),
        flags(false),
        NSProcessInfo::processInfo().systemUptime(),
        browser.window().windowNumber(),
        None,
        0,
        1,
        1.0,
    )
    .expect("a mouse event");
    match editor.menuForEvent(&event) {
        Some(menu) => strip::use_menu(&menu, title),
        None => json!({ "error": "no menu there" }),
    }
}

/// What a person sees in the address bar, and in the panel below it.
fn typing(browser: &Browser) -> Value {
    let editor = browser.address_editor();
    let selected = editor.map_or_else(NSString::new, |editor| {
        editor.string().substringWithRange(editor.selectedRange())
    });
    let (rows, row) = browser.suggested();
    let rows = rows.into_iter().map(|row| match row {
        Suggested::Page(page) => {
            json!({ "url": page.address, "title": page.title, "kept": page.is_kept })
        }
        Suggested::Search(text) => json!({ "search": text }),
    });
    json!({
        "address": browser.address_text(),
        "selected": selected.to_string(),
        "suggestions": rows.collect::<Value>(),
        "row": row,
    })
}

/// The panel that looks for a tab. Null while it is closed.
fn switcher(browser: &Browser) -> Value {
    let shown = browser.switcher().borrow().as_ref().map(|it| it.shown());
    shown.map_or(Value::Null, |(rows, row)| {
        let rows = rows.into_iter();
        let rows = rows.map(|row| json!({ "title": row.title, "url": row.address }));
        json!({ "tabs": rows.collect::<Value>(), "row": row })
    })
}

fn flags(command: bool) -> NSEventModifierFlags {
    if command {
        NSEventModifierFlags::Command
    } else {
        NSEventModifierFlags::empty()
    }
}

fn state(browser: &Browser) -> Value {
    let front = browser.front();
    let address = front.address();
    let (tabs, active) = browser.tabs();
    let (groups, own) = browser.groups();
    let tabs: Vec<Value> = tabs
        .iter()
        .zip(own)
        .map(|(tab, group)| {
            json!({
                "group": group.map(|id| id.to_string()),
                "url": tab.url().to_string(),
                "title": tab.title().to_string(),
                "loading": tab.is_loading(),
                "asleep": tab.page().is_none(),
                "asks": tab.page().is_some_and(|page| browser.is_asking(page)),
                "private": tab.is_private(),
                "muted": tab.page().and_then(|page| sound::is_muted(page)),
            })
        })
        .collect();
    let groups: Vec<Value> = groups
        .iter()
        .map(|group| {
            json!({
                "id": group.id.to_string(),
                "name": group.look.name,
                "color": group.look.color.name(),
                "collapsed": group.look.collapsed,
            })
        })
        .collect();
    let extensions: Vec<Value> = browser
        .extension_summaries()
        .into_iter()
        .map(|one| {
            json!({
                "id": one.id.as_str(),
                "name": one.name,
                "version": one.version,
                "on": one.status == extensions::Status::On,
                "badge": one.badge,
                "memory_mb": one.memory_mb,
            })
        })
        .collect();
    let downloads: Vec<Value> = browser
        .downloads()
        .of_this_run()
        .iter()
        .map(download)
        .collect();
    // The one that a person can answer.
    let is_ready = |alert: &Retained<NSAlert>| alert.buttons().iter().all(|b| b.isEnabled());
    let dialog = browser.open_alert().filter(is_ready);
    let dialog = dialog.map(|alert| {
        let buttons = alert.buttons();
        json!({
            "title": alert.messageText().to_string(),
            "detail": alert.informativeText().to_string(),
            "buttons": buttons.iter().map(|b| b.title().to_string()).collect::<Vec<_>>(),
        })
    });
    json!({
        "tabs": tabs,
        "groups": groups,
        "active": active,
        "side": if browser.strip().is_column() { "left" } else { "top" },
        "strip": strip::state(browser.strip()),
        "article": browser.has_article(),
        "reading": browser.is_reading(),
        "bar": browser.bar_labels(),
        "canGoBack": browser.can_run(&Command::Back),
        "canGoForward": browser.can_run(&Command::Forward),
        "can": {
            "find": browser.can_run(&Command::Find),
            "print": browser.can_run(&Command::Print),
            "zoom": browser.can_run(&Command::ZoomIn),
            "stopSound": browser.can_run(&Command::StopSound(None)),
            "reload": browser.can_run(&Command::Reload),
            "copyAddress": browser.can_run(&Command::CopyAddress),
        },
        "address": browser.address_text(),
        "addressLabel": browser.address_field().accessibilityLabel().map(|label| label.to_string()),
        "privateNotice": is_private_and_empty(browser),
        "blocking": match browser.blocking_at(address.as_deref(), front.privacy) {
            Status::Preparing => "preparing",
            Status::On => "on",
            Status::Off => "off",
        },
        "notice": browser.notice_texts().map(|(title, offers)| json!({ "title": title, "offers": offers })),
        "unsafe": browser.is_unsafe(address.as_deref(), front.privacy),
        "extensions": extensions,
        "notices": browser.shown_notices(),
        "downloads": downloads,
        "downloadButton": browser.download_list().shown(),
        "dialog": dialog,
        "fullScreen": browser.window().styleMask().contains(NSWindowStyleMask::FullScreen),
        "switcher": switcher(browser),
        "zoom": front.page().map(|page| unsafe { page.pageZoom() }),
        "asleepView": browser.front_veil().map(|veil| asleep_view(&veil)),
        "settings": browser.settings_window().filter(|window| window.window().isVisible()).map(|window| json!({ "dataSites": window.data_sites() })),
        "floating": browser.floating_tab().map(|(index, _)| index),
        "dock": browser.dock().shown().map(|dock| json!({ "running": dock.running, "percent": dock.percent })),
        "covered": browser.window().attachedSheet().is_some(),
        "cursor": pointer::cursor(),
        "link": browser.link_preview().get().and_then(|it| it.shown()).map(|(text, is_right)| json!({ "text": text, "right": is_right })),
        "finding": browser.used_finder().is_some_and(|finder| finder.is_open()),
        "canStep": browser.used_finder().is_some_and(|finder| finder.can_step()),
        "addressRing": browser.address_field().has_ring(),
        "foundNothing": browser.used_finder().is_some_and(|finder| finder.found_nothing()),
    })
}

fn asleep_view(veil: &Veil) -> Value {
    let name = veil.accessibilityLabel().map(|name| name.to_string());
    let (texts, controls) = inner::look(veil);
    json!({ "texts": texts, "controls": controls, "name": name, "look": veil.has_look(), "fog": veil.fog(), "waking": veil.is_waking() })
}

/// `panel` is null while it is closed, and `popup` says at which button the pop-up of an extension points.
fn extensions_menu(browser: &Browser, press: Option<&str>) -> Value {
    if let Some(name) = press {
        let panel = browser.open_in_bar().0;
        let done = panel
            .ok_or("the panel is closed")
            .and_then(|panel| inner::press_in(&panel, name));
        if let Err(error) = done {
            return json!({ "error": error });
        }
    }
    let label = |button: &BarButton| button.accessibilityLabel().map(|it| it.to_string());
    let (panel, popup) = browser.open_in_bar();
    let buttons = browser.extension_buttons();
    let buttons = buttons.iter().filter(|button| button.window().is_some());
    json!({
        "bar": buttons.map(|button| label(button)).collect::<Value>(),
        "popup": popup.and_then(|button| label(&button)),
        "panel": panel.map(|panel| {
            let (texts, controls) = inner::look(&panel);
            json!({ "texts": texts, "controls": controls })
        }),
    })
}

fn usage(browser: &Browser) -> Value {
    let window = browser.usage_window().borrow().clone();
    let Some(window) = window.filter(|window| window.window().isVisible()) else {
        return json!({ "open": false });
    };
    let shown = window.shown();
    let rows = shown.rows.into_iter().map(|row| {
        let [name, detail, memory, cpu] = row.texts;
        json!({
            "name": name,
            "detail": detail,
            "memory": memory,
            "cpu": cpu,
            "chosen": row.is_chosen,
        })
    });
    json!({
        "open": true,
        "reading": shown.is_reading,
        "total": shown.total,
        "summary": shown.summary,
        "missing": shown.missing,
        "message": shown.message,
        "canSleep": shown.can_sleep,
        "rows": rows.collect::<Value>(),
    })
}

fn history(browser: &Browser, text: &str) -> Value {
    let pages = browser.visits().history.find(text, None, 200).into_iter();
    pages
        .map(|page| json!({ "url": page.address, "title": page.title, "visits": page.visits }))
        .collect()
}

fn download(one: &Download) -> Value {
    json!({
        "id": one.id,
        "name": one.name,
        "state": match one.state {
            downloads::State::Asking(..) | downloads::State::Running(..) => "running",
            downloads::State::Changing => "changing",
            downloads::State::Done => "done",
            downloads::State::Stopped(Reason::Cancelled, _) => "cancelled",
            downloads::State::Stopped(Reason::Failed(_), _) => "failed",
        },
        "line": describe(one),
        "received": one.received(),
        "total": one.total(),
        "path": one.path,
    })
}

fn call(page: &Page, world: &WKContentWorld, body: &str, reply: mpsc::Sender<Value>) {
    let done = answer_with_result(reply);
    unsafe {
        page.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &NSString::from_str(body),
            None,
            None,
            world,
            Some(&done),
        );
    }
}

fn answer_with_result(reply: mpsc::Sender<Value>) -> RcBlock<dyn Fn(*mut AnyObject, *mut NSError)> {
    RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        // SAFETY: WebKit passes valid objects or null.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        let _ = reply.send(match error {
            Some(error) => json!({ "error": exception(error) }),
            None => json!({ "js": value.map_or_else(|| "undefined".into(), text) }),
        });
    })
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
