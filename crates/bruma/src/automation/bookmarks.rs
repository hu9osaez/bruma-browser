//! What an automated run sees of the bookmarks, and how it acts there like a person.

use std::path::Path;

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBitmapImageRep, NSImage, NSMenu, NSMenuDelegate,
};
use objc2_foundation::NSInteger;
use serde_json::{Value, json};

use bruma_core::bookmarks::to_json;

use crate::automation::inner::{look, press_in};
use crate::automation::strip::use_menu;
use crate::bookmarks::import;
use crate::browser::Browser;
use crate::browser::menu::BOOKMARKS_MENU;

/// `bookmarks` alone says everything. With words it does something first:
/// `press <n> [command|middle]`, `menu <n> [title]` and `right <n> [title]` on the bar, `list <n> [title]` on a folder of
/// the menu bar, `star` in the address, `name <text>`, `folder <n>` and `done` in the popover, and `search <text>`,
/// `row <n> [title]`, `write <text>`, `undo` and `close` in the window.
/// `import` says what the list of the other browsers has, after `press <name>` or `allow <browser> /<folder>` there.
pub fn answer(browser: &Browser, text: &str) -> Value {
    let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
    let (first, title) = rest.split_once(' ').unwrap_or((rest, ""));
    let title = Some(title).filter(|title| !title.is_empty());
    let marks = browser.bookmarks();
    let (bar, window) = (marks.bar.borrow().clone(), marks.window.borrow().clone());
    let editor = marks.editor.borrow().clone();
    let number = first.parse::<usize>().unwrap_or(usize::MAX);
    let is_done = match verb {
        "" => true,
        "import" => return use_import(browser, rest),
        "press" => {
            let (command, middle) = (title == Some("command"), title == Some("middle"));
            bar.is_some_and(|bar| bar.press_at(number, command, middle))
        }
        "menu" | "right" => {
            let menu = bar.and_then(|bar| bar.menu_at(number, verb == "right"));
            return menu.map_or_else(nothing, |menu| {
                let mut answer = use_menu(&menu, title);
                if title.is_none() {
                    let items = menu.itemArray().into_iter();
                    let items = items.filter(|item| !item.isSeparatorItem());
                    answer["icons"] = items.map(|item| picture(item.image())).collect();
                }
                answer
            });
        }
        "row" => {
            let menu = window.and_then(|window| window.menu_of_row(number as NSInteger));
            return menu.map_or_else(nothing, |menu| use_menu(&menu, title));
        }
        "list" => {
            let menu = open_folder(browser, number);
            return menu.map_or_else(nothing, |menu| {
                let answer = use_menu(&menu, title);
                if let Some(delegate) = menu.delegate() {
                    delegate.menuDidClose(&menu);
                }
                answer
            });
        }
        "star" => {
            let star = marks.star.get().filter(|star| !star.view().isHidden());
            // SAFETY: the action takes any sender.
            star.map(|star| unsafe { star.view().performClick(None) })
                .is_some()
        }
        "folder" => editor.is_some_and(|editor| editor.choose(number)),
        "name" => editor.map(|editor| editor.write(rest)).is_some(),
        "done" => editor.map(|editor| editor.close()).is_some(),
        "search" => window.map(|window| window.write(rest)).is_some(),
        "write" => window.is_some_and(|window| window.write_in_place(rest)),
        "undo" => window.map(|window| window.undo()).is_some(),
        "close" => window
            .map(|window| window.window().performClose(None))
            .is_some(),
        _ => false,
    };
    if is_done { state(browser) } else { nothing() }
}

fn use_import(browser: &Browser, text: &str) -> Value {
    let own = &browser.bookmarks().import;
    if let Some(name) = text.strip_prefix("press ") {
        let done = match own.window() {
            Some(window) => press_in(window.chooser().view(), name),
            None => Err("the window is closed"),
        };
        if let Err(error) = done {
            return json!({ "error": error });
        }
    } else if let Some(rest) = text.strip_prefix("allow ") {
        // The panel of the system is out of reach of a test.
        let chosen = rest.split_once(" /").and_then(|(name, folder)| {
            let chooser = own.chooser()?;
            let other = import::named(name)?;
            chooser.allow_folder(other, &Path::new("/").join(folder));
            Some(())
        });
        if chosen.is_none() {
            return nothing();
        }
    }
    let window = own.window().map(|window| {
        let (texts, controls) = look(window.chooser().view());
        json!({ "texts": texts, "controls": controls })
    });
    json!({ "window": window })
}

fn nothing() -> Value {
    json!({ "error": "nothing there to do that with" })
}

/// The color in the middle of the icon of a site, or what a symbol of the system says.
fn picture(image: Option<Retained<NSImage>>) -> Value {
    let color = |picture: &NSBitmapImageRep| {
        let middle = picture.colorAtX_y(picture.pixelsWide() / 2, picture.pixelsHigh() / 2)?;
        let parts = [
            middle.redComponent(),
            middle.greenComponent(),
            middle.blueComponent(),
        ];
        let [red, green, blue] = parts.map(|part| (part * 255.0).round() as u8);
        Some(format!("#{red:02x}{green:02x}{blue:02x}"))
    };
    let Some(image) = image else {
        return Value::Null;
    };
    let pictures = image.representations();
    let pixels = pictures
        .iter()
        .find_map(|one| one.downcast::<NSBitmapImageRep>().ok());
    match pixels {
        Some(pixels) => color(&pixels).into(),
        None => image
            .accessibilityDescription()
            .map(|text| text.to_string())
            .into(),
    }
}

/// One of the two folders of the menu bar, with what it has when it opens.
fn open_folder(browser: &Browser, index: usize) -> Option<Retained<NSMenu>> {
    let app = NSApplication::sharedApplication(browser.window().mtm());
    let title = say!(BOOKMARKS_MENU);
    let menu = app.mainMenu()?.itemWithTitle(&title)?.submenu()?;
    let folders = menu.itemArray();
    let mut folders = folders.iter().filter_map(|item| item.submenu());
    let folder = folders.nth(index)?;
    folder.delegate()?.menuNeedsUpdate(&folder);
    Some(folder)
}

fn state(browser: &Browser) -> Value {
    let marks = browser.bookmarks();
    let bar = marks.bar.borrow().clone().map(|bar| {
        let (buttons, more) = bar.shown();
        let items = buttons.iter().map(|button| {
            json!({
                "name": button.title().to_string(),
                "icon": picture(button.picture()),
                "hint": button.toolTip().map(|hint| hint.to_string()),
                "label": button.accessibilityLabel().map(|label| label.to_string()),
                "width": button.frame().size.width,
            })
        });
        let names = buttons.iter().map(|button| button.title().to_string());
        json!({
            "names": names.collect::<Value>(),
            "items": items.collect::<Value>(),
            "more": more,
        })
    });
    let editor = marks.editor.borrow().clone().map(|editor| {
        let (title, name, folder, folders) = editor.shown();
        json!({ "title": title, "name": name, "folder": folder, "folders": folders, "on_screen": editor.is_on_screen() })
    });
    let window = marks.window.borrow().clone().map(|window| {
        let rows = window.shown().into_iter();
        rows.map(|(name, address, level, selected)| {
            json!({ "name": name, "url": address, "level": level, "selected": selected })
        })
        .collect::<Value>()
    });
    let star = marks.star.get().expect("the browser is open");
    json!({
        "tree": to_json(&marks.kept.now()),
        "star": if star.view().isHidden() { "none" } else if star.is_full() { "full" } else { "empty" },
        "bar": bar,
        "editor": editor,
        "window": window,
    })
}
