//! The buttons at the side of a mouse, which go back and forward.

use objc2::{MainThreadOnly, Message};
use objc2_app_kit::{NSEvent, NSEventType};
use objc2_foundation::NSInteger;

use super::Browser;
use super::command::Command;

/// `None` for the buttons that every mouse has.
fn command(button: NSInteger) -> Option<Command> {
    match button {
        3 => Some(Command::Back),
        4 => Some(Command::Forward),
        _ => None,
    }
}

impl Browser {
    /// Whether `event` was of one of them, and nobody else has to see it: a page would open the link below the pointer,
    /// and a list its row.
    pub fn take_side_button(&self, event: &NSEvent) -> bool {
        let kind = event.r#type();
        // A key has no button, and AppKit fails when somebody asks for it.
        if ![NSEventType::OtherMouseDown, NSEventType::OtherMouseUp].contains(&kind) {
            return false;
        }
        let Some(command) = command(event.buttonNumber()) else {
            return false;
        };
        if kind == NSEventType::OtherMouseUp && self.is_over_tabs(event) && self.can_run(&command) {
            self.run_from_window(command);
        }
        true
    }

    /// Whether it was in the window of the tabs, and no question covers it. In full screen macOS takes the bar to a window
    /// of its own, and WebKit does the same with a page.
    fn is_over_tabs(&self, event: &NSEvent) -> bool {
        let Some(window) = event.window(self.mtm()) else {
            return false;
        };
        let page = self.front_page().and_then(|page| page.window());
        let own = [
            Some(self.window().retain()),
            self.address_field().window(),
            self.strip().window(),
            page,
        ];
        own.contains(&Some(window)) && self.window().attachedSheet().is_none()
    }
}
