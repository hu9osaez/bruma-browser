//! Questions, as sheets. One from a page belongs to the page in front: the others wait until they are there, and leaving
//! the page answers no to what it was asking. That way WebKit always gets exactly one answer.

use std::path::PathBuf;
use std::time::Instant;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::{WKFrameInfo, WKOpenPanelParameters, WKWebView};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::held::{UNSEEN, wait_until_seen};
use crate::page::tab::url_on_screen;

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
        let question = Own::new(question);
        self.when_in_front(page, move |this, can| {
            if !can {
                return answer(None);
            }
            let (alert, field) = this.alert_with_field(&question.borrow());
            this.show_for_page(&alert, move |button| {
                answer((button == Some(0)).then(|| text(field.as_deref())));
            });
        });
    }

    pub fn is_stopped(&self, page: &WKWebView) -> bool {
        self.awake(page, |awake| awake.dialogs.is_stopped()) == Some(true)
    }

    pub fn ask_from(
        &self,
        page: &WKWebView,
        frame: &WKFrameInfo,
        question: Question,
        answer: impl Fn(Option<Retained<NSString>>) + 'static,
    ) {
        let who = at_start(site(frame));
        let title = if question.can_refuse {
            t!("question.asks", who = who)
        } else {
            t!("question.says", who = who)
        };
        let title = title.into();
        self.ask_in_a_row(page, Question { title, ..question }, answer);
    }

    /// From the second one in a row the person can stop them.
    fn ask_in_a_row(
        &self,
        page: &WKWebView,
        question: Question,
        answer: impl Fn(Option<Retained<NSString>>) + 'static,
    ) {
        if self.is_stopped(page) {
            return answer(None);
        }
        let question = Own::new(question);
        let asking = page.retain();
        self.when_in_front(page, move |this, can| {
            if !can || this.is_stopped(&asking) {
                return answer(None);
            }
            let (alert, field) = this.alert_with_field(&question.borrow());
            if this.awake(&asking, |awake| awake.dialogs.next()) == Some(true) {
                alert.addButtonWithTitle(&say!("question.stop"));
            }
            let stop = 1 + usize::from(question.can_refuse);
            let shown = this.retain();
            this.show_for_page(&alert, move |button| {
                if button == Some(stop) {
                    shown.awake(&asking, |awake| awake.dialogs.stop());
                }
                answer((button == Some(0)).then(|| text(field.as_deref())));
            });
        });
    }

    /// Leaving the page takes `alert` away.
    pub fn show_for_page(&self, alert: &Retained<NSAlert>, done: impl Fn(Option<usize>) + 'static) {
        wait_until_seen(alert);
        let sheet = self.show_alert(alert, done);
        self.page_sheet().replace(Weak::new(&sheet));
    }

    /// For what a person started or an extension wants, which no page in front has to allow.
    /// With another sheet open it waits for its turn.
    pub fn show_sheet(
        &self,
        question: Question,
        answer: impl Fn(Option<Retained<NSString>>) + 'static,
    ) -> Retained<NSWindow> {
        let (alert, field) = self.alert_with_field(&question);
        self.show_alert(&alert, move |button| {
            answer((button == Some(0)).then(|| text(field.as_deref())));
        })
    }

    /// Something that the person only has to know.
    pub fn say_so(&self, title: &str, detail: &str) {
        let question = Question {
            title: title.into(),
            detail: &NSString::from_str(detail),
            accept: &t!("common.accept"),
            can_refuse: false,
            field: None,
        };
        self.show_sheet(question, |_| ());
    }

    fn alert_with_field(
        &self,
        question: &Question,
    ) -> (Retained<NSAlert>, Option<Retained<NSTextField>>) {
        let alert = self.new_alert(question);
        let field = question.field.map(|text| {
            let field = NSTextField::textFieldWithString(text, self.mtm());
            field.setFrameSize(NSSize::new(230.0, 24.0));
            alert.setAccessoryView(Some(&field));
            alert.window().setInitialFirstResponder(Some(&field));
            field
        });
        (alert, field)
    }

    pub fn new_alert(&self, question: &Question) -> Retained<NSAlert> {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&NSString::from_str(&question.title));
        alert.setInformativeText(question.detail);
        alert.addButtonWithTitle(&NSString::from_str(question.accept));
        if question.can_refuse {
            let cancel = alert.addButtonWithTitle(&say!("common.cancel"));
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

    /// Nothing happens when the page already asked and nobody did anything since. `frame` is the one that asks, if it is one.
    pub fn ask_to_leave(
        &self,
        page: &WKWebView,
        frame: Option<&WKFrameInfo>,
        url: Retained<NSURL>,
    ) {
        if !self.may_leave(page) {
            return;
        }
        let workspace = NSWorkspace::sharedWorkspace();
        let detail = url.absoluteString().unwrap_or_default();
        let app = workspace
            .URLForApplicationToOpenURL(&url)
            .and_then(|app| app.path())
            .map(|path| NSFileManager::defaultManager().displayNameAtPath(&path));
        // What the person wrote in the address comes from no site.
        let has_origin = |frame: &&WKFrameInfo| unsafe {
            !frame.isMainFrame() || frame.securityOrigin().host().length() > 0
        };
        let who = frame.filter(has_origin).map(|frame| at_start(site(frame)));
        let question = Question {
            title: match (&app, who) {
                (Some(app), Some(who)) => t!("question.wants_app", who = who, app = app).into(),
                (Some(app), None) => t!("question.open_in_app", app = app).into(),
                (None, _) => t!("question.no_app").into(),
            },
            detail: &detail,
            accept: &if app.is_some() {
                t!("common.open")
            } else {
                t!("common.accept")
            },
            can_refuse: app.is_some(),
            field: None,
        };
        self.ask_in_a_row(page, question, move |answer| {
            if answer.is_some() && app.is_some() {
                workspace.openURL(&url);
            }
        });
    }

    pub fn choose_files(
        &self,
        page: &WKWebView,
        parameters: &WKOpenPanelParameters,
        frame: &WKFrameInfo,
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
        let (chosen, answer, start) = (panel.clone(), answer.copy(), Instant::now());
        let (this, asked, frame) = (self.retain(), page.retain(), frame.retain());
        let done = RcBlock::new(move |response| {
            // The panel begins with a folder, and a key that was for the page would give it.
            let was_seen = start.elapsed().as_secs_f64() >= UNSEEN;
            let urls = (response == NSModalResponseOK && was_seen).then(|| chosen.URLs());
            if urls.is_some() {
                this.gave_files(&asked, &frame);
            }
            answer.call((urls.as_deref().map_or(std::ptr::null_mut(), |urls| {
                std::ptr::from_ref(urls).cast_mut()
            }),));
        });
        panel.beginSheetModalForWindow_completionHandler(self.window(), &done);
        self.page_sheet().replace(Weak::new(&panel));
    }

    pub fn can_ask(&self, page: &WKWebView) -> bool {
        self.is_front_page(page) && self.window().attachedSheet().is_none()
    }

    pub fn open_alert(&self) -> Option<Retained<NSAlert>> {
        let alerts = self.alerts().borrow().clone();
        let mut alerts = alerts.into_iter();
        alerts.find(|alert| alert.window().sheetParent().is_some())
    }

    pub fn window_in_use(&self) -> Retained<NSWindow> {
        self.other_window_in_use()
            .unwrap_or_else(|| self.window().retain())
    }

    pub fn choose_extension(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseDirectories(true);
        panel.setMessage(Some(&say!("extensions.choose_file")));
        panel.setPrompt(Some(&say!("extensions.install_chosen")));
        let this = self.retain();
        choose_file(&panel, &self.window_in_use(), move |file| {
            this.run_from_window(Command::InstallExtension(file));
        });
    }

    pub fn dismiss_sheet(&self) {
        let sheet = self.page_sheet().borrow().load();
        if let Some(sheet) = sheet
            && let Some(window) = sheet.sheetParent()
        {
            window.endSheet_returnCode(&sheet, NSModalResponseCancel);
        }
    }
}

