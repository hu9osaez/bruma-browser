//! Everything a person or the automation channel can ask the browser to do.

use std::path::PathBuf;

use crate::address::Address;
use crate::package::Id;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    NewTab(Option<Address>),
    CloseTab(usize),
    CloseActiveTab,
    /// The last one that was closed.
    ReopenTab,
    SelectTab(usize),
    SelectLastTab,
    NextTab,
    PreviousTab,
    Go(Address),
    EditAddress,
    Back,
    Forward,
    Reload,
    Stop,
    /// For the site of the page in front.
    ToggleBlocking,
    Print,
    /// Opens the bar that looks for a text in the page.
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
    ManageExtensions,
    /// Turns it on or off.
    ToggleExtension(Id),
    /// Asks first.
    RemoveExtension(Id),
    /// Its button in the toolbar.
    PressExtension(Id),
    ShowExtensionOptions(Id),
}

/// One line of the automation protocol.
#[derive(Debug, PartialEq)]
pub enum Request {
    Do(Command),
    State,
    /// The same as the signal of the system, which cannot be provoked without root.
    Pressure,
    Js(String),
    /// The body of an async function for the open pop-up of an extension.
    Popup(String),
    ClosePopup,
    /// Writes a text in the bar that looks for it in the page.
    Find(String),
    /// Writes each word in a field of the question on the screen.
    Fill(Vec<String>),
    /// Cancels what covers the window, such as the print panel.
    CloseSheet,
    /// What macOS does when somebody presses a link in another app.
    Open(String),
    /// Presses the button of the open sheet that has this title.
    Answer(String),
    /// A real mouse click, in CSS pixels of the page in front. Clicks made by scripts carry no modifier keys.
    Click {
        x: f64,
        y: f64,
        command: bool,
    },
}

impl Request {
    pub fn parse(line: &str) -> Result<Self, String> {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "do" => parse_command(rest).map(Self::Do),
            "state" => Ok(Self::State),
            "pressure" => Ok(Self::Pressure),
            "js" => Ok(Self::Js(rest.into())),
            "popup" => Ok(Self::Popup(rest.into())),
            "close-popup" => Ok(Self::ClosePopup),
            "find" => Ok(Self::Find(rest.into())),
            "open" => Ok(Self::Open(rest.into())),
            "answer" => Ok(Self::Answer(rest.into())),
            "fill" => Ok(Self::Fill(rest.split(' ').map(Into::into).collect())),
            "close-sheet" => Ok(Self::CloseSheet),
            "click" => parse_click(rest).ok_or("click <x> <y> [command]".into()),
            _ => Err(format!("unknown request: {verb}")),
        }
    }
}

fn parse_click(text: &str) -> Option<Request> {
    let mut words = text.split(' ');
    let x = words.next()?.parse().ok()?;
    let y = words.next()?.parse().ok()?;
    let command = match words.next() {
        None => false,
        Some("command") => true,
        Some(_) => return None,
    };
    Some(Request::Click { x, y, command })
}

fn parse_command(text: &str) -> Result<Command, String> {
    let (name, argument) = text.split_once(' ').unwrap_or((text, ""));
    let extension = || Id::parse(argument).ok_or(format!("{name} <identity>"));
    Ok(match name {
        "new-tab" => Command::NewTab(Address::from_typed(argument)),
        "close-tab" => Command::CloseActiveTab,
        "reopen-tab" => Command::ReopenTab,
        "select-tab" => Command::SelectTab(argument.parse().map_err(|_| "select-tab <index>")?),
        "next-tab" => Command::NextTab,
        "previous-tab" => Command::PreviousTab,
        "go" => Command::Go(Address::from_typed(argument).ok_or("go <address>")?),
        "back" => Command::Back,
        "forward" => Command::Forward,
        "reload" => Command::Reload,
        "stop" => Command::Stop,
        "toggle-blocking" => Command::ToggleBlocking,
        "print" => Command::Print,
        "find" => Command::Find,
        "find-next" => Command::FindNext,
        "find-previous" => Command::FindPrevious,
        "zoom-in" => Command::ZoomIn,
        "install-extension" if !argument.is_empty() => Command::InstallExtension(argument.into()),
        "manage-extensions" => Command::ManageExtensions,
        "toggle-extension" => Command::ToggleExtension(extension()?),
        "remove-extension" => Command::RemoveExtension(extension()?),
        "press-extension" => Command::PressExtension(extension()?),
        _ => return Err(format!("unknown command: {name}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_automation_lines() {
        let address = Address::from_typed("a.com/x y");
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let [toggle, remove, press] =
            ["toggle", "remove", "press"].map(|name| format!("do {name}-extension {id}"));
        let extension = || Id::parse(id).unwrap();
        for (line, request) in [
            ("state", Request::State),
            ("pressure", Request::Pressure),
            ("js 1 + 1", Request::Js("1 + 1".into())),
            ("do new-tab", Request::Do(Command::NewTab(None))),
            (
                "do new-tab a.com/x y",
                Request::Do(Command::NewTab(address.clone())),
            ),
            (
                "do go a.com/x y",
                Request::Do(Command::Go(address.unwrap())),
            ),
            ("popup return 1", Request::Popup("return 1".into())),
            ("close-popup", Request::ClosePopup),
            ("answer No, gracias", Request::Answer("No, gracias".into())),
            (
                "do install-extension /a b.zip",
                Request::Do(Command::InstallExtension("/a b.zip".into())),
            ),
            (
                "do manage-extensions",
                Request::Do(Command::ManageExtensions),
            ),
            (&toggle, Request::Do(Command::ToggleExtension(extension()))),
            (&remove, Request::Do(Command::RemoveExtension(extension()))),
            (&press, Request::Do(Command::PressExtension(extension()))),
            ("do reopen-tab", Request::Do(Command::ReopenTab)),
            ("do select-tab 2", Request::Do(Command::SelectTab(2))),
            (
                "click 1.5 2 command",
                Request::Click {
                    x: 1.5,
                    y: 2.0,
                    command: true,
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
            "do go",
            "do install-extension",
            "do press-extension",
            "do remove-extension ../..",
            "click 1",
            "click 1 2 x",
        ] {
            assert!(Request::parse(line).is_err(), "{line}");
        }
    }
}
