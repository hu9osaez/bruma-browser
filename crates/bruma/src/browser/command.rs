use std::path::PathBuf;
use std::time::Duration;

use bruma_core::address::Address;
use bruma_core::article::{Change, Look};
use bruma_core::language::Language;
use bruma_core::lasting::Privacy;
use bruma_core::search::Engine;
use bruma_core::settings::Start;
use bruma_core::sites::Rule;
use bruma_core::tabs::{Color, GroupId, Place};
use bruma_extensions::package::Id;

use crate::bookmarks::{self, Action};
use crate::extensions::notices::Press;
use crate::page::relief::Shortage;
use crate::start;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    NewTab(Option<Address>),
    NewPrivateTab(Option<Address>),
    CloseTab(usize),
    CloseActiveTab,
    DuplicateTab(Option<usize>),
    StopSound(Option<usize>),
    /// `true` mutes the tab, whatever it plays later, and `false` lets it sound.
    MuteTab(usize, bool),
    /// The same for every tab of that kind on exactly that host.
    MuteSite(Privacy, String, bool),
    ReopenTab,
    SelectTab(usize),
    SelectLastTab,
    NextTab,
    PreviousTab,
    SearchTabs,
    MoveTab(usize, Place),
    SetPinned(usize, bool),
    GroupTab(usize),
    JoinGroup(usize, GroupId),
    LeaveGroup(usize),
    NewTabInGroup(GroupId),
    MoveGroup(GroupId, usize),
    ToggleGroup(GroupId),
    NameGroup(GroupId, String),
    PaintGroup(GroupId, Color),
    EditGroup(GroupId),
    /// Its tabs stay.
    Ungroup(GroupId),
    /// With its tabs.
    CloseGroup(GroupId),
    Go(Address),
    EditAddress,
    CopyAddress,
    /// Goes to the address in the clipboard, or looks for the text.
    PasteAndGo,
    Share,
    Back,
    Forward,
    GoHome,
    SetHome(String),
    ToggleHomeButton,
    /// What Bruma opens with from the next time.
    StartWith(Start),
    SearchWith(Engine),
    Speak(Option<Language>),
    /// Whether the engine gets what somebody types in the address, to say what others look for.
    ToggleSuggestions,
    Reload,
    /// Asks the server for everything again.
    ReloadWithoutCache,
    Stop,
    /// For the site of the page in front.
    ToggleRule(Rule),
    ToggleRuleOf(String, Rule),
    /// Takes away all the rules of a site.
    ForgetSite(String),
    /// One of the windows that the page in front could not open.
    OpenBlocked(usize),
    /// Lets the site in front open windows from now on.
    AllowWindows,
    /// What it keeps on this Mac. `None` is every site. Asks first.
    AskToClearData(Option<String>),
    ClearData(Option<String>),
    ShowSite,
    ShowSettings,
    /// Puts the tabs in a column at the side of the page, or back over the address.
    ToggleColumn,
    Print,
    /// Makes the video of the page in front float over the other windows, or takes back the one that floats.
    ToggleFloating,
    ToggleInspector,
    ToggleReader,
    ShowReaderLook,
    ChangeReader(Change),
    Find,
    FindNext,
    FindPrevious,
    ZoomIn,
    ZoomOut,
    ActualSize,
    /// Asks for the file.
    ChooseExtension,
    /// Asks before it installs or updates anything.
    InstallExtension(PathBuf),
    /// The one that the page of the store in front is about.
    InstallShownExtension,
    ManageExtensions,
    ShowExtensions,
    PinExtension(Id),
    ToggleExtension(Id),
    /// Asks first.
    RemoveExtension(Id),
    PressExtension(Id),
    ShowExtensionOptions(Id),
    ShowHistory,
    /// Asks how much of it.
    AskToClearHistory,
    ClearHistory(Span),
    /// By their addresses in the history.
    ForgetPages(Vec<String>),
    SavePage,
    ExportPdf,
    ShowDownloads,
    /// The short list under its button. There is none without recent ones.
    ToggleDownloadList,
    CancelDownload(usize),
    /// From where it stopped, or from the start.
    ResumeDownload(usize),
    OpenDownload(usize),
    RevealDownload(usize),
    /// Takes one that does not run away from the list. Its file stays.
    ForgetDownload(usize),
    ClearDownloads,
    /// Opens the window with what each tab uses.
    ShowUsage,
    /// Unless something would be lost, which that window says.
    SleepTab(usize),
    /// How long an unused tab waits to do it. `None` leaves it to the lack of memory.
    SleepAfter(Option<Duration>),
    Bookmarks(Action),
    Start(start::Action),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Span {
    Hour,
    Today,
    All,
}

