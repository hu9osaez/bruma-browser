//! What an automated run sees of the strip, and how it acts there like a person.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSMenu};
use objc2_foundation::{NSInteger, NSPoint, NSProcessInfo, NSRect};
use serde_json::{Value, json};

use bruma_core::tabs::layout::Item;

use crate::browser::command::Mouse;
use crate::strip::Strip;
use crate::strip::picture::{Mark, Sound};

/// What is in the strip, in its own points from its left top corner.
pub fn state(strip: &Strip) -> Value {
    let shown = strip.shown();
    let items = strip.frames().into_iter().map(|(item, frame, close)| {
        let mut one = rect(frame);
        match item {
            Item::Tab(index) => {
                one["tab"] = index.into();
                one["private"] = shown.tabs[index].private.into();
                one["close"] = close.map_or(Value::Null, rect);
                one["icon"] = icon(&shown.tabs[index].mark);
                one["sound"] = match shown.tabs[index].sound {
                    Sound::Quiet => Value::Null,
                    Sound::Playing => "playing".into(),
                    Sound::Muted => "muted".into(),
                };
            }
            Item::Chip(id) => {
                one["group"] = id.to_string().into();
                one["text"] = shown.chip_text(id).to_string().into();
            }
        }
        one
    });
    json!({
        "items": items.collect::<Value>(),
        "seen": strip.layout_now().seen,
        "plus": rect(strip.plus_frame()),
        "dragging": strip.lifted().is_some(),
        "editing": strip.edited_name(),
        "painted": strip.painted(),
    })
}

fn icon(mark: &Mark) -> Value {
    match mark {
        Mark::Nothing => Value::Null,
        Mark::Globe => "globe".into(),
        Mark::Inner(inner) => inner.address().into(),
        Mark::Site(icon) => icon.middle().into(),
    }
}

fn rect(rect: NSRect) -> Value {
    let NSRect { origin, size } = rect;
    json!({ "x": origin.x, "y": origin.y, "width": size.width, "height": size.height })
}

/// Goes through the queue of the app like the events of a real mouse, so that a button can wait for the release.
pub fn act(strip: &Strip, mouse: Mouse, point: NSPoint) {
    let kind = match mouse {
        Mouse::Down => NSEventType::LeftMouseDown,
        Mouse::Drag => NSEventType::LeftMouseDragged,
        Mouse::Up => NSEventType::LeftMouseUp,
        Mouse::Middle => NSEventType::OtherMouseUp,
        Mouse::Move | Mouse::Leave => NSEventType::MouseMoved,
    };
    let window = strip.window().expect("the strip is in a window");
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind,
        strip.convertPoint_toView(point, None),
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    )
    .expect("a mouse event");
    match mouse {
        // The real ones come from the tracking area, which only works in the app that a person uses.
        Mouse::Move => strip.mouseMoved(&event),
        Mouse::Leave => strip.mouseExited(&event),
        // An event made like this one has no button number.
        Mouse::Middle => strip.close_at(strip.along_point(point)),
        _ => NSApplication::sharedApplication(strip.mtm()).postEvent_atStart(&event, false),
    }
}

/// The menu at a point.
pub fn menu(strip: &Strip, point: NSPoint, title: Option<&str>) -> Value {
    let item = strip.item_at(strip.along_point(point));
    let menu = item.map_or_else(|| Some(strip.empty_menu()), |item| strip.menu_of(item));
    menu.map_or_else(
        || json!({ "error": "no menu there" }),
        |menu| use_menu(&menu, title),
    )
}

/// The titles of `menu`, or what the item with one of them does.
pub fn use_menu(menu: &Retained<NSMenu>, title: Option<&str>) -> Value {
    let mut titles = Vec::new();
    let mut found = None;
    collect(menu, &mut |menu, index, name| {
        if Some(name.as_str()) == title {
            found = Some((menu, index));
        }
        titles.push(name);
    });
    match (title, found) {
        (None, _) => json!({ "menu": titles }),
        (_, None) => json!({ "error": "no such item" }),
        (_, Some((menu, index))) => {
            menu.performActionForItemAtIndex(index);
            json!({ "ok": true })
        }
    }
}

fn collect(menu: &Retained<NSMenu>, add: &mut dyn FnMut(Retained<NSMenu>, NSInteger, String)) {
    for (index, item) in menu.itemArray().iter().enumerate() {
        if !item.isSeparatorItem() {
            add(menu.clone(), index as NSInteger, item.title().to_string());
        }
        if let Some(list) = item.submenu() {
            collect(&list, add);
        }
    }
}