/// A question that can wait. What the page wrote is cut now, so that it does not take the memory meanwhile.
struct Own {
    title: String,
    detail: Retained<NSString>,
    accept: String,
    can_refuse: bool,
    field: Option<Retained<NSString>>,
}

impl Own {
    fn new(question: Question) -> Self {
        Self {
            title: question.title,
            detail: NSString::from_str(&shorten(&question.detail.to_string())),
            accept: question.accept.into(),
            can_refuse: question.can_refuse,
            field: question.field.map(|text| text.copy()),
        }
    }

    fn borrow(&self) -> Question<'_> {
        Question {
            title: self.title.clone(),
            detail: &self.detail,
            accept: &self.accept,
            can_refuse: self.can_refuse,
            field: self.field.as_deref(),
        }
    }
}

fn text(field: Option<&NSTextField>) -> Retained<NSString> {
    field.map_or_else(NSString::new, |field| field.stringValue())
}

/// Who is asking, for the middle of a sentence. A frame without an origin must not speak for the page that has it.
pub fn site(frame: &WKFrameInfo) -> String {
    let origin = unsafe { frame.securityOrigin() };
    let own = unsafe { name(&origin.host().to_string(), origin.port()) };
    own.unwrap_or_else(|| {
        if unsafe { frame.isMainFrame() } {
            return t!("question.this_page").into();
        }
        let url = unsafe { frame.webView() }.and_then(|page| url_on_screen(&page));
        let around = url.and_then(|url| {
            let port = url.port().map_or(0, |port| port.integerValue());
            name(&url.host()?.to_string(), port)
        });
        let around = around.unwrap_or_else(|| t!("question.this_page").into());
        t!("question.embedded", page = around).into()
    })
}

