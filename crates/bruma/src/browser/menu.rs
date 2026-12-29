//! The menu bar, as a table.

use std::ffi::CStr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags as Keys, NSMenu, NSMenuItem};
use objc2_foundation::{NSInteger, NSString};

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::sites::Rule;

use crate::bookmarks::Action;
use crate::browser::command::Command;

enum Entry {
    Run(&'static str, Keys, &'static str, Command),
    /// A key equivalent that no menu shows.
    Hidden(Keys, &'static str, Command),
    /// A standard action for whatever has the focus.
    Send(&'static str, Keys, &'static str, &'static CStr),
    Separator,
}
use Entry::{Hidden, Run, Send, Separator};

const NONE: Keys = Keys::empty();
const CMD: Keys = Keys::Command;
const CTRL: Keys = Keys::Control;
/// With Shift the key has to be upper case, or AppKit never matches it.
const CMD_SHIFT: Keys = CMD.union(Keys::Shift);
const CTRL_SHIFT: Keys = CTRL.union(Keys::Shift);
const CMD_OPTION: Keys = CMD.union(Keys::Option);
const CMD_CTRL: Keys = CMD.union(CTRL);

const WINDOW_MENU: &str = "menu.window.title";
pub const HISTORY_MENU: &str = "menu.history.title";
/// The folders go after what the table has.
pub const BOOKMARKS_MENU: &str = "menu.bookmarks.title";

static MENUS: &[(&str, &[Entry])] = &[
    (
        "menu.app.title",
        &[
            Send("menu.app.about", NONE, "", c"orderFrontStandardAboutPanel:"),
            Run(
                "menu.app.welcome",
                NONE,
                "",
                Command::Go(Address::Inner(Inner::Welcome)),
            ),
            Separator,
            Run("menu.app.settings", CMD, ",", Command::ShowSettings),
            Separator,
            Send("menu.app.hide", CMD, "h", c"hide:"),
            Send(
                "menu.app.hide_others",
                CMD_OPTION,
                "h",
                c"hideOtherApplications:",
            ),
            Send("menu.app.show_all", NONE, "", c"unhideAllApplications:"),
            Separator,
            Send("menu.app.quit", CMD, "q", c"terminate:"),
        ],
    ),
    (
        "menu.file.title",
        &[
            Run("menu.file.new_tab", CMD, "t", Command::NewTab(None)),
            Run(
                "menu.file.new_private_tab",
                CMD_SHIFT,
                "N",
                Command::NewPrivateTab(None),
            ),
            Run("menu.file.open_address", CMD, "l", Command::EditAddress),
            Separator,
            Run(
                "menu.file.duplicate_tab",
                NONE,
                "",
                Command::DuplicateTab(None),
            ),
            Run("menu.file.close_tab", CMD, "w", Command::CloseActiveTab),
            Run("menu.file.reopen_tab", CMD_SHIFT, "T", Command::ReopenTab),
            Send("menu.file.close_window", CMD_SHIFT, "W", c"performClose:"),
            Separator,
            Run("menu.file.save_page", CMD, "s", Command::SavePage),
            Run("menu.file.export_pdf", NONE, "", Command::ExportPdf),
            Run("menu.file.share", NONE, "", Command::Share),
            Run("menu.file.print", CMD, "p", Command::Print),
        ],
    ),
    (
        "menu.edit.title",
        &[
            Send("menu.edit.undo", CMD, "z", c"undo:"),
            Send("menu.edit.redo", CMD_SHIFT, "Z", c"redo:"),
            Separator,
            Send("menu.edit.cut", CMD, "x", c"cut:"),
            Send("menu.edit.copy", CMD, "c", c"copy:"),
            Run(
                "menu.edit.copy_address",
                CMD_SHIFT,
                "C",
                Command::CopyAddress,
            ),
            Send("menu.edit.paste", CMD, "v", c"paste:"),
            Run("menu.edit.paste_and_go", NONE, "", Command::PasteAndGo),
            Send(
                "menu.edit.paste_plain",
                CMD_OPTION.union(Keys::Shift),
                "V",
                c"pasteAsPlainText:",
            ),
            Send("menu.edit.delete", NONE, "", c"delete:"),
            Send("menu.edit.select_all", CMD, "a", c"selectAll:"),
            Separator,
            Run("menu.edit.find", CMD, "f", Command::Find),
            Run("menu.edit.find_next", CMD, "g", Command::FindNext),
            Run(
                "menu.edit.find_previous",
                CMD_SHIFT,
                "G",
                Command::FindPrevious,
            ),
        ],
    ),
    (
        "menu.view.title",
        &[
            Run("menu.view.reload", CMD, "r", Command::Reload),
            Run(
                "menu.view.reload_fresh",
                CMD_OPTION,
                "r",
                Command::ReloadWithoutCache,
            ),
            Hidden(CMD_SHIFT, "R", Command::ReloadWithoutCache),
            Run("menu.view.stop", CMD, ".", Command::Stop),
            Separator,
            Run("menu.view.reader", CMD_CTRL, "r", Command::ToggleReader),
            Separator,
            Run(
                "menu.view.block_ads",
                NONE,
                "",
                Command::ToggleRule(Rule::ShowsAds),
            ),
            Run(
                "menu.view.keep_awake",
                NONE,
                "",
                Command::ToggleRule(Rule::StaysAwake),
            ),
            Run(
                "menu.view.allow_windows",
                NONE,
                "",
                Command::ToggleRule(Rule::OpensWindows),
            ),
            Separator,
            Run("menu.view.tabs_on_side", NONE, "", Command::ToggleColumn),
            Run(
                "menu.view.floating_video",
                CMD_SHIFT,
                "P",
                Command::ToggleFloating,
            ),
            Run("menu.view.stop_sound", NONE, "", Command::StopSound(None)),
            Run(
                "menu.view.inspector",
                CMD_OPTION,
                "i",
                Command::ToggleInspector,
            ),
            Separator,
            Run("menu.view.actual_size", CMD, "0", Command::ActualSize),
            Run("menu.view.zoom_in", CMD, "+", Command::ZoomIn),
            Hidden(CMD, "=", Command::ZoomIn),
            Run("menu.view.zoom_out", CMD, "-", Command::ZoomOut),
            Separator,
            Send("menu.view.full_screen", CMD_CTRL, "f", c"toggleFullScreen:"),
        ],
    ),
    (
        HISTORY_MENU,
        &[
            Run("menu.history.back", CMD, "[", Command::Back),
            Run("menu.history.forward", CMD, "]", Command::Forward),
            Run("menu.history.home", CMD_SHIFT, "H", Command::GoHome),
            Separator,
            Run("menu.history.show_all", CMD, "y", Command::ShowHistory),
            Run("menu.history.clear", NONE, "", Command::AskToClearHistory),
            Run(
                "menu.history.clear_data",
                NONE,
                "",
                Command::AskToClearData(None),
            ),
        ],
    ),
    (
        BOOKMARKS_MENU,
        &[
            Run(
                "menu.bookmarks.save_page",
                CMD,
                "d",
                Command::Bookmarks(Action::KeepPage),
            ),
            Run(
                "menu.bookmarks.show_all",
                CMD_OPTION,
                "b",
                Command::Bookmarks(Action::ShowAll),
            ),
            Run(
                "menu.bookmarks.bar",
                CMD_SHIFT,
                "B",
                Command::Bookmarks(Action::ToggleBar),
            ),
            Separator,
            Run(
                "menu.bookmarks.import_browser",
                NONE,
                "",
                Command::Bookmarks(Action::ShowImport),
            ),
            Run(
                "menu.bookmarks.import_file",
                NONE,
                "",
                Command::Bookmarks(Action::ChooseImport),
            ),
            Run(
                "menu.bookmarks.export",
                NONE,
                "",
                Command::Bookmarks(Action::ChooseExport),
            ),
        ],
    ),
    (
        "menu.extensions.title",
        &[
            Run(
                "menu.extensions.install",
                NONE,
                "",
                Command::ChooseExtension,
            ),
            Run(
                "menu.extensions.manage",
                CMD_OPTION,
                "e",
                Command::ManageExtensions,
            ),
        ],
    ),
    (
        WINDOW_MENU,
        &[
            Send("menu.window.minimize", CMD, "m", c"performMiniaturize:"),
            Send("menu.window.zoom", NONE, "", c"performZoom:"),
            Separator,
            Run("menu.window.next_tab", CTRL, "\t", Command::NextTab),
            Run(
                "menu.window.previous_tab",
                CTRL_SHIFT,
                "\u{19}",
                Command::PreviousTab,
            ),
            Run("menu.window.search_tabs", CMD, "k", Command::SearchTabs),
            Run(
                "menu.window.downloads",
                CMD_OPTION,
                "l",
                Command::ShowDownloads,
            ),
            Run("menu.window.usage", CMD_CTRL, "u", Command::ShowUsage),
            Hidden(CMD, "1", Command::SelectTab(0)),
            Hidden(CMD, "2", Command::SelectTab(1)),
            Hidden(CMD, "3", Command::SelectTab(2)),
            Hidden(CMD, "4", Command::SelectTab(3)),
            Hidden(CMD, "5", Command::SelectTab(4)),
            Hidden(CMD, "6", Command::SelectTab(5)),
            Hidden(CMD, "7", Command::SelectTab(6)),
            Hidden(CMD, "8", Command::SelectTab(7)),
            Hidden(CMD, "9", Command::SelectLastTab),
            Separator,
            Send("menu.window.all_to_front", NONE, "", c"arrangeInFront:"),
        ],
    ),
];

/// The command of the item that `install` marked with `tag`.
pub fn command(tag: NSInteger) -> Option<&'static Command> {
    let mut entries = MENUS.iter().flat_map(|(_, entries)| *entries);
    match entries.nth(tag.try_into().ok()?)? {
        Run(.., command) | Hidden(.., command) => Some(command),
        Send(..) | Separator => None,
    }
}

/// The item that runs `command`, for another menu.
pub fn again(
    command: &Command,
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> Option<Retained<NSMenuItem>> {
    let mut entries = MENUS.iter().flat_map(|(_, entries)| *entries);
    let tag = entries.position(|entry| matches!(entry, Run(.., own) if own == command))?;
    let entry = MENUS.iter().flat_map(|(_, entries)| *entries).nth(tag)?;
    let item = item(entry, tag as NSInteger, target, mtm);
    item.setKeyEquivalent(&NSString::new());
    Some(item)
}

/// Items with a command send `runMenuItem:` to `target`.
pub fn install(app: &NSApplication, target: &AnyObject) {
    let mtm = app.mtm();
    let bar = NSMenu::new(mtm);
    let mut tag = 0;
    for (title, entries) in MENUS {
        let is_window = *title == WINDOW_MENU;
        let title = say!(*title);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
        for entry in *entries {
            menu.addItem(&item(entry, tag, target, mtm));
            tag += 1;
        }
        let holder = NSMenuItem::new(mtm);
        holder.setTitle(&title);
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
        if is_window {
            app.setWindowsMenu(Some(&menu));
        }
    }
    app.setMainMenu(Some(&bar));
}

fn item(
    entry: &Entry,
    tag: NSInteger,
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let (title, keys, key, action, target) = match entry {
        Separator => return NSMenuItem::separatorItem(mtm),
        Run(title, keys, key, _) => (*title, keys, key, sel!(runMenuItem:), Some(target)),
        Hidden(keys, key, _) => ("", keys, key, sel!(runMenuItem:), Some(target)),
        Send(title, keys, key, selector) => (*title, keys, key, Sel::register(selector), None),
    };
    let item = NSMenuItem::new(mtm);
    if !title.is_empty() {
        item.setTitle(&say!(title));
    }
    item.setKeyEquivalent(&NSString::from_str(key));
    item.setKeyEquivalentModifierMask(*keys);
    // SAFETY: the action is `runMenuItem:`, which the target implements, or a standard one for the responder chain.
    unsafe {
        item.setAction(Some(action));
        item.setTarget(target);
    }
    item.setTag(tag);
    if matches!(entry, Hidden(..)) {
        item.setHidden(true);
        item.setAllowsKeyEquivalentWhenHidden(true);
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_shortcuts_resolve_without_overriding_reader() {
        for (keys, key, expected) in [
            (CMD, "r", Command::Reload),
            (CMD_OPTION, "r", Command::ReloadWithoutCache),
            (CMD_CTRL, "r", Command::ToggleReader),
            (CMD_SHIFT, "R", Command::ReloadWithoutCache),
        ] {
            let mut bindings = MENUS
                .iter()
                .flat_map(|(_, entries)| *entries)
                .enumerate()
                .filter(|(_, entry)| match entry {
                    Run(_, modifiers, letter, _)
                    | Hidden(modifiers, letter, _)
                    | Send(_, modifiers, letter, _) => *modifiers == keys && *letter == key,
                    Separator => false,
                });
            let actual = bindings
                .next()
                .and_then(|(tag, _)| command(tag as NSInteger));
            assert_eq!(actual, Some(&expected), "{keys:?} {key}");
            assert!(
                bindings.next().is_none(),
                "duplicate shortcut: {keys:?} {key}"
            );
        }
    }
}
