//! What the page of Bruma in front has on the screen, and how a test uses it.

use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use crate::browser::Browser;

/// No page while the tab in front shows the web.
pub fn shown(browser: &Browser) -> Value {
    let Some(inner) = browser.front_inner() else {
        return json!({ "page": null });
    };
    browser.window().layoutIfNeeded();
    let (texts, controls) = look(inner.view());
    let page = browser
        .front_page()
        .and_then(|page| browser.inner_of(&page));
    json!({
        "page": page.map(|page| page.address()),
        "texts": texts,
        "controls": controls,
        "state": inner.state(),
    })
}

/// The texts and the controls that are in sight in `root`.
pub fn look(root: &NSView) -> (Vec<String>, Vec<Value>) {
    let (mut texts, mut controls) = (Vec::new(), Vec::new());
    for view in in_sight(root) {
        if let Some(field) = view.downcast_ref::<NSTextField>() {
            let text = field.stringValue().to_string();
            if field.isEditable() {
                let hint = field.placeholderString().map(|hint| hint.to_string());
                controls.push(json!({ "field": hint, "text": text }));
            } else if !text.is_empty() {
                texts.push(text);
            }
        } else if let Some(control) = view.downcast_ref::<NSControl>()
            && let Some(name) = name(control)
        {
            controls.push(json!({
                "button": name,
                "enabled": control.isEnabled(),
                "on": state(control),
            }));
        }
    }
    (texts, controls)
}

/// Presses the button, the box or the switch with this name. In a list to choose from, `name` is the one to choose.
/// The short list of the downloads comes before the page while it is open, and a tab that sleeps has its own button.
pub fn press(browser: &Browser, wanted: &str) -> Result<(), &'static str> {
    let (inner, veil) = (browser.front_inner(), browser.front_veil());
    let list = browser.download_list().open_view();
    let page = inner.as_ref().map(|inner| inner.view());
    let page = page.or(veil.as_deref().map(|veil| &**veil));
    let root = list.as_deref().or(page);
    let root = root.ok_or("no page of Bruma")?;
    browser.window().layoutIfNeeded();
    press_in(root, wanted)
}

pub fn press_in(root: &NSView, wanted: &str) -> Result<(), &'static str> {
    for view in in_sight(root) {
        if let Some(choice) = view.downcast_ref::<NSPopUpButton>() {
            let title = NSString::from_str(wanted);
            if choice.itemWithTitle(&title).is_some() {
                choice.selectItemWithTitle(&title);
                // SAFETY: the target of a control implements its action.
                unsafe { choice.sendAction_to(choice.action(), choice.target().as_deref()) };
                return Ok(());
            }
        } else if let Some(control) = view.downcast_ref::<NSControl>()
            && name(control).as_deref() == Some(wanted)
        {
            if !control.isEnabled() {
                return Err("it is disabled");
            }
            // SAFETY: the action of AppKit takes a sender.
            unsafe { control.performClick(None) };
            return Ok(());
        }
    }
    Err("no such button")
}

/// Chooses what the menu of a right click on the button offers.
pub fn choose(browser: &Browser, button: &str, item: &str) -> Result<(), &'static str> {
    let inner = browser.front_inner().ok_or("no page of Bruma")?;
    let views = in_sight(inner.view());
    let mut controls = views
        .iter()
        .filter_map(|view| view.downcast_ref::<NSControl>());
    let control = controls.find(|control| name(control).as_deref() == Some(button));
    let menu = control.ok_or("no such button")?.menu().ok_or("no menu")?;
    let index = menu.indexOfItemWithTitle(&NSString::from_str(item));
    if index < 0 {
        return Err("no such item");
    }
    menu.performActionForItemAtIndex(index);
    Ok(())
}

/// Writes `text` in the field in use or in the first one, in the place of what it has, as a person does.
pub fn write(browser: &Browser, text: &str) -> Result<(), &'static str> {
    let inner = browser.front_inner().ok_or("no page of Bruma")?;
    let views = in_sight(inner.view());
    let fields = views
        .iter()
        .filter_map(|view| view.downcast_ref::<NSTextField>());
    let fields: Vec<_> = fields.filter(|field| field.isEditable()).collect();
    let in_use = fields.iter().find(|field| field.currentEditor().is_some());
    let field = in_use.or(fields.first()).copied();
    let field = field.ok_or("no field")?;
    browser.window().makeFirstResponder(Some(field));
    let editor = field.currentEditor().ok_or("the field takes no text")?;
    let all = NSRange::new(0, editor.string().length());
    editor.setSelectedRange(all);
    if let Some(editor) = editor.downcast_ref::<NSTextView>() {
        // SAFETY: a text view takes a string.
        unsafe { editor.insertText_replacementRange(&NSString::from_str(text), all) };
    }
    Ok(())
}

/// Presses Return in the field that is in use.
pub fn accept(browser: &Browser) -> Result<(), &'static str> {
    let first = browser.window().firstResponder();
    let editor = first.and_then(|first| first.downcast::<NSTextView>().ok());
    let editor = editor.ok_or("nobody is writing")?;
    // SAFETY: a standard action of AppKit.
    unsafe { NSResponder::doCommandBySelector(&editor, sel!(insertNewline:)) };
    Ok(())
}

/// A real click at `point`, from the top of the page. It goes to what a person would press there.
pub fn click(browser: &Browser, root: &NSView, point: NSPoint, keys: NSEventModifierFlags) {
    browser.window().layoutIfNeeded();
    let point = NSPoint::new(point.x, root.bounds().size.height - point.y);
    let place = root.convertPoint_toView(point, None);
    // SAFETY: a plain getter.
    let parent = unsafe { root.superview() };
    let hit = parent.and_then(|parent| root.hitTest(parent.convertPoint_fromView(place, None)));
    let event = |kind| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            place,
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
    if let Some(hit) = hit {
        hit.mouseDown(&event(NSEventType::LeftMouseDown));
        hit.mouseUp(&event(NSEventType::LeftMouseUp));
    }
}

fn name(control: &NSControl) -> Option<String> {
    let button = control.downcast_ref::<NSButton>();
    let title = button.map(|button| button.title().to_string());
    let title = title.filter(|title| !title.is_empty());
    let label = || control.accessibilityLabel().map(|label| label.to_string());
    label().filter(|label| !label.is_empty()).or(title)
}

fn state(control: &NSControl) -> Option<bool> {
    let state = control
        .downcast_ref::<NSButton>()
        .map(|button| button.state())
        .or_else(|| control.downcast_ref::<NSSwitch>().map(|it| it.state()))?;
    Some(state == NSControlStateValueOn)
}

/// The views of `root` that are not hidden, from the first to the last.
fn in_sight(root: &NSView) -> Vec<Retained<NSView>> {
    let mut found = Vec::new();
    for view in root.subviews() {
        if !view.isHidden() {
            let below = in_sight(&view);
            found.push(view);
            found.extend(below);
        }
    }
    found
}
