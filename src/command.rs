//! Everything a person or the automation channel can ask the browser to do.

use crate::address::Address;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    NewTab(Option<Address>),
    CloseTab(usize),
    CloseActiveTab,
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
    ZoomIn,
    ZoomOut,
    ActualSize,
}

/// One line of the automation protocol.
#[derive(Debug, PartialEq)]
pub enum Request {
    Do(Command),
    State,
    /// The same as the signal of the system, which cannot be provoked without root.
    Pressure,
    Js(String),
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
    Ok(match name {
        "new-tab" => Command::NewTab(Address::from_typed(argument)),
        "close-tab" => Command::CloseActiveTab,
        "select-tab" => Command::SelectTab(argument.parse().map_err(|_| "select-tab <index>")?),
        "next-tab" => Command::NextTab,
        "previous-tab" => Command::PreviousTab,
        "go" => Command::Go(Address::from_typed(argument).ok_or("go <address>")?),
        "back" => Command::Back,
        "forward" => Command::Forward,
        "reload" => Command::Reload,
        "stop" => Command::Stop,
        "toggle-blocking" => Command::ToggleBlocking,
        "zoom-in" => Command::ZoomIn,
        _ => return Err(format!("unknown command: {name}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_automation_lines() {
        let address = Address::from_typed("a.com/x y");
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
            "click 1",
            "click 1 2 x",
        ] {
            assert!(Request::parse(line).is_err(), "{line}");
        }
    }
}
