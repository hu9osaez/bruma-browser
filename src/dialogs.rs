//! Questions, as sheets. One from a page belongs to the page in front: a page that is not there gets no for an answer, and
//! leaving the page answers no to what it was asking. That way WebKit always gets exactly one answer.

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::{WKFrameInfo, WKOpenPanelParameters, WKWebView};

use crate::browser::Browser;
use crate::command::Command;

pub struct Question<'a> {
    pub title: String,
    pub detail: &'a NSString,
    pub accept: &'a str,
    pub can_refuse: bool,
    /// Asks for a text, starting from this one.
    pub field: Option<&'a NSString>,
}

impl Browser {
    /// `answer` gets the text of the field (empty without one), or `None` for no.
    pub fn ask(
        &self,
        page: &WKWebView,
        question: Question,
        answer: impl Fn(Option<Retained<NSString>>) + 'static,
    ) {
        if self.can_ask(page) {
            let sheet = self.show_sheet(question, answer);
            self.page_sheet().replace(Weak::new(&sheet));
        } else {
            answer(None);
        }
    }

    /// For what a person started or an extension wants, which no page in front has to allow.
    /// With another sheet open it waits for its turn.
    pub fn show_sheet(
        &self,
        question: Question,
        answer: impl Fn(Option<Retained<NSString>>) + 'static,
    ) -> Retained<NSWindow> {
        let alert = self.new_alert(&question);
        let field = question.field.map(|text| {
            let field = NSTextField::textFieldWithString(text, self.mtm());
            field.setFrameSize(NSSize::new(230.0, 24.0));
            alert.setAccessoryView(Some(&field));
            alert.window().setInitialFirstResponder(Some(&field));
            field
        });
        self.show_alert(&alert, move |button| {
            let text = || {
                field
                    .as_ref()
                    .map_or_else(NSString::new, |f| f.stringValue())
            };
            answer((button == Some(0)).then(text));
        })
    }