fn name(host: &str, port: isize) -> Option<String> {
    match (host, port) {
        ("", _) => None,
        (host, 0) => Some(host.into()),
        (host, port) => Some(format!("{host}:{port}")),
    }
}

/// With a capital letter, unless it is a host.
fn at_start(site: String) -> String {
    match site.split_once(' ') {
        Some((first, rest)) => {
            let (letter, others) = first.split_at(1);
            format!("{}{others} {rest}", letter.to_uppercase())
        }
        None => site,
    }
}

/// `done` gets the file or the folder that the person chooses, if there is one.
pub fn choose_file(panel: &NSSavePanel, window: &NSWindow, done: impl Fn(PathBuf) + 'static) {
    let chosen = panel.retain();
    let answered = RcBlock::new(move |response| {
        let file = chosen.URL().and_then(|url| url.to_file_path());
        if let Some(file) = file.filter(|_| response == NSModalResponseOK) {
            done(file);
        }
    });
    panel.beginSheetModalForWindow_completionHandler(window, &answered);
}

/// An alert grows with its text until its buttons are off the screen.
fn shorten(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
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
    use super::{at_start, shorten};

    #[test]
    fn a_host_keeps_its_letters_at_the_start() {
        assert_eq!(at_start("esta página".into()), "Esta página");
        assert_eq!(at_start("a.test:80".into()), "a.test:80");
    }

    #[test]
    fn long_messages_are_cut() {
        assert_eq!(shorten("¿Seguro?\nSí\n"), "¿Seguro?\nSí");
        assert_eq!(shorten("a\r\nb"), "a\nb");
        assert_eq!(shorten(&"ñ".repeat(5000)), "ñ".repeat(1000) + "…");
        assert_eq!(shorten(&"a\n".repeat(50)), "a\n".repeat(19) + "a…");
    }
}
