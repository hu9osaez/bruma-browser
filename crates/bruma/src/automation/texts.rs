//! Every text that Bruma has on the screen or tells to VoiceOver, to look for one in the wrong language.

use objc2::rc::Retained;
use objc2::{MainThreadOnly, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::WKWebView;
use serde_json::{Value, json};

use super::inner::press_in;
use crate::browser::Browser;

/// The menu bar and all the windows that are open, the panels too.
pub fn shown(browser: &Browser) -> Value {
    let app = NSApplication::sharedApplication(browser.mtm());
    let mut menu = Vec::new();
    if let Some(bar) = app.mainMenu() {
        read_menu(&bar, &mut menu);
    }
    let windows = windows(&app);
    let windows = windows.iter().map(|window| {
        let mut texts = vec![window.title().to_string()];
        if let Some(all) = window_view(window) {
            read(&all, &mut texts);
        }
        texts.retain(|text| !text.is_empty());
        json!(texts)
    });
    json!({ "menu": menu, "windows": windows.collect::<Value>() })
}

/// In the first window that has a control with this name.
pub fn press(browser: &Browser, name: &str) -> Result<(), &'static str> {
    let app = NSApplication::sharedApplication(browser.mtm());
    let windows = windows(&app);
    let contents = windows.iter().filter_map(|it| window_view(it));
    let mut done = Err("no window");
    for content in contents {
        done = press_in(&content, name);
        if done.is_ok() {
            break;
        }
    }
    done
}

fn windows(app: &NSApplication) -> Vec<Retained<NSWindow>> {
    let windows = app.windows().into_iter();
    windows.filter(|window| window.isVisible()).collect()
}

fn window_view(window: &NSWindow) -> Option<Retained<NSView>> {
    let content = window.contentView()?;
    // The bars of a window are next to its content.
    // SAFETY: a plain getter.
    Some(unsafe { content.superview() }.unwrap_or(content))
}

pub fn read_menu(menu: &NSMenu, texts: &mut Vec<String>) {
    for item in menu.itemArray() {
        let title = item.title().to_string();
        if !item.isSeparatorItem() && !item.isHidden() && !title.is_empty() {
            texts.push(title);
        }
        if let Some(inside) = item.submenu() {
            read_menu(&inside, texts);
        }
    }
}

fn read(view: &NSView, texts: &mut Vec<String>) {
    // What a page says is not of Bruma.
    if view.isHidden() || view.downcast_ref::<WKWebView>().is_some() {
        return;
    }
    let label = view.accessibilityLabel();
    texts.extend(label.map(|text| text.to_string()));
    texts.extend(view.toolTip().map(|text| text.to_string()));
    if let Some(field) = view.downcast_ref::<NSTextField>() {
        texts.push(field.stringValue().to_string());
        let hint = field.placeholderString();
        texts.extend(hint.map(|hint| hint.to_string()));
    } else if let Some(choices) = view.downcast_ref::<NSPopUpButton>() {
        let titles = choices.itemTitles();
        texts.extend(titles.iter().map(|title| title.to_string()));
    } else if let Some(button) = view.downcast_ref::<NSButton>() {
        texts.push(button.title().to_string());
    } else if let Some(segments) = view.downcast_ref::<NSSegmentedControl>() {
        for index in 0..segments.segmentCount() {
            let label = segments.labelForSegment(index);
            texts.extend(label.map(|label| label.to_string()));
            // SAFETY: a plain getter.
            let help: Option<Retained<NSString>> =
                unsafe { msg_send![segments, toolTipForSegment: index] };
            texts.extend(help.map(|help| help.to_string()));
        }
    } else if let Some(table) = view.downcast_ref::<NSTableView>()
        && table.headerView().is_some()
    {
        let columns = table.tableColumns();
        texts.extend(columns.iter().map(|column| column.title().to_string()));
    }
    for inside in view.subviews() {
        read(&inside, texts);
    }
}