/// One line of the automation protocol.
#[derive(Debug, PartialEq)]
pub enum Request {
    Do(Command),
    State,
    Usage,
    CloseUsage,
    History(String),
    /// Of what the window has, in points.
    Size(f64, f64),
    /// What the page of Bruma in front shows, after doing something in it.
    Inner(Act),
    /// All the texts of the menu bar and of the open windows, after pressing something in one of them.
    Texts(Option<String>),
    /// The list of sites in the settings.
    Sites(String),
    /// What the menu of a right click has at a point of the page, in CSS pixels. Without one, what the last had.
    PageMenu(Option<(f64, f64)>),
    /// What the bar and the panel have of the extensions, after pressing something in the panel.
    ExtensionsMenu(Option<String>),
    Bookmarks(String),
    SiteData,
    /// The text that was copied. With one here, copies it first. The person's clipboard is another.
    Clipboard(String),
    /// The menu of the address while somebody edits it, or what one of its items does.
    AddressMenu(Option<String>),
    /// Takes the place of what the system says about its memory, which cannot be provoked without root.
    Pressure(Shortage),
    /// Hides the whole app, as ⌘H does, so that WebKit takes no page for visible.
    HideApp,
    Js(String),
    Reader(String),
    /// The body of an async function for the open pop-up of an extension.
    Popup(String),
    /// The same in the page in front, in the world of the scripts of Bruma, which no page can enter.
    OwnWorld(String),
    ClosePopup,
    /// What a person does with a notification of an extension, which goes by its key.
    Notice {
        press: Press,
        key: String,
    },
    Find(String),
    /// Writes each word in a field of the question on the screen.
    Fill(Vec<String>),
    /// Cancels what covers the window, such as the print panel.
    CloseSheet,
    /// What macOS does when somebody presses a link in another app.
    Open(String),
    /// Presses the button of the open sheet that has this title.
    Answer(String),
    /// A real mouse click, in CSS pixels of the page in front, or in points of the page of Bruma. Clicks made by scripts carry no modifier keys.
    Click {
        x: f64,
        y: f64,
        command: bool,
    },
    /// A click on a row of the short list of the downloads, which has to be open. It goes through its window, as the one of
    /// a real mouse does, and no window of a hidden run has the keyboard. `on_button` is the last button of the row.
    ClickDownload {
        row: usize,
        on_button: bool,
    },
    /// A real mouse that moves to there without any button, in CSS pixels of the page in front, or out of the page.
    Hover(Option<(f64, f64)>),
    /// A real mouse that goes down at `x` and up at `to`, in points of the capsule of the address, from its left and its bottom.
    PressAddress {
        x: f64,
        y: f64,
        to: f64,
    },
    /// What there is in the address bar, touching nothing.
    Typing,
    /// A real mouse over the strip of tabs, in its own points.
    Mouse {
        mouse: Mouse,
        x: f64,
        y: f64,
    },
    /// A press of a button at the side of a mouse over a point of the page in front, from its top left. Above it there is the bar.
    Side {
        button: Side,
        x: f64,
        y: f64,
    },
    /// The menu of what is at a point of the strip, or what one of its items does.
    Menu {
        x: f64,
        y: f64,
        title: Option<String>,
    },
    Paint {
        x: f64,
        y: f64,
    },
    /// Light or dark, whatever the system has, and over the other windows: a page that nobody sees is not drawn.
    Look {
        dark: bool,
    },
    /// Enters full screen, or leaves it.
    FullScreen,
    /// Each letter in the panel that looks for a tab. Without it in the address bar, where the cursor is or in the place of the address.
    Type(String),
    /// A key pressed in the window with the consumption or in the panel that looks for a tab, or in the window of the browser when they are closed.
    Key {
        key: Key,
        command: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Look,
    /// By the name of the button.
    Press(String),
    /// In the field in use, or the first one.
    Write(String),
    Accept,
    /// In the menu of a right click, by the name of the button and the title of the item.
    Choose(String, String),
    /// Half of a click at a point of the page of Bruma, so that something can happen before the other half.
    Down(f64, f64),
    Up(f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mouse {
    Down,
    Drag,
    Up,
    /// A click with the button in the middle.
    Middle,
    Move,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Down,
    Up,
    Return,
    Escape,
    Delete,
    Space,
    Plus,
    Minus,
    Zero,
}

impl Request {
    pub fn parse(line: &str) -> Result<Self, String> {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "do" => parse_command(rest).map(Self::Do),
            "state" => Ok(Self::State),
            "usage" => Ok(Self::Usage),
            "close-usage" => Ok(Self::CloseUsage),
            "history" => Ok(Self::History(rest.into())),
            "inner" => parse_act(rest).ok_or(
                "inner [press <name>|write <text>|accept|choose <name> | <item>|<down|up> <x> <y>]"
                    .into(),
            ),
            "texts" => Ok(Self::Texts(rest.strip_prefix("press ").map(Into::into))),
            "sites" => Ok(Self::Sites(rest.into())),
            "page-menu" if rest.is_empty() => Ok(Self::PageMenu(None)),
            "page-menu" => parse_point(rest)
                .map(|point| Self::PageMenu(Some(point)))
                .ok_or("page-menu [<x> <y>]".into()),
            "extensions-menu" => Ok(Self::ExtensionsMenu(
                (!rest.is_empty()).then(|| rest.into()),
            )),
            "bookmarks" => Ok(Self::Bookmarks(rest.into())),
            "site-data" => Ok(Self::SiteData),
            "clipboard" => Ok(Self::Clipboard(rest.into())),
            "address-menu" => Ok(Self::AddressMenu((!rest.is_empty()).then(|| rest.into()))),
            "pressure" => match rest {
                "none" => Ok(Self::Pressure(Shortage::None)),
                "warning" => Ok(Self::Pressure(Shortage::Warning)),
                "critical" => Ok(Self::Pressure(Shortage::Critical)),
                _ => Err("pressure <none|warning|critical>".into()),
            },
            "hide-app" => Ok(Self::HideApp),
            "js" => Ok(Self::Js(rest.into())),
            "reader" => Ok(Self::Reader(rest.into())),
            "popup" => Ok(Self::Popup(rest.into())),
            "own-world" => Ok(Self::OwnWorld(rest.into())),
            "close-popup" => Ok(Self::ClosePopup),
            "notice" => parse_notice(rest).ok_or("notice <click|close|button number> <key>".into()),
            "find" => Ok(Self::Find(rest.into())),
            "open" => Ok(Self::Open(rest.into())),
            "answer" => Ok(Self::Answer(rest.into())),
            "fill" => Ok(Self::Fill(rest.split(' ').map(Into::into).collect())),
            "close-sheet" => Ok(Self::CloseSheet),
            "click" => parse_click(rest).ok_or("click <x> <y> [command]".into()),
            "click-download" => rest
                .strip_suffix(" button")
                .unwrap_or(rest)
                .parse()
                .map(|row| Self::ClickDownload {
                    row,
                    on_button: rest.ends_with(" button"),
                })
                .map_err(|_| "click-download <row> [button]".into()),
            "hover" => parse_hover(rest).ok_or("hover <x> <y>|out".into()),
            "press-address" => {
                parse_press_address(rest).ok_or("press-address <x> <y> [to x]".into())
            }
            "typing" => Ok(Self::Typing),
            "mouse" => {
                parse_mouse(rest).ok_or("mouse <down|drag|up|middle|move|leave> <x> <y>".into())
            }
            "side" => parse_side(rest).ok_or("side <back|forward> <x> <y>".into()),
            "menu" => parse_menu(rest).ok_or("menu <x> <y> [title]".into()),
            "paint" => parse_paint(rest).ok_or("paint <x> <y>".into()),
            "look" if rest == "light" => Ok(Self::Look { dark: false }),
            "look" if rest == "dark" => Ok(Self::Look { dark: true }),
            "full-screen" => Ok(Self::FullScreen),
            "size" => {
                let size = parse_point(rest).map(|(width, height)| Self::Size(width, height));
                size.ok_or("size <width> <height>".into())
            }
            "type" => Ok(Self::Type(rest.into())),
            "key" => parse_key(rest)
                .ok_or("key <down|up|return|escape|delete|space|+|-|0> [command]".into()),
            _ => Err(format!("unknown request: {verb}")),
        }
    }
}

fn parse_act(text: &str) -> Option<Request> {
    let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
    Some(Request::Inner(match verb {
        "" => Act::Look,
        "press" => Act::Press(rest.into()),
        "write" => Act::Write(rest.into()),
        "accept" => Act::Accept,
        "choose" => {
            let (name, item) = rest.split_once(" | ")?;
            Act::Choose(name.into(), item.into())
        }
        "down" | "up" => {
            let (x, y) = parse_point(rest)?;
            if verb == "down" {
                Act::Down(x, y)
            } else {
                Act::Up(x, y)
            }
        }
        _ => return None,
    }))
}

fn parse_notice(text: &str) -> Option<Request> {
    let (press, key) = text.split_once(' ')?;
    let press = match press {
        "click" => Press::Notice,
        "close" => Press::Close,
        number => Press::Button(number.parse().ok()?),
    };
    let key = key.into();
    Some(Request::Notice { press, key })
}

fn parse_point(text: &str) -> Option<(f64, f64)> {
    let (x, y) = text.split_once(' ')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

fn parse_click(text: &str) -> Option<Request> {
    let mut words = text.split(' ');
    let x = words.next()?.parse().ok()?;
    let y = words.next()?.parse().ok()?;
    let command = parse_modifier(words.next())?;
    Some(Request::Click { x, y, command })
}

fn parse_hover(text: &str) -> Option<Request> {
    if text == "out" {
        return Some(Request::Hover(None));
    }
    Some(Request::Hover(Some(parse_point(text)?)))
}

fn parse_press_address(text: &str) -> Option<Request> {
    let mut words = text.split(' ').map(str::parse);
    let x = words.next()?.ok()?;
    let y = words.next()?.ok()?;
    let to = words.next().unwrap_or(Ok(x)).ok()?;
    Some(Request::PressAddress { x, y, to })
}

fn parse_mouse(text: &str) -> Option<Request> {
    let (name, point) = text.split_once(' ')?;
    let mouse = match name {
        "down" => Mouse::Down,
        "drag" => Mouse::Drag,
        "up" => Mouse::Up,
        "middle" => Mouse::Middle,
        "move" => Mouse::Move,
        "leave" => Mouse::Leave,
        _ => return None,
    };
    let (x, y) = parse_point(point)?;
    Some(Request::Mouse { mouse, x, y })
}

fn parse_side(text: &str) -> Option<Request> {
    let (name, point) = text.split_once(' ')?;
    let button = match name {
        "back" => Side::Back,
        "forward" => Side::Forward,
        _ => return None,
    };
    let (x, y) = parse_point(point)?;
    Some(Request::Side { button, x, y })
}

fn parse_paint(text: &str) -> Option<Request> {
    let (x, y) = parse_point(text)?;
    Some(Request::Paint { x, y })
}

fn parse_menu(text: &str) -> Option<Request> {
    let mut words = text.splitn(3, ' ');
    let x = words.next()?.parse().ok()?;
    let y = words.next()?.parse().ok()?;
    let title = words.next().map(Into::into);
    Some(Request::Menu { x, y, title })
}

fn parse_key(text: &str) -> Option<Request> {
    let mut words = text.split(' ');
    let key = match words.next()? {
        "down" => Key::Down,
        "up" => Key::Up,
        "return" => Key::Return,
        "escape" => Key::Escape,
        "delete" => Key::Delete,
        "space" => Key::Space,
        "+" => Key::Plus,
        "-" => Key::Minus,
        "0" => Key::Zero,
        _ => return None,
    };
    let command = parse_modifier(words.next())?;
    Some(Request::Key { key, command })
}

/// Whether Command is down.
fn parse_modifier(word: Option<&str>) -> Option<bool> {
    match word {
        None => Some(false),
        Some("command") => Some(true),
        Some(_) => None,
    }
}

fn parse_command(text: &str) -> Result<Command, String> {
    let (name, argument) = text.split_once(' ').unwrap_or((text, ""));
    let words = || argument.splitn(3, ' ');
    let number = |index| words().nth(index).and_then(|word| word.parse().ok());
    let tab = || number(0).ok_or(format!("{name} <index>"));
    let tab_or_front = || match argument {
        "" => Ok(None),
        _ => tab().map(Some),
    };
    let site_or_all = || (!argument.is_empty()).then(|| argument.into());
    let group = |index| {
        let id = words().nth(index).and_then(|word| word.parse().ok());
        id.ok_or(format!("{name} needs the number of a group"))
    };
    let extension = || Id::parse(argument).ok_or(format!("{name} <identity>"));
    let download = || argument.parse().map_err(|_| format!("{name} <id>"));
    Ok(match name {
        "new-tab" => Command::NewTab(Address::from_typed(argument)),
        "new-private-tab" => Command::NewPrivateTab(Address::from_typed(argument)),
        "close-tab" => Command::CloseActiveTab,
        "duplicate-tab" => Command::DuplicateTab(tab_or_front()?),
        "stop-sound" => Command::StopSound(tab_or_front()?),
        "reopen-tab" => Command::ReopenTab,
        "select-tab" => Command::SelectTab(tab()?),
        "next-tab" => Command::NextTab,
        "previous-tab" => Command::PreviousTab,
        "search-tabs" => Command::SearchTabs,
        "move-tab" => Command::MoveTab(
            tab()?,
            Place {
                before: number(1).ok_or("move-tab <index> <before> [group]")?,
                group: words().nth(2).map(|_| group(2)).transpose()?,
            },
        ),
        "group-tab" => Command::GroupTab(tab()?),
        "join-group" => Command::JoinGroup(tab()?, group(1)?),
        "leave-group" => Command::LeaveGroup(tab()?),
        "new-tab-in-group" => Command::NewTabInGroup(group(0)?),
        "move-group" => {
            Command::MoveGroup(group(0)?, number(1).ok_or("move-group <group> <before>")?)
        }
        "toggle-group" => Command::ToggleGroup(group(0)?),
        "name-group" => {
            let (_, name) = argument.split_once(' ').unwrap_or_default();
            Command::NameGroup(group(0)?, name.into())
        }
        "paint-group" => {
            let color = words().nth(1).and_then(Color::named);
            Command::PaintGroup(group(0)?, color.ok_or("paint-group <group> <color>")?)
        }
        "edit-group" => Command::EditGroup(group(0)?),
        "ungroup" => Command::Ungroup(group(0)?),
        "close-group" => Command::CloseGroup(group(0)?),
        "go" => Command::Go(Address::from_typed(argument).ok_or("go <address>")?),
        "edit-address" => Command::EditAddress,
        "copy-address" => Command::CopyAddress,
        "paste-and-go" => Command::PasteAndGo,
        "share" => Command::Share,
        "back" => Command::Back,
        "forward" => Command::Forward,
        "go-home" => Command::GoHome,
        "set-home" => Command::SetHome(argument.into()),
        "toggle-home-button" => Command::ToggleHomeButton,
        "start-with" => Command::StartWith(match argument {
            "home" => Start::Home,
            "last-tabs" => Start::LastTabs,
            _ => return Err("start-with <home|last-tabs>".into()),
        }),
        "search-with" => {
            Command::SearchWith(Engine::named(argument).ok_or("search-with <engine>")?)
        }
        "speak" => Command::Speak(match argument {
            "system" => None,
            code => Some(Language::named(code).ok_or("speak <system|es|en>")?),
        }),
        "toggle-suggestions" => Command::ToggleSuggestions,
        "reload" => Command::Reload,
        "reload-without-cache" => Command::ReloadWithoutCache,
        "stop" => Command::Stop,
        "toggle-rule" => {
            let rule = words().next().and_then(Rule::named);
            let rule = rule.ok_or("toggle-rule <shows-ads|stays-awake|opens-windows> [site]")?;
            match words().nth(1) {
                Some(site) => Command::ToggleRuleOf(site.into(), rule),
                None => Command::ToggleRule(rule),
            }
        }
        "forget-site" if !argument.is_empty() => Command::ForgetSite(argument.into()),
        "open-blocked" => Command::OpenBlocked(tab()?),
        "allow-windows" => Command::AllowWindows,
        "ask-to-clear-data" => Command::AskToClearData(site_or_all()),
        "clear-data" => Command::ClearData(site_or_all()),
        "show-site" => Command::ShowSite,
        "show-settings" => Command::ShowSettings,
        "toggle-column" => Command::ToggleColumn,
        "print" => Command::Print,
        "toggle-floating" => Command::ToggleFloating,
        "toggle-inspector" => Command::ToggleInspector,
        "find" => Command::Find,
        "find-next" => Command::FindNext,
        "find-previous" => Command::FindPrevious,
        "zoom-in" => Command::ZoomIn,
        "zoom-out" => Command::ZoomOut,
        "actual-size" => Command::ActualSize,
        "toggle-reader" => Command::ToggleReader,
        "show-reader-look" => Command::ShowReaderLook,
        "change-reader" => Command::ChangeReader(match argument {
            "serif" => Change::Serif(true),
            "sans" => Change::Serif(false),
            _ => {
                let look = Look::named(argument).map(Change::Look);
                look.ok_or("change-reader <system|light|sepia|dark|serif|sans>")?
            }
        }),
        "install-extension" if !argument.is_empty() => Command::InstallExtension(argument.into()),
        "install-shown-extension" => Command::InstallShownExtension,
        "manage-extensions" => Command::ManageExtensions,
        "show-extensions" => Command::ShowExtensions,
        "pin-extension" => Command::PinExtension(extension()?),
        "toggle-extension" => Command::ToggleExtension(extension()?),
        "remove-extension" => Command::RemoveExtension(extension()?),
        "press-extension" => Command::PressExtension(extension()?),
        "show-history" => Command::ShowHistory,
        "ask-to-clear-history" => Command::AskToClearHistory,
        "clear-history" => Command::ClearHistory(match argument {
            "hour" => Span::Hour,
            "today" => Span::Today,
            "all" => Span::All,
            _ => return Err("clear-history <hour|today|all>".into()),
        }),
        "forget-page" if !argument.is_empty() => Command::ForgetPages(vec![argument.into()]),
        "save-page" => Command::SavePage,
        "export-pdf" => Command::ExportPdf,
        "show-downloads" => Command::ShowDownloads,
        "toggle-download-list" => Command::ToggleDownloadList,
        "forget-download" => Command::ForgetDownload(download()?),
        "cancel-download" => Command::CancelDownload(download()?),
        "resume-download" => Command::ResumeDownload(download()?),
        "clear-downloads" => Command::ClearDownloads,
        "show-usage" => Command::ShowUsage,
        "sleep-tab" => Command::SleepTab(tab()?),
        "sleep-after" => Command::SleepAfter(match argument {
            "never" => None,
            seconds => {
                let seconds = seconds.parse().map_err(|_| "sleep-after <seconds|never>")?;
                Some(Duration::from_secs(seconds))
            }
        }),
        _ => bookmarks::parse(name, argument)
            .map(Command::Bookmarks)
            .or_else(|| start::parse(name, argument).map(Command::Start))
            .ok_or_else(|| format!("unknown command: {name}"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_automation_lines() {
        let address = Address::from_typed("a.com/x y");
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let [toggle, remove, press, pin] =
            ["toggle", "remove", "press", "pin"].map(|name| format!("do {name}-extension {id}"));
        let extension = || Id::parse(id).unwrap();
        for (line, request) in [
            ("state", Request::State),
            ("pressure warning", Request::Pressure(Shortage::Warning)),
            ("hide-app", Request::HideApp),
            ("js 1 + 1", Request::Js("1 + 1".into())),
            ("do new-tab", Request::Do(Command::NewTab(None))),
            (
                "do new-private-tab",
                Request::Do(Command::NewPrivateTab(None)),
            ),
            (
                "do new-tab a.com/x y",
                Request::Do(Command::NewTab(address.clone())),
            ),
            (
                "do go a.com/x y",
                Request::Do(Command::Go(address.unwrap())),
            ),
            ("popup return 1", Request::Popup("return 1".into())),
            ("own-world return 1", Request::OwnWorld("return 1".into())),
            ("close-popup", Request::ClosePopup),
            (
                "notice 1 a/b c",
                Request::Notice {
                    press: Press::Button(1),
                    key: "a/b c".into(),
                },
            ),
            ("answer No, gracias", Request::Answer("No, gracias".into())),
            (
                "do install-extension /a b.zip",
                Request::Do(Command::InstallExtension("/a b.zip".into())),
            ),
            (
                "do install-shown-extension",
                Request::Do(Command::InstallShownExtension),
            ),
            (
                "do manage-extensions",
                Request::Do(Command::ManageExtensions),
            ),
            ("do show-extensions", Request::Do(Command::ShowExtensions)),
            (&pin, Request::Do(Command::PinExtension(extension()))),
            ("extensions-menu", Request::ExtensionsMenu(None)),
            (
                "extensions-menu Fijar A en la barra",
                Request::ExtensionsMenu(Some("Fijar A en la barra".into())),
            ),
            (&toggle, Request::Do(Command::ToggleExtension(extension()))),
            (&remove, Request::Do(Command::RemoveExtension(extension()))),
            (&press, Request::Do(Command::PressExtension(extension()))),
            ("do reopen-tab", Request::Do(Command::ReopenTab)),
            ("do duplicate-tab", Request::Do(Command::DuplicateTab(None))),
            ("do stop-sound 2", Request::Do(Command::StopSound(Some(2)))),
            ("site-data", Request::SiteData),
            (
                "do clear-data a.test",
                Request::Do(Command::ClearData(Some("a.test".into()))),
            ),
            ("do clear-data", Request::Do(Command::ClearData(None))),
            ("clipboard a b", Request::Clipboard("a b".into())),
            ("address-menu", Request::AddressMenu(None)),
            ("do toggle-reader", Request::Do(Command::ToggleReader)),
            (
                "do change-reader sepia",
                Request::Do(Command::ChangeReader(Change::Look(Look::Sepia))),
            ),
            ("reader 1 + 1", Request::Reader("1 + 1".into())),
            ("usage", Request::Usage),
            ("do show-usage", Request::Do(Command::ShowUsage)),
            ("do sleep-tab 1", Request::Do(Command::SleepTab(1))),
            (
                "do sleep-after 60",
                Request::Do(Command::SleepAfter(Some(Duration::from_secs(60)))),
            ),
            (
                "do sleep-after never",
                Request::Do(Command::SleepAfter(None)),
            ),
            ("type a b ", Request::Type("a b ".into())),
            ("history", Request::History(String::new())),
            ("history a b", Request::History("a b".into())),
            ("do show-history", Request::Do(Command::ShowHistory)),
            ("do show-downloads", Request::Do(Command::ShowDownloads)),
            (
                "do toggle-download-list",
                Request::Do(Command::ToggleDownloadList),
            ),
            (
                "do forget-download 3",
                Request::Do(Command::ForgetDownload(3)),
            ),
            (
                "do toggle-rule stays-awake",
                Request::Do(Command::ToggleRule(Rule::StaysAwake)),
            ),
            (
                "do toggle-rule stays-awake a.test",
                Request::Do(Command::ToggleRuleOf("a.test".into(), Rule::StaysAwake)),
            ),
            (
                "do clear-history today",
                Request::Do(Command::ClearHistory(Span::Today)),
            ),
            (
                "do forget-page https://a.test/",
                Request::Do(Command::ForgetPages(vec!["https://a.test/".into()])),
            ),
            ("do select-tab 2", Request::Do(Command::SelectTab(2))),
            (
                "do move-tab 2 0",
                Request::Do(Command::MoveTab(
                    2,
                    Place {
                        before: 0,
                        group: None,
                    },
                )),
            ),
            (
                "do name-group 7 a b  c",
                Request::Do(Command::NameGroup("7".parse().unwrap(), "a b  c".into())),
            ),
            (
                "do paint-group 7 cyan",
                Request::Do(Command::PaintGroup("7".parse().unwrap(), Color::Cyan)),
            ),
            (
                "key return command",
                Request::Key {
                    key: Key::Return,
                    command: true,
                },
            ),
            (
                "mouse drag 10 2.5",
                Request::Mouse {
                    mouse: Mouse::Drag,
                    x: 10.0,
                    y: 2.5,
                },
            ),
            ("paint 10 2.5", Request::Paint { x: 10.0, y: 2.5 }),
            (
                "menu 1 2 Cerrar grupo",
                Request::Menu {
                    x: 1.0,
                    y: 2.0,
                    title: Some("Cerrar grupo".into()),
                },
            ),
            (
                "do cancel-download 3",
                Request::Do(Command::CancelDownload(3)),
            ),
            (
                "click 1.5 2 command",
                Request::Click {
                    x: 1.5,
                    y: 2.0,
                    command: true,
                },
            ),
            ("hover 1.5 2", Request::Hover(Some((1.5, 2.0)))),
            ("hover out", Request::Hover(None)),
            ("inner down 1 2.5", Request::Inner(Act::Down(1.0, 2.5))),
            ("inner up 1 2.5", Request::Inner(Act::Up(1.0, 2.5))),
            (
                "press-address 40 16",
                Request::PressAddress {
                    x: 40.0,
                    y: 16.0,
                    to: 40.0,
                },
            ),
        ] {
            assert_eq!(Request::parse(line), Ok(request));
        }
    }

    #[test]
    fn rejects_what_it_does_not_understand() {
        for line in [
            "",
            "dance",
            "do",
            "do fly",
            "do select-tab x",
            "do sleep-tab",
            "do duplicate-tab x",
            "do move-tab 1",
            "do move-tab 1 2 x",
            "do join-group 1",
            "do paint-group 1 black",
            "do go",
            "do install-extension",
            "do clear-history",
            "do clear-history week",
            "do forget-page",
            "do toggle-rule",
            "do change-reader",
            "do change-reader blue",
            "do toggle-rule sees-bruma",
            "do forget-site",
            "do press-extension",
            "do resume-download",
            "do remove-extension ../..",
            "click 1",
            "hover 1",
            "page-menu 1",
            "page-menu 1 x",
            "mouse jump 1 2",
            "side up 1 2",
            "side back 1",
            "menu 1",
            "click 1 2 x",
            "key",
            "key x",
            "key down x",
        ] {
            assert!(Request::parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn the_help_names_every_value() {
        for (line, rest, all) in [
            ("key x", "", "down|up|return|escape|delete|space|+|-|0"),
            ("mouse x 1 2", " 1 2", "down|drag|up|middle|move|leave"),
        ] {
            let help = Request::parse(line).unwrap_err();
            assert!(help.contains(&format!("<{all}>")), "{help}");
            let word = line.split(' ').next().unwrap();
            for value in all.split('|') {
                assert!(
                    Request::parse(&format!("{word} {value}{rest}")).is_ok(),
                    "{value}"
                );
            }
        }
    }
}
