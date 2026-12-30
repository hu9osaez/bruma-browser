//! What an automated run sees of the list of sites in the settings, and how the keyboard goes through it.

use objc2_app_kit::{NSAccessibility, NSEvent, NSEventModifierFlags, NSEventType, NSView};
use objc2_foundation::{NSPoint, NSProcessInfo, ns_string};
use serde_json::{Value, json};

use crate::browser::Browser;

/// `sites` alone says the rows that are there and who has the keyboard. Before that, `show <site>` gives it to the first
/// box of a site, `tab` and `back` go on from there, `down` and `s` are two other keys, and `close` closes the window.
pub fn answer(browser: &Browser, text: &str) -> Value {
    let Some(settings) = browser.settings_window() else {
        return json!({ "error": "the settings are closed" });
    };
    let (list, window) = (settings.sites(), settings.window());
    let is_done = match text.split_once(' ').unwrap_or((text, "")) {
        ("", _) => true,
        ("show", site) => list.show(site),
        ("tab" | "back" | "down" | "s", _) => {
            let (key, code, flags) = match text {
                "tab" => (ns_string!("\t"), 48, NSEventModifierFlags::empty()),
                "back" => (ns_string!("\u{19}"), 48, NSEventModifierFlags::Shift),
                "down" => (ns_string!("\u{F701}"), 125, NSEventModifierFlags::Function),
                _ => (ns_string!("s"), 1, NSEventModifierFlags::empty()),
            };
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown,
                NSPoint::ZERO,
                flags,
                NSProcessInfo::processInfo().systemUptime(),
                window.windowNumber(),
                None,
                key,
                key,
                false,
                code,
            );
            let focus = window.firstResponder();
            focus
                .zip(event)
                .map(|(focus, key)| focus.keyDown(&key))
                .is_some()
        }
        ("close", _) => {
            window.performClose(None);
            true
        }
        _ => false,
    };
    if !is_done {
        return json!({ "error": "sites [show <site>|tab|back|down|s|close]" });
    }
    window.layoutIfNeeded();
    let focus = window.firstResponder();
    let focus = focus.and_then(|focus| focus.downcast::<NSView>().ok());
    let rows = list.shown().into_iter().map(|(site, place, rules, size)| {
        json!({ "site": site, "y": place.origin.y, "height": place.size.height, "rules": rules, "size": size })
    });
    json!({
        "rows": rows.collect::<Value>(),
        "focus": focus.and_then(|view| view.accessibilityLabel()).map(|label| label.to_string()),
    })
}
