//! What a person does with a whole page or its tab: copies its address, shares it, keeps it as a PDF, makes another one
//! like it or makes it quiet.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, Message};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeHTML, NSPasteboardTypeString, NSSharingServicePicker,
};
use objc2_foundation::*;

use bruma_core::address::Address;
use bruma_core::address::clean::clean;
use bruma_core::tabs::Placement;

use crate::browser::command::Command;
use crate::browser::{Browser, NO_TAB};
use crate::page::dialogs::Question;
use crate::page::tab::{self, Page, State};
use crate::sites::blocker;

pub const NOTHING_TO_SAVE: &str = "nothing to save";
const NO_PAGE: &str = "no page in this tab";

/// Where a run copies and pastes. An automated one never touches what the person has there, unless it asks to.
pub fn new_clipboard(own: bool) -> Retained<NSPasteboard> {
    if own {
        NSPasteboard::pasteboardWithUniqueName()
    } else {
        NSPasteboard::generalPasteboard()
    }
}

impl Browser {
    /// The address of the page in front, to give to somebody else.
    fn address_to_give(&self) -> Result<Retained<NSString>, &'static str> {
        let url = self.front().url();
        if url.is_empty() {
            return Err(NO_PAGE);
        }
        Ok(NSString::from_str(&clean(&url.to_string())))
    }

    pub fn copy_address(&self) -> Result<(), &'static str> {
        let address = self.address_to_give()?;
        self.copy(&address);
        Ok(())
    }

    pub fn copy(&self, text: &NSString) {
        self.clipboard().clearContents();
        // SAFETY: a constant of AppKit.
        let kind = unsafe { NSPasteboardTypeString };
        self.clipboard().setString_forType(text, kind);
    }

    /// Leaves the HTML for other apps as it came, with its plain text when it has one.
    pub fn copy_html(&self, html: &NSString, text: Option<&NSString>) {
        // The same start as Chrome, for the apps that take HTML with no charset for Latin-1.
        let html = ns_string!("<meta charset='utf-8'>").stringByAppendingString(html);
        self.clipboard().clearContents();
        // SAFETY: constants of AppKit.
        let (as_html, as_text) = unsafe { (NSPasteboardTypeHTML, NSPasteboardTypeString) };
        self.clipboard().setString_forType(&html, as_html);
        if let Some(text) = text {
            self.clipboard().setString_forType(text, as_text);
        }
    }

    pub fn copied_html(&self) -> Option<Retained<NSString>> {
        // SAFETY: a constant of AppKit.
        self.clipboard()
            .stringForType(unsafe { NSPasteboardTypeHTML })
    }

    pub fn copied_text(&self) -> Option<Retained<NSString>> {
        // SAFETY: a constant of AppKit.
        self.clipboard()
            .stringForType(unsafe { NSPasteboardTypeString })
    }

    /// Without reading it, which macOS may tell the person about.
    pub fn has_copied_text(&self) -> bool {
        // SAFETY: a constant of AppKit.
        let kinds = NSArray::from_slice(&[unsafe { NSPasteboardTypeString }]);
        self.clipboard().availableTypeFromArray(&kinds).is_some()
    }

    /// The same as typing the text in the address and pressing Return.
    pub fn paste_and_go(&self) -> Result<(), &'static str> {
        let text = self.copied_text().unwrap_or_default().to_string();
        // The field has only one line.
        let text = text.trim().replace(['\n', '\r'], " ");
        let address = Address::from_typed(&text).ok_or("no text to paste")?;
        self.run(Command::Go(address))
    }

    pub fn share(&self) -> Result<(), &'static str> {
        let address = self.address_to_give()?;
        let url = NSURL::URLWithString(&address).ok_or(NO_PAGE)?;
        let items = NSArray::<AnyObject>::from_retained_slice(&[url.into()]);
        // SAFETY: a URL can be shared.
        let picker = unsafe {
            NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items)
        };
        let field = self.address_field();
        picker.showRelativeToRect_ofView_preferredEdge(field.bounds(), field, NSRectEdge::MinY);
        Ok(())
    }

    /// All of it in one long page, next to the other downloads. One that is a PDF already is saved as it is.
    pub fn export_pdf(&self) -> Result<(), &'static str> {
        let page = self.front_page().filter(|_| self.can_save_page());
        let (this, page) = (self.retain(), page.ok_or(NOTHING_TO_SAVE)?);
        let asking = page.clone();
        let answered = RcBlock::new(move |kind: *mut AnyObject, _error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            let kind = unsafe { kind.as_ref() }.and_then(|kind| kind.downcast_ref::<NSString>());
            if !kind.is_some_and(|kind| kind.to_string() == "application/pdf") {
                this.make_pdf(&asking);
            } else if this.is_front_page(&asking) {
                let _ = this.save_page();
            }
        });
        let code = ns_string!("document.contentType");
        unsafe { page.evaluateJavaScript_completionHandler(code, Some(&answered)) };
        Ok(())
    }

    fn make_pdf(&self, page: &Page) {
        // The other address can be the next one already, and the PDF is of what is on the screen.
        let url = tab::url_on_screen(page);
        let title = unsafe { page.title() }.filter(|title| !title.is_empty());
        let title = title.map(|title| title.to_string());
        let name = title.or_else(|| blocker::site(url.as_deref()));
        let unnamed = t!("page.unnamed");
        let name = format!("{}.pdf", name.as_deref().unwrap_or(&unnamed));
        let (this, asking) = (self.retain(), page.clone());
        let privacy = self.privacy_of(page);
        let made = RcBlock::new(move |pdf: *mut NSData, _error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            match unsafe { pdf.as_ref() } {
                Some(pdf) => this.downloads().save(&name, pdf, url.clone(), privacy),
                None => this.say_not_exported(&asking),
            }
        });
        unsafe { page.createPDFWithConfiguration_completionHandler(None, &made) };
    }

    fn say_not_exported(&self, page: &Page) {
        let question = Question {
            title: t!("page.cannot_export").into(),
            detail: &say!("page.cannot_export_detail"),
            accept: &t!("common.accept"),
            can_refuse: false,
            field: None,
        };
        self.ask(page, question, |_| ());
    }

    fn index_or_front(&self, index: Option<usize>) -> usize {
        index.unwrap_or_else(|| self.tabs().1)
    }

    pub fn can_duplicate(&self) -> bool {
        let (tabs, front) = self.tabs();
        tabs[front].asleep().has_address()
    }

    /// Another tab next to it with the same page, history and zoom. `None` is the one in front.
    pub fn duplicate_tab(&self, index: Option<usize>) -> Result<(), &'static str> {
        let index = self.index_or_front(index);
        let (tab, privacy) = {
            let tabs = self.tabs().0;
            let own = tabs.get(index).ok_or(NO_TAB)?;
            (own.asleep(), own.privacy)
        };
        if !tab.has_address() {
            return Err(NO_PAGE);
        }
        let tab = self.new_tab(State::Asleep(tab), privacy);
        self.change_tabs(|tabs| {
            tabs.select(index);
            tabs.open(tab, Placement::Front);
        });
        self.wake_front();
        Ok(())
    }

    /// Everything that plays in the tab stops until somebody plays it again. `None` is the one in front.
    pub fn stop_sound(&self, index: Option<usize>) -> Result<(), &'static str> {
        let index = self.index_or_front(index);
        let tabs = self.tabs().0;
        // One that sleeps is quiet already.
        if let Some(page) = tabs.get(index).ok_or(NO_TAB)?.page() {
            unsafe { page.pauseAllMediaPlaybackWithCompletionHandler(None) };
        }
        Ok(())
    }
}