    pub fn new_alert(&self, question: &Question) -> Retained<NSAlert> {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&NSString::from_str(&question.title));
        let detail = shorten(&question.detail.to_string());
        alert.setInformativeText(&NSString::from_str(&detail));
        alert.addButtonWithTitle(&NSString::from_str(question.accept));
        if question.can_refuse {
            let cancel = alert.addButtonWithTitle(ns_string!("Cancelar"));
            // AppKit does this on its own only for a button in the language of the system.
            cancel.setKeyEquivalent(ns_string!("\u{1b}"));
        }
        alert
    }

    /// `done` gets the position of the button, or `None` when the alert goes away without one.
    pub fn show_alert(
        &self,
        alert: &Retained<NSAlert>,
        done: impl Fn(Option<usize>) + 'static,
    ) -> Retained<NSWindow> {
        let (this, shown) = (self.retain(), alert.clone());
        let done = RcBlock::new(move |response| {
            this.alerts().borrow_mut().retain(|alert| *alert != shown);
            done(usize::try_from(response - NSAlertFirstButtonReturn).ok());
        });
        // A page could keep Bruma open with a question.
        alert
            .window()
            .setPreventsApplicationTerminationWhenModal(false);
        self.alerts().borrow_mut().push(alert.clone());
        alert.beginSheetModalForWindow_completionHandler(&self.window_in_use(), Some(&done));
        alert.window()
    }

    pub fn ask_to_leave(&self, page: &WKWebView, url: Retained<NSURL>) {
        let workspace = NSWorkspace::sharedWorkspace();
        let detail = url.absoluteString().unwrap_or_default();
        let app = workspace
            .URLForApplicationToOpenURL(&url)
            .and_then(|app| app.path())
            .map(|path| NSFileManager::defaultManager().displayNameAtPath(&path));
        let question = Question {
            title: match &app {
                Some(app) => format!("¿Abrir este enlace en «{app}»?"),
                None => "Ninguna app puede abrir este enlace".into(),
            },
            detail: &detail,
            accept: if app.is_some() { "Abrir" } else { "Aceptar" },
            can_refuse: app.is_some(),
            field: None,
        };
        self.ask(page, question, move |answer| {
            if answer.is_some() && app.is_some() {
                workspace.openURL(&url);
            }
        });
    }

    pub fn choose_files(
        &self,
        page: &WKWebView,
        parameters: &WKOpenPanelParameters,
        answer: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
    ) {
        if !self.can_ask(page) {
            return answer.call((std::ptr::null_mut(),));
        }
        let panel = NSOpenPanel::openPanel(self.mtm());
        unsafe {
            panel.setAllowsMultipleSelection(parameters.allowsMultipleSelection());
            panel.setCanChooseDirectories(parameters.allowsDirectories());
        }
        let (chosen, answer) = (panel.clone(), answer.copy());
        let done = RcBlock::new(move |response| {
            let urls = (response == NSModalResponseOK).then(|| chosen.URLs());
            answer.call((urls.as_deref().map_or(std::ptr::null_mut(), |urls| {
                std::ptr::from_ref(urls).cast_mut()
            }),));
        });
        panel.beginSheetModalForWindow_completionHandler(self.window(), &done);
        self.page_sheet().replace(Weak::new(&panel));
    }

    pub fn can_ask(&self, page: &WKWebView) -> bool {
        &*self.page() == page && self.window().attachedSheet().is_none()
    }

    /// The question that is on the screen.
    pub fn open_alert(&self) -> Option<Retained<NSAlert>> {
        let alerts = self.alerts().borrow().clone();
        let mut alerts = alerts.into_iter();
        alerts.find(|alert| alert.window().sheetParent().is_some())
    }

    /// The one that a person is looking at.
    fn window_in_use(&self) -> Retained<NSWindow> {
        self.other_window_in_use()
            .unwrap_or_else(|| self.window().retain())
    }

    pub fn choose_extension(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseDirectories(true);
        panel.setMessage(Some(ns_string!(
            "Elige el archivo .zip o .crx de una extensión de Chrome, o su carpeta."
        )));
        panel.setPrompt(Some(ns_string!("Instalar…")));
        let (this, chosen) = (self.retain(), panel.clone());
        let done = RcBlock::new(move |response| {
            let file = chosen.URL().and_then(|url| url.to_file_path());
            if let Some(file) = file.filter(|_| response == NSModalResponseOK) {
                this.run_from_window(Command::InstallExtension(file));
            }
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window_in_use(), &done);
    }

    /// Answers no to the page that is asking.
    pub fn dismiss_sheet(&self) {
        let sheet = self.page_sheet().borrow().load();
        if let Some(sheet) = sheet.filter(|sheet| sheet.sheetParent().is_some()) {
            self.window()
                .endSheet_returnCode(&sheet, NSModalResponseCancel);
        }
    }
}

/// Who is asking, for the title of a dialog.
pub fn site(frame: &WKFrameInfo) -> String {
    let origin = unsafe { frame.securityOrigin() };
    match unsafe { (origin.host().to_string(), origin.port()) } {
        (host, _) if host.is_empty() => "Esta página".into(),
        (host, 0) => host,
        (host, port) => format!("{host}:{port}"),
    }
}

/// An alert grows with its text until its buttons are off the screen.
fn shorten(text: &str) -> String {
    let start: String = text.chars().take(1000).collect();
    let start: Vec<&str> = start.lines().take(20).collect();
    let start = start.join("\n");
    if start.len() < text.trim_end().len() {
        start + "…"
    } else {
        start
    }
}

#[cfg(test)]
mod tests {
    use super::shorten;

    #[test]
    fn long_messages_are_cut() {
        assert_eq!(shorten("¿Seguro?\nSí\n"), "¿Seguro?\nSí");
        assert_eq!(shorten(&"ñ".repeat(5000)), "ñ".repeat(1000) + "…");
        assert_eq!(shorten(&"a\n".repeat(50)), "a\n".repeat(19) + "a…");
    }
}
