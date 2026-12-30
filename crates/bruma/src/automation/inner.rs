use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use crate::browser::{Browser, mouse_event};

pub fn shown(browser: &Browser) -> Value {
    let Some(inner) = browser.front_inner() else {
        return json!({ "page": null });
    };
    browser.window().layoutIfNeeded();
    let (texts, controls) = look(inner.view());
    let page = browser.front().as_awake().and_then(|awake| awake.inner());
    json!({
        "page": page.map(|page| page.address()),
        "texts": texts,
        "controls": controls,
        "state": inner.state(),
    })
}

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
    let (place, hit) = under(browser, root, point);
    let event = |kind| mouse_event(browser.window(), kind, place, keys);
    if let Some(hit) = hit {
        hit.mouseDown(&event(NSEventType::LeftMouseDown));
        hit.mouseUp(&event(NSEventType::LeftMouseUp));
    }
}

pub fn half_click(browser: &Browser, point: NSPoint, is_down: bool) -> Result<(), &'static str> {
    let inner = browser.front_inner().ok_or("no page of Bruma")?;
    let (place, hit) = under(browser, inner.view(), point);
    let hit = hit.ok_or("nothing there")?;
    let event = |kind| mouse_event(browser.window(), kind, place, NSEventModifierFlags::empty());
    if is_down {
        hit.mouseDown(&event(NSEventType::LeftMouseDown));
    } else {
        hit.mouseUp(&event(NSEventType::LeftMouseUp));
    }
    Ok(())
}

pub fn click_download(browser: &Browser, row: usize, on_button: bool) -> Result<(), &'static str> {
    let list = browser.download_list().open_view();
    let list = list.ok_or("the list is closed")?;
    let views = in_sight(&list);
    let mut tables = views
        .iter()
        .filter_map(|view| view.downcast_ref::<NSTableView>());
    let table = tables.next().ok_or("no list")?;
    let window = table.window().ok_or("no window")?;
    if row as NSInteger >= table.numberOfRows() {
        return Err("no such row");
    }
    let cell = table.viewAtColumn_row_makeIfNecessary(0, row as NSInteger, true);
    let mut target = cell.ok_or("no such row")?;
    if on_button {
        let inside = in_sight(&target).into_iter();
        let button = inside.filter(|view| view.downcast_ref::<NSButton>().is_some());
        target = button.last().ok_or("no button")?;
    }
    let bounds = target.bounds();
    let place = NSPoint::new(bounds.mid().x, bounds.mid().y);
    let place = target.convertPoint_toView(place, None);
    let event = |kind| mouse_event(&window, kind, place, NSEventModifierFlags::empty());
    let app = NSApplication::sharedApplication(browser.mtm());
    let up = event(NSEventType::LeftMouseUp);
    // A button waits for the second half inside the first one. In the queue it may lose its window while that one opens.
    if on_button {
        app.postEvent_atStart(&up, false);
    }
    app.sendEvent(&event(NSEventType::LeftMouseDown));
    if !on_button {
        app.sendEvent(&up);
    }
    Ok(())
}

/// Where `point` of the page is in the window, and the view there.
fn under(browser: &Browser, root: &NSView, point: NSPoint) -> (NSPoint, Option<Retained<NSView>>) {
    browser.window().layoutIfNeeded();
    let point = NSPoint::new(point.x, root.bounds().size.height - point.y);
    let place = root.convertPoint_toView(point, None);
    // SAFETY: a plain getter.
    let parent = unsafe { root.superview() };
    let hit = parent.and_then(|parent| root.hitTest(parent.convertPoint_fromView(place, None)));
    (place, hit)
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
